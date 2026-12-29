//! A link through a simulated bad connection (milestone 14, D9 (α)): `rol-protocol`'s conditioner
//! each way around another link, so the window shows on one machine what 150 ms of round trip,
//! jitter and loss do. What the client sends is held until its time and then handed to the link
//! beneath; what arrives is held until its time and then given to the frame. Nothing waits: the
//! held messages are released whenever the frame asks for what arrived, as every frame does.

use std::time::Duration;

use rol_protocol::{Conditioner, Conditions};

use super::{ClientMessage, Link, NetEvent, Traffic};

/// The time now, on the client's clock.
pub type Now = Box<dyn Fn() -> Duration + Send>;

/// A link behind a conditioner, each way.
pub struct ConditionedLink {
    inner: Box<dyn Link + Send>,
    now: Now,
    up: Conditioner<ClientMessage>,
    down: Conditioner<NetEvent>,
    /// Memory reused between frames.
    released: Vec<ClientMessage>,
    arrived: Vec<NetEvent>,
}

impl ConditionedLink {
    /// `inner` behind `conditions` each way (the way down seeded apart), on the clock `now`.
    pub fn new(inner: Box<dyn Link + Send>, conditions: Conditions, now: Now) -> Self {
        Self {
            inner,
            now,
            up: Conditioner::new(conditions),
            down: Conditioner::new(conditions.with_seed(conditions.seed ^ 0xD0)),
            released: Vec::new(),
            arrived: Vec::new(),
        }
    }

    /// Hands the messages whose time has come to the link beneath.
    fn release_up(&mut self, now: Duration) {
        self.up.receive(now, &mut self.released);
        for message in self.released.drain(..) {
            self.inner.send(&message);
        }
    }
}

impl Link for ConditionedLink {
    fn receive(&mut self, into: &mut Vec<NetEvent>) {
        let now = (self.now)();
        self.release_up(now);
        self.inner.receive(&mut self.arrived);
        for event in self.arrived.drain(..) {
            self.down.send(now, event);
        }
        self.down.receive(now, into);
    }

    fn send(&mut self, message: &ClientMessage) {
        let now = (self.now)();
        self.up.send(now, message.clone());
        self.release_up(now);
    }

    fn traffic(&self) -> Traffic {
        self.inner.traffic()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use rol_protocol::ServerMessage;

    use super::*;
    use crate::net::ScriptedLink;

    /// The conditioned link holds both ways for their time and never waits: messages sent go to
    /// the link beneath half the round trip later, messages arriving are given to the frame half
    /// the round trip after they arrived, in order.
    #[test]
    fn a_conditioned_link_holds_both_ways_and_never_waits() {
        let (inner, script) = ScriptedLink::new();
        let time = Arc::new(Mutex::new(Duration::ZERO));
        let now = {
            let time = Arc::clone(&time);
            Box::new(move || *time.lock().expect("never poisoned")) as Now
        };
        let conditions = Conditions::new(Duration::from_millis(100), Duration::ZERO, 0.0, 1);
        let mut link = ConditionedLink::new(Box::new(inner), conditions, now);
        let set = |ms: u64| *time.lock().expect("never poisoned") = Duration::from_millis(ms);
        link.send(&ClientMessage::Ping { id: 1 });
        script.push(ServerMessage::Pong {
            id: 0,
            tick: 1,
            into_tick: 0,
        });
        let mut arrived = Vec::new();
        link.receive(&mut arrived);
        assert!(arrived.is_empty());
        assert!(script.sent().is_empty());
        set(49);
        link.receive(&mut arrived);
        assert!(arrived.is_empty() && script.sent().is_empty());
        set(50);
        link.receive(&mut arrived);
        assert_eq!(script.sent(), [ClientMessage::Ping { id: 1 }]);
        assert_eq!(arrived.len(), 1);
    }
}
