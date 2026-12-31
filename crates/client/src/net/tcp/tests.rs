//! The client's connection against a fake server: a listener in the test, answering by hand
//! with `rol-protocol`'s encoder. Every wait has a deadline.

use std::net::TcpListener;
use std::thread::JoinHandle;

use rol_protocol::{ActorPresent, Position, Preamble, RejectReason, WalkState, encode};

use super::*;

const DEADLINE: Duration = Duration::from_secs(10);

fn at(x: f32) -> Position {
    Position { x, y: 0.0, z: 13.0 }
}

fn welcome() -> ServerMessage {
    ServerMessage::Welcome {
        player: 3,
        tick: 40,
        area_of_interest: 150.0,
        actors: vec![ActorPresent {
            id: 3,
            what: rol_protocol::ActorKind::Player { name: "me".into() },
            health: 100,
            maximum_health: 100,
            facing: [0.0, 1.0],
            walk: WalkState {
                tick: 41,
                from: at(9.0),
                goal: None,
                speed: 5.0,
            },
            equipment: None,
        }],
    }
}

/// A fake server on a port of its own: it reads the client's preamble and `Hello`, answers
/// with `preamble` and `messages`, then does what `then` says with the connection.
fn fake_server(
    preamble: Preamble,
    messages: Vec<ServerMessage>,
    then: impl FnOnce(TcpStream) + Send + 'static,
) -> (SocketAddr, JoinHandle<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let addr = listener.local_addr().expect("an address");
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("a client");
        // the preamble and the Hello, however the reads split them
        let mut received = Vec::new();
        let mut reader = MessageReader::new(1024);
        let mut buffer = [0; 64];
        loop {
            let count = stream.read(&mut buffer).expect("the preamble and hello");
            assert!(count > 0, "the client closed before its hello");
            received.extend_from_slice(&buffer[..count]);
            reader.push(&buffer[..count]);
            if reader.read_preamble().expect("a preamble").is_some() {
                break;
            }
        }
        while reader
            .read_message::<ClientMessage>()
            .expect("a hello")
            .is_none()
        {
            let count = stream.read(&mut buffer).expect("the hello");
            assert!(count > 0, "the client closed before its hello");
            received.extend_from_slice(&buffer[..count]);
            reader.push(&buffer[..count]);
        }
        let mut answer = preamble.encode().to_vec();
        for message in &messages {
            encode(message, &mut answer);
        }
        stream.write_all(&answer).expect("answered");
        then(stream);
        received
    });
    (addr, server)
}

fn wait_for(link: &mut TcpLink, mut done: impl FnMut(&[NetEvent]) -> bool) -> Vec<NetEvent> {
    let deadline = Instant::now() + DEADLINE;
    let mut events = Vec::new();
    while Instant::now() < deadline {
        link.receive(&mut events);
        if done(&events) {
            return events;
        }
        std::thread::yield_now();
    }
    panic!("never received what was expected: {events:?}");
}

#[test]
fn the_client_joins_and_reads_what_the_server_sends() {
    let state = ServerMessage::Pong {
        id: 0,
        tick: 41,
        into_tick: 1_000,
    };
    let (addr, server) = fake_server(Preamble::ours(), vec![welcome(), state.clone()], |_| {});
    let (mut link, welcomed) = TcpLink::connect(addr, "me", 7, 11, DEADLINE).expect("joins");
    assert_eq!((welcomed.player, welcomed.tick), (3, 40));
    let events = wait_for(&mut link, |events| !events.is_empty());
    assert_eq!(events[0], NetEvent::Message(state));
    // what the client said: its preamble, then Hello with its name, data hash and rules
    let mut reader = MessageReader::new(1024);
    reader.push(&server.join().expect("the fake server"));
    assert_eq!(reader.read_preamble(), Ok(Some(Preamble::ours())));
    assert_eq!(
        reader.read_message::<ClientMessage>(),
        Ok(Some(ClientMessage::Hello {
            data_hash: 7,
            tables_hash: 11,
            rules_version: rol_sim::RULES_VERSION,
            name: "me".into()
        }))
    );
    assert!(link.traffic().bytes_in > 0 && link.traffic().bytes_out > 0);
}

