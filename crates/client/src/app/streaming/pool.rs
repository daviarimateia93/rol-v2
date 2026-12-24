//! A small pool of loader threads (milestone 7, D7 (a)): our own `std::thread`s, no
//! dependency. Generic: a job goes in, its result comes out; the cell is its first use, and
//! milestone 9 loads props with it too.
//!
//! - **Channels** (`std::sync::mpsc`): jobs go to the threads through one channel, whose
//!   receiving end the threads share behind a `Mutex` (a plain `mpsc` receiver has one
//!   owner); results come back through another, which the frame thread drains.
//! - **The frame never waits**: [`Pool::poll`] uses `try_recv`, which answers at once
//!   whether a result is there or not. Only [`Pool::wait`] blocks: before the first frame,
//!   and in the verification mode (D10).
//! - **A panic is an error, not a hang**: each job runs inside `catch_unwind`, so a panic
//!   becomes a failed result naming the job and the thread goes on. And only the threads
//!   hold the results channel's sending ends, so if they all died the channel would be
//!   *disconnected*, which `recv` reports instead of blocking forever: a wait can never
//!   hang on a dead pool.

use std::panic::{self, AssertUnwindSafe};
use std::sync::mpsc::{self, Receiver, RecvError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};

/// A job and what came of it: its output, or the message of the panic it caused.
#[derive(Debug)]
pub struct Finished<J, O> {
    pub job: J,
    pub output: Result<O, String>,
}

/// What a non-blocking look at the results found.
#[derive(Debug)]
pub enum Polled<T> {
    Ready(T),
    /// Nothing finished yet.
    Pending,
    /// The threads are gone: the jobs in flight will never finish.
    Lost,
}

pub struct Pool<J, O> {
    jobs: Sender<J>,
    results: Receiver<Finished<J, O>>,
    in_flight: usize,
}

/// The text of a panic's payload (`panic!` gives a `&str` or a `String`).
fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic without a message".to_owned())
}

impl<J: Send + 'static, O: Send + 'static> Pool<J, O> {
    /// `threads` threads named `name 0`, `name 1`... running `work` on each job.
    pub fn new(name: &str, threads: usize, work: impl Fn(&J) -> O + Send + Sync + 'static) -> Self {
        let (jobs, job_receiver) = mpsc::channel::<J>();
        let job_receiver = Arc::new(Mutex::new(job_receiver));
        let (result_sender, results) = mpsc::channel();
        let work = Arc::new(work);
        for index in 0..threads {
            let (receiver, sender, work) = (
                Arc::clone(&job_receiver),
                result_sender.clone(),
                Arc::clone(&work),
            );
            std::thread::Builder::new()
                .name(format!("{name} {index}"))
                .spawn(move || {
                    loop {
                        // one thread at a time waits for the next job; the lock is released
                        // before the job runs
                        let job = receiver
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .recv();
                        let Ok(job) = job else {
                            break; // the pool was dropped
                        };
                        let output = panic::catch_unwind(AssertUnwindSafe(|| work(&job)))
                            .map_err(panic_message);
                        if sender.send(Finished { job, output }).is_err() {
                            break; // nobody listens any more
                        }
                    }
                })
                .expect("the system starts a loader thread");
        }
        // only the threads hold senders: if they all end, the channel disconnects
        drop(result_sender);
        Self {
            jobs,
            results,
            in_flight: 0,
        }
    }

    /// Queues a job for the next free thread.
    pub fn submit(&mut self, job: J) {
        // fails only when every thread is gone, which `poll` and `wait` then report
        if self.jobs.send(job).is_ok() {
            self.in_flight += 1;
        }
    }

    /// Jobs submitted whose results were not taken yet.
    #[cfg(test)]
    pub fn in_flight(&self) -> usize {
        self.in_flight
    }

    /// A finished job, if one is ready, without waiting.
    pub fn poll(&mut self) -> Polled<Finished<J, O>> {
        match self.results.try_recv() {
            Ok(finished) => {
                self.in_flight -= 1;
                Polled::Ready(finished)
            }
            Err(TryRecvError::Empty) => Polled::Pending,
            Err(TryRecvError::Disconnected) => {
                self.in_flight = 0;
                Polled::Lost
            }
        }
    }

    /// The next finished job, waiting for it; `None` when nothing is in flight, or when
    /// the threads are gone (the jobs in flight are lost, never awaited forever).
    pub fn wait(&mut self) -> Option<Finished<J, O>> {
        if self.in_flight == 0 {
            return None;
        }
        match self.results.recv() {
            Ok(finished) => {
                self.in_flight -= 1;
                Some(finished)
            }
            Err(RecvError) => {
                self.in_flight = 0;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn every_job_comes_back_with_its_result() {
        let mut pool = Pool::new("test", 3, |job: &u32| job * 10);
        for job in 0..20 {
            pool.submit(job);
        }
        assert_eq!(pool.in_flight(), 20);
        let mut seen = BTreeSet::new();
        while let Some(finished) = pool.wait() {
            assert_eq!(finished.output, Ok(finished.job * 10));
            seen.insert(finished.job);
        }
        assert_eq!(seen, (0..20).collect());
        assert_eq!(pool.in_flight(), 0);
        assert!(matches!(pool.poll(), Polled::Pending));
        assert!(pool.wait().is_none(), "nothing in flight: no wait");
    }

    /// A panicking job becomes an error naming its message; the thread goes on with the
    /// other jobs and no wait hangs.
    #[test]
    fn a_panicking_job_is_an_error_and_the_pool_goes_on() {
        let mut pool = Pool::new("test", 1, |job: &u32| {
            assert!(*job != 3, "job {job} is broken");
            *job
        });
        for job in 0..6 {
            pool.submit(job);
        }
        let mut results = Vec::new();
        while let Some(finished) = pool.wait() {
            results.push((finished.job, finished.output));
        }
        assert_eq!(results.len(), 6);
        let (_, broken) = results.iter().find(|(job, _)| *job == 3).expect("job 3");
        let message = broken.as_ref().expect_err("a panic");
        assert!(message.contains("job 3 is broken"), "{message}");
        assert!(results.iter().filter(|(_, output)| output.is_ok()).count() == 5);
    }

    /// Without threads (or once they are all gone) the results channel is disconnected:
    /// waiting returns instead of blocking forever, and polling says the jobs are lost.
    #[test]
    fn a_pool_without_threads_never_hangs_a_wait() {
        let mut pool = Pool::new("dead", 0, |job: &u32| *job);
        pool.submit(1);
        assert!(pool.wait().is_none());
        assert_eq!(pool.in_flight(), 0);
        pool.submit(2);
        assert!(matches!(pool.poll(), Polled::Lost));
    }

    /// Polling never waits: a job still running (held by a gate) gives `Pending` at once.
    #[test]
    fn polling_never_waits_for_a_running_job() {
        let (open, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let mut pool = Pool::new("gated", 1, move |job: &u32| {
            let _ = gate.lock().unwrap_or_else(PoisonError::into_inner).recv();
            *job
        });
        pool.submit(7);
        for _ in 0..100 {
            assert!(matches!(pool.poll(), Polled::Pending));
        }
        open.send(()).expect("the job waits for it");
        let finished = pool.wait().expect("the job finishes");
        assert_eq!(finished.output, Ok(7));
    }
}
