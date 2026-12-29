//! What the server sends to one connection, waiting to be written: the **seam** of the transport
//! (milestone 13, D1) and its **back-pressure** (D18).
//!
//! The seam has **two ways to send** from the start: [`Outbox::send_event`], for what must
//! arrive (a player entering or leaving, a teleport, a refusal), and [`Outbox::send_state`],
//! for the state, where the newest replaces the older. Over TCP both are reliable and in order;
//! milestone 14 can move the state to a channel that may lose it without touching any caller.
//!
//! The outbox is **bounded in bytes**: a client that does not read what it is sent (a stalled
//! machine, a malicious client) would otherwise grow the server's memory without end, since the
//! whole state goes out every tick. Over the bound, the connection is closed.
//!
//! Shared by the tick loop's thread (which sends) and the connection's writing task (which
//! writes), so its queue sits behind a lock and the task is woken through a `Notify`.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::Notify;
use tokio::task::AbortHandle;

/// Bytes ready to be written: one encoded message or several, shared (the state of a tick is
/// encoded once and its bytes shared by every connection).
pub type Bytes = Arc<[u8]>;

/// The outbox is over its bound: the connection is being closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overflow;

#[derive(Debug, Default)]
struct Queue {
    items: VecDeque<Bytes>,
    bytes: usize,
    /// No more items will come: the writer writes what is queued, then closes.
    finished: bool,
}

#[derive(Debug)]
pub struct Outbox {
    queue: Mutex<Queue>,
    limit: usize,
    wake: Notify,
    /// Closed at once, without writing what is queued.
    aborted: AtomicBool,
    /// The connection's tasks, aborted when the connection is dropped.
    tasks: Mutex<Vec<AbortHandle>>,
}

impl Outbox {
    /// An empty outbox holding at most `limit` bytes waiting.
    pub fn new(limit: usize) -> Arc<Self> {
        Arc::new(Self {
            queue: Mutex::new(Queue::default()),
            limit,
            wake: Notify::new(),
            aborted: AtomicBool::new(false),
            tasks: Mutex::new(Vec::new()),
        })
    }

    fn queue(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.queue
            .lock()
            .expect("an outbox's lock is never poisoned")
    }

    fn push(&self, bytes: Bytes) -> Result<(), Overflow> {
        let mut queue = self.queue();
        if queue.finished || self.is_aborted() {
            return Ok(());
        }
        if queue.bytes + bytes.len() > self.limit {
            drop(queue);
            self.abort();
            return Err(Overflow);
        }
        queue.bytes += bytes.len();
        queue.items.push_back(bytes);
        drop(queue);
        self.wake.notify_one();
        Ok(())
    }

    /// Sends something that must arrive: an event, a refusal, the preamble.
    pub fn send_event(&self, bytes: Bytes) -> Result<(), Overflow> {
        self.push(bytes)
    }

    /// Sends a state, which the next one replaces (reliable too, over TCP).
    pub fn send_state(&self, bytes: Bytes) -> Result<(), Overflow> {
        self.push(bytes)
    }

    /// Nothing more will be sent: what is queued is written, then the connection closes.
    pub fn finish(&self) {
        self.queue().finished = true;
        self.wake.notify_one();
    }

    /// Closes the connection at once, dropping what is queued and stopping its tasks.
    pub fn abort(&self) {
        self.aborted.store(true, Ordering::Relaxed);
        for task in self
            .tasks
            .lock()
            .expect("an outbox's lock is never poisoned")
            .drain(..)
        {
            task.abort();
        }
        self.wake.notify_one();
    }

    pub fn is_aborted(&self) -> bool {
        self.aborted.load(Ordering::Relaxed)
    }

    /// Ties a task of the connection to the outbox: [`Outbox::abort`] stops it.
    pub fn attach(&self, task: AbortHandle) {
        if self.is_aborted() {
            task.abort();
        } else {
            self.tasks
                .lock()
                .expect("an outbox's lock is never poisoned")
                .push(task);
        }
    }

    /// Bytes waiting.
    pub fn queued_bytes(&self) -> usize {
        self.queue().bytes
    }

    /// The next bytes to write, waiting for them; `None` once finished and empty, or aborted.
    pub async fn next(&self) -> Option<Bytes> {
        loop {
            let notified = self.wake.notified();
            {
                let mut queue = self.queue();
                if self.is_aborted() {
                    return None;
                }
                if let Some(bytes) = queue.items.pop_front() {
                    queue.bytes -= bytes.len();
                    return Some(bytes);
                }
                if queue.finished {
                    return None;
                }
            }
            notified.await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(length: usize) -> Bytes {
        vec![7; length].into()
    }

    fn block_on<T>(future: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime")
            .block_on(future)
    }

    #[test]
    fn events_and_states_come_out_in_order_then_it_finishes() {
        let outbox = Outbox::new(100);
        outbox.send_event(bytes(10)).expect("room");
        outbox.send_state(bytes(20)).expect("room");
        assert_eq!(outbox.queued_bytes(), 30);
        outbox.finish();
        // nothing is queued after finishing
        outbox.send_event(bytes(5)).expect("ignored");
        let written = block_on(async {
            let mut written = Vec::new();
            while let Some(bytes) = outbox.next().await {
                written.push(bytes.len());
            }
            written
        });
        assert_eq!(written, [10, 20]);
        assert_eq!(outbox.queued_bytes(), 0);
    }

    /// Back-pressure (D18): bytes over the bound close the connection at once.
    #[test]
    fn an_outbox_over_its_bound_aborts_the_connection() {
        let outbox = Outbox::new(100);
        for _ in 0..4 {
            outbox.send_state(bytes(25)).expect("room");
        }
        assert_eq!(outbox.send_state(bytes(1)), Err(Overflow));
        assert!(outbox.is_aborted());
        assert_eq!(block_on(outbox.next()), None);
    }

    #[test]
    fn a_waiting_writer_is_woken_by_a_send() {
        let outbox = Outbox::new(100);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .build()
            .expect("a runtime");
        let writer = {
            let outbox = Arc::clone(&outbox);
            runtime.spawn(async move { outbox.next().await.map(|bytes| bytes.len()) })
        };
        outbox.send_event(bytes(3)).expect("room");
        assert_eq!(runtime.block_on(writer).expect("the writer ends"), Some(3));
    }
}
