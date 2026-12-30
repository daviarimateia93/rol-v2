//! The client's side of the handshake (milestone 13, D3, D15), shared by the game client and the
//! bots, so the end-to-end tests, which run bots, also run the handshake the client uses.
//!
//! The client sends its preamble and `Hello` ([`hello`]); the server answers with its own
//! preamble, then `Welcome`, or `Rejected` (or `Disconnected`) and closes. [`read_answer`] reads
//! that answer from the bytes received so far: pure, no socket.

use crate::codec::{MessageReader, ReadError, encode};
use crate::messages::{
    ActorId, ActorPresent, ClientMessage, DisconnectReason, RejectReason, ServerMessage,
};
use crate::preamble::{Preamble, PreambleError};

/// What the server said when it let the client in.
#[derive(Debug, Clone, PartialEq)]
pub struct Welcome {
    /// The client's own player.
    pub player: ActorId,
    /// The server's tick.
    pub tick: u64,
    /// The radius of the area of interest, in meters (D2): for the debug drawing.
    pub area_of_interest: f32,
    /// Who is in view, the client's own player included.
    pub actors: Vec<ActorPresent>,
}

/// Why the handshake failed.
#[derive(Debug, Clone, PartialEq)]
pub enum HandshakeError {
    /// The server's bytes do not start with the preamble: not one of our servers.
    NotOurServer(PreambleError),
    /// The server speaks another protocol version.
    OtherVersion(u32),
    /// The server walks by other rules (D8 (b')): a client and a server of different commits.
    RulesMismatch { server_rules_version: u64 },
    /// The server refused the `Hello` for another reason.
    Rejected(RejectReason),
    /// The server closed the connection before letting the client in, saying why.
    Disconnected(DisconnectReason),
    /// A message that does not decode.
    Malformed(ReadError),
    /// A message that is not an answer to `Hello`.
    Unexpected(String),
    /// The welcome lacked the own player's authoritative walk.
    InvalidWelcome,
}

impl std::fmt::Display for HandshakeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotOurServer(error) => write!(f, "not a server of this game: {error}"),
            Self::OtherVersion(version) => write!(
                f,
                "the server speaks protocol {version}, this client {}",
                crate::PROTOCOL_VERSION
            ),
            Self::Rejected(RejectReason::DataMismatch { server_data_hash }) => write!(
                f,
                "the server has other data (data hash {server_data_hash:#x}): both sides must \
                 cook the same region (`cargo xtask cook`)"
            ),
            Self::Rejected(RejectReason::TablesMismatch { server_tables_hash }) => write!(
                f,
                "the server has other combat tables (hash {server_tables_hash:#x}): both sides \
                 must use the same files under assets/tables"
            ),
            Self::RulesMismatch {
                server_rules_version,
            } => write!(
                f,
                "the server walks by other rules (rules version {server_rules_version:#x}): \
                 build the client and the server from the same commit"
            ),
            Self::Rejected(reason) => write!(f, "refused: {reason:?}"),
            Self::Disconnected(reason) => write!(f, "disconnected: {reason:?}"),
            Self::Malformed(error) => write!(f, "the server's answer does not decode: {error}"),
            Self::Unexpected(message) => write!(f, "{message} before the welcome"),
            Self::InvalidWelcome => f.write_str("welcome without a valid own walk"),
        }
    }
}

impl std::error::Error for HandshakeError {}

/// The bytes a client opens a connection with: its preamble, then `Hello` with its name, the
/// region and combat-table hashes and the version of its rules (`rol_sim::RULES_VERSION`, which this
/// crate cannot name: it knows no rules).
pub fn hello(name: &str, data_hash: u64, tables_hash: u64, rules_version: u64) -> Vec<u8> {
    let mut bytes = Preamble::ours().encode().to_vec();
    encode(
        &ClientMessage::Hello {
            data_hash,
            tables_hash,
            rules_version,
            name: name.to_owned(),
        },
        &mut bytes,
    );
    bytes
}