#[test]
fn a_refusal_or_another_version_fails_the_join_naming_it() {
    let (addr, _server) = fake_server(
        Preamble::ours(),
        vec![ServerMessage::Rejected {
            reason: RejectReason::NameTaken,
        }],
        |_| {},
    );
    assert_eq!(
        TcpLink::connect(addr, "me", 7, 11, DEADLINE).err(),
        Some(ConnectError::Handshake(HandshakeError::Rejected(
            RejectReason::NameTaken
        )))
    );
    let version = rol_protocol::PROTOCOL_VERSION + 1;
    let (addr, _server) = fake_server(Preamble { version }, Vec::new(), |_| {});
    let refused = TcpLink::connect(addr, "me", 7, 11, DEADLINE).err();
    assert_eq!(
        refused,
        Some(ConnectError::Handshake(HandshakeError::OtherVersion(
            version
        )))
    );
    assert!(
        refused
            .expect("refused")
            .to_string()
            .contains(&format!("protocol {version}"))
    );
}

/// A server that never answers fails the start after the time limit (planner review).
#[test]
fn a_silent_server_fails_the_join_in_time() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let addr = listener.local_addr().expect("an address");
    let started = Instant::now();
    let refused = TcpLink::connect(addr, "me", 7, 11, Duration::from_millis(200)).err();
    assert_eq!(refused, Some(ConnectError::TimedOut));
    assert!(started.elapsed() < DEADLINE);
    drop(listener);
}

/// CONVENTIONS 9 for the network: with a server that welcomes the client and then neither
/// sends nor reads anything, thirty frames' worth of receiving and sending return at once (if
/// a frame waited, they would never return); through the network conditioner too (milestone 14,
/// D9), which holds messages for its time without ever waiting.
#[test]
fn the_frame_never_waits_for_the_network() {
    for conditioned in [false, true] {
        frames_never_wait(conditioned);
    }
}

fn frames_never_wait(conditioned: bool) {
    let (hold, held) = mpsc::channel::<()>();
    let (addr, server) = fake_server(Preamble::ours(), vec![welcome()], move |stream| {
        // silent until the test is over
        let _ = held.recv();
        drop(stream);
    });
    let (tcp, _) = TcpLink::connect(addr, "me", 7, 11, DEADLINE).expect("joins");
    let mut link: Box<dyn Link + Send> = if conditioned {
        let start = Instant::now();
        let conditions = rol_protocol::Conditions::new(
            Duration::from_millis(150),
            Duration::from_millis(20),
            0.02,
            1,
        );
        Box::new(crate::net::ConditionedLink::new(
            Box::new(tcp),
            conditions,
            Box::new(move || start.elapsed()),
        ))
    } else {
        Box::new(tcp)
    };
    let (done, finished) = mpsc::channel();
    let frames = std::thread::spawn(move || {
        let mut events = Vec::new();
        for frame in 0..30 {
            link.receive(&mut events);
            for _ in 0..200 {
                link.send(&ClientMessage::WalkTo {
                    tick: frame,
                    x: frame as f32,
                    z: 1.0,
                });
            }
        }
        let _ = done.send(events.len());
        link
    });
    let returned = finished.recv_timeout(DEADLINE);
    drop(hold);
    assert_eq!(returned, Ok(0), "a frame waited for the network");
    drop(frames.join().expect("the frames ran"));
    server.join().expect("the fake server");
}

/// A lost connection arrives as an event naming why; nothing is sent after it.
#[test]
fn a_lost_connection_is_an_event() {
    let (addr, _server) = fake_server(Preamble::ours(), vec![welcome()], drop);
    let (mut link, _) = TcpLink::connect(addr, "me", 7, 11, DEADLINE).expect("joins");
    let events = wait_for(&mut link, |events| {
        events
            .iter()
            .any(|event| matches!(event, NetEvent::Lost(_)))
    });
    assert!(
        matches!(&events[..], [NetEvent::Lost(reason)] if reason.contains("closed")),
        "{events:?}"
    );
    link.send(&ClientMessage::KeepAlive);
}
