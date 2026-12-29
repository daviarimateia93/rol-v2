//! A link fed by code (milestone 13, scope item 5): the server's messages are pushed through a
//! [`Script`], what the client sends is recorded there. The tests and the captures use it.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

use super::{ClientMessage, Link, NetEvent, ServerMessage, Traffic};

#[derive(Debug, Default)]
struct Shared {
    arriving: VecDeque<NetEvent>,
    sent: Vec<ClientMessage>,
}

/// The client's side.
#[derive(Debug)]
pub struct ScriptedLink {
    shared: Arc<Mutex<Shared>>,
}

/// The script's side: what "the server" says, and what the client sent.
#[derive(Debug, Clone)]
pub struct Script {
    shared: Arc<Mutex<Shared>>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().expect("a script's lock is never poisoned")
}

impl ScriptedLink {
    /// A link and the script that feeds it.
    pub fn new() -> (Self, Script) {
        let shared = Arc::new(Mutex::new(Shared::default()));
        (
            Self {
                shared: Arc::clone(&shared),
            },
            Script { shared },
        )
    }
}

impl Script {
    /// The server says `message`; the client reads it at its next frame.
    pub fn push(&self, message: ServerMessage) {
        lock(&self.shared)
            .arriving
            .push_back(NetEvent::Message(message));
    }

    /// The connection is lost.
    #[cfg(test)]
    pub fn lose(&self, reason: &str) {
        lock(&self.shared)
            .arriving
            .push_back(NetEvent::Lost(reason.to_owned()));
    }

    /// What the client sent so far.
    #[cfg(test)]
    pub fn sent(&self) -> Vec<ClientMessage> {
        lock(&self.shared).sent.clone()
    }
}

impl Link for ScriptedLink {
    fn receive(&mut self, into: &mut Vec<NetEvent>) {
        into.extend(lock(&self.shared).arriving.drain(..));
    }

    fn send(&mut self, message: &ClientMessage) {
        lock(&self.shared).sent.push(message.clone());
    }

    fn traffic(&self) -> Traffic {
        Traffic::default()
    }
}