/// Reads the server's answer from what `reader` holds: `None` until it is all there (read more
/// bytes and ask again), then the welcome or why the client was not let in. The server's
/// preamble is taken from the reader on the first call that finds it, so call this until it
/// gives an answer, with `preamble_read` kept between the calls.
pub fn read_answer(
    reader: &mut MessageReader,
    preamble_read: &mut bool,
) -> Result<Option<Welcome>, HandshakeError> {
    if !*preamble_read {
        let Some(preamble) = reader
            .read_preamble()
            .map_err(HandshakeError::NotOurServer)?
        else {
            return Ok(None);
        };
        if !preamble.is_ours() {
            return Err(HandshakeError::OtherVersion(preamble.version));
        }
        *preamble_read = true;
    }
    match reader
        .read_message::<ServerMessage>()
        .map_err(HandshakeError::Malformed)?
    {
        None => Ok(None),
        Some(ServerMessage::Welcome {
            player,
            tick,
            area_of_interest,
            actors,
        }) => {
            if !actors.iter().any(|actor| {
                actor.id == player
                    && matches!(actor.what, crate::ActorKind::Player { .. })
                    && actor.walk.speed.is_finite()
                    && actor.walk.speed > 0.0
            }) {
                return Err(HandshakeError::InvalidWelcome);
            }
            Ok(Some(Welcome {
                player,
                tick,
                area_of_interest,
                actors,
            }))
        }
        Some(ServerMessage::Rejected {
            reason:
                RejectReason::RulesMismatch {
                    server_rules_version,
                },
        }) => Err(HandshakeError::RulesMismatch {
            server_rules_version,
        }),
        Some(ServerMessage::Rejected { reason }) => Err(HandshakeError::Rejected(reason)),
        Some(ServerMessage::Disconnected { reason }) => Err(HandshakeError::Disconnected(reason)),
        Some(other) => Err(HandshakeError::Unexpected(format!("{other:?}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::encode_to_vec;
    use crate::messages::{Position, WalkState};

    fn welcome() -> ServerMessage {
        ServerMessage::Welcome {
            player: 4,
            tick: 114,
            area_of_interest: 150.0,
            actors: vec![ActorPresent {
                id: 4,
                what: crate::ActorKind::Player {
                    name: "Owner".into(),
                },
                health: 100,
                maximum_health: 100,
                facing: [0.0, 1.0],
                walk: WalkState {
                    tick: 114,
                    from: Position {
                        x: 9.0,
                        y: 0.0,
                        z: 13.0,
                    },
                    goal: None,
                    speed: 5.0,
                },
                equipment: None,
            }],
        }
    }

    /// Reads `answer` one byte at a time, as a slow network would deliver it.
    fn answer_of(answer: &[u8]) -> Result<Option<Welcome>, HandshakeError> {
        let mut reader = MessageReader::new(1 << 20);
        let mut preamble_read = false;
        let mut last = Ok(None);
        for byte in answer {
            reader.push(&[*byte]);
            last = read_answer(&mut reader, &mut preamble_read);
            if !matches!(last, Ok(None)) {
                break;
            }
        }
        last
    }

    fn server(preamble: Preamble, message: &ServerMessage) -> Vec<u8> {
        let mut bytes = preamble.encode().to_vec();
        bytes.extend(encode_to_vec(message));
        bytes
    }

    #[test]
    fn the_client_opens_with_its_preamble_and_hello() {
        let mut reader = MessageReader::new(1024);
        reader.push(&hello("Owner", 0xB16F, 0xC01A, 0x5EED));
        assert_eq!(reader.read_preamble(), Ok(Some(Preamble::ours())));
        assert_eq!(
            reader.read_message::<ClientMessage>(),
            Ok(Some(ClientMessage::Hello {
                data_hash: 0xB16F,
                tables_hash: 0xC01A,
                rules_version: 0x5EED,
                name: "Owner".into()
            }))
        );
    }

    #[test]
    fn a_welcome_lets_the_client_in_whatever_the_split() {
        let Ok(Some(welcomed)) = answer_of(&server(Preamble::ours(), &welcome())) else {
            panic!("welcomed");
        };
        assert_eq!((welcomed.player, welcomed.tick), (4, 114));
        assert_eq!(welcomed.actors.len(), 1);
    }

    /// The handshake's refusals, each named: another version (whatever follows the preamble),
    /// another data hash, other rules, a full space, a taken or invalid name, a disconnection,
    /// bytes that are not the protocol and a message that is not an answer.
    #[test]
    fn every_refusal_is_named() {
        let other = Preamble {
            version: crate::PROTOCOL_VERSION + 1,
        };
        let mut other_version = other.encode().to_vec();
        other_version.extend_from_slice(&[0xFF; 12]);
        assert_eq!(
            answer_of(&other_version),
            Err(HandshakeError::OtherVersion(crate::PROTOCOL_VERSION + 1))
        );
        let old = server(Preamble { version: 6 }, &welcome());
        assert_eq!(answer_of(&old), Err(HandshakeError::OtherVersion(6)));
        for reason in [
            RejectReason::DataMismatch {
                server_data_hash: 7,
            },
            RejectReason::ServerFull,
            RejectReason::NameTaken,
            RejectReason::InvalidName,
        ] {
            let refused = server(Preamble::ours(), &ServerMessage::Rejected { reason });
            assert_eq!(answer_of(&refused), Err(HandshakeError::Rejected(reason)));
        }
        let timed_out = server(
            Preamble::ours(),
            &ServerMessage::Disconnected {
                reason: DisconnectReason::HandshakeTimedOut,
            },
        );
        assert_eq!(
            answer_of(&timed_out),
            Err(HandshakeError::Disconnected(
                DisconnectReason::HandshakeTimedOut
            ))
        );
        assert!(matches!(
            answer_of(b"HTTP/1.1 400 Bad Request"),
            Err(HandshakeError::NotOurServer(_))
        ));
        let other_rules = server(
            Preamble::ours(),
            &ServerMessage::Rejected {
                reason: RejectReason::RulesMismatch {
                    server_rules_version: 0xABC,
                },
            },
        );
        let refused = answer_of(&other_rules);
        assert_eq!(
            refused,
            Err(HandshakeError::RulesMismatch {
                server_rules_version: 0xABC
            })
        );
        assert!(
            refused
                .expect_err("refused")
                .to_string()
                .contains("same commit")
        );
        let early_pong = server(
            Preamble::ours(),
            &ServerMessage::Pong {
                id: 1,
                tick: 1,
                into_tick: 0,
            },
        );
        assert!(matches!(
            answer_of(&early_pong),
            Err(HandshakeError::Unexpected(_))
        ));
        let mut malformed = Preamble::ours().encode().to_vec();
        malformed.extend_from_slice(&[1, 0, 0, 0, 0xEE]);
        assert!(matches!(
            answer_of(&malformed),
            Err(HandshakeError::Malformed(_))
        ));
        let data_hash = HandshakeError::Rejected(RejectReason::DataMismatch {
            server_data_hash: 7,
        });
        assert!(data_hash.to_string().contains("cargo xtask cook"));
    }
}
