//! The game master's console (milestone 13, D9 (iii)): commands typed on the server's standard
//! input. Whoever runs the server is the game master; there is no protocol message to abuse.
//! Every command is logged naming who (the console), what and the target (the audit log is
//! milestone 30's), and its answer goes through the log too (the `print_stdout` lint).
//!
//! This module only parses a line into a [`ConsoleCommand`]; the tick loop carries it out at
//! its next tick, as every other operation on the space.

use std::fmt;

/// A game master's command from the console.
#[derive(Debug, Clone, PartialEq)]
pub enum ConsoleCommand {
    /// `teleport <name> <x> <z>`: the player stands at once on the walkable ground there.
    Teleport { name: String, x: f32, z: f32 },
    /// `spawn <kind> <x> <z>`: one monster of the table's numeric kind.
    Spawn { kind: u16, x: f32, z: f32 },
    /// `heal <name>`: restore a living player's health.
    Heal { name: String },
    /// `kick <name>`: the player is told `Disconnected` (kicked) and leaves.
    Kick { name: String },
    /// `list`: who is online, with their positions.
    List,
    /// `metrics`: the tick's measures so far in this window, the players, the connections and
    /// the bytes.
    Metrics,
    /// `help`: the commands.
    Help,
}

impl fmt::Display for ConsoleCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Teleport { name, x, z } => write!(f, "teleport {name} {x} {z}"),
            Self::Spawn { kind, x, z } => write!(f, "spawn {kind} {x} {z}"),
            Self::Heal { name } => write!(f, "heal {name}"),
            Self::Kick { name } => write!(f, "kick {name}"),
            Self::List => write!(f, "list"),
            Self::Metrics => write!(f, "metrics"),
            Self::Help => write!(f, "help"),
        }
    }
}

/// What the console says about its commands.
pub const CONSOLE_HELP: &str = "console commands: teleport <name> <x> <z> | spawn <kind> <x> <z> | heal <name> | kick <name> | list | \
                                metrics | help";

/// Reads a typed line: a command, or why it is not one. An empty line is `None`.
pub fn parse(line: &str) -> Option<Result<ConsoleCommand, String>> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let (&verb, arguments) = words.split_first()?;
    let number = |word: &str| {
        word.parse::<f32>()
            .ok()
            .filter(|value| value.is_finite())
            .ok_or_else(|| format!("{word:?} is not a number of meters"))
    };
    let spawn = |kind: &str, x: &str, z: &str| {
        let kind = kind
            .parse::<u16>()
            .map_err(|_| format!("{kind:?} is not a numeric monster kind"))?;
        Ok(ConsoleCommand::Spawn {
            kind,
            x: number(x)?,
            z: number(z)?,
        })
    };
    Some(match (verb, arguments) {
        ("teleport", [name, x, z]) => number(x).and_then(|x| {
            number(z).map(|z| ConsoleCommand::Teleport {
                name: (*name).to_owned(),
                x,
                z,
            })
        }),
        ("spawn", [kind, x, z]) => spawn(kind, x, z),
        ("heal", [name]) => Ok(ConsoleCommand::Heal {
            name: (*name).to_owned(),
        }),
        ("kick", [name]) => Ok(ConsoleCommand::Kick {
            name: (*name).to_owned(),
        }),
        ("list", []) => Ok(ConsoleCommand::List),
        ("metrics", []) => Ok(ConsoleCommand::Metrics),
        ("help", []) => Ok(ConsoleCommand::Help),
        _ => Err(format!("not a command: {line:?}; {CONSOLE_HELP}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_console_reads_its_commands() {
        assert_eq!(
            parse("teleport Owner 120.5 -3000"),
            Some(Ok(ConsoleCommand::Teleport {
                name: "Owner".into(),
                x: 120.5,
                z: -3000.0
            }))
        );
        assert_eq!(
            parse("  kick   bot-3 "),
            Some(Ok(ConsoleCommand::Kick {
                name: "bot-3".into()
            }))
        );
        assert_eq!(parse("list"), Some(Ok(ConsoleCommand::List)));
        assert_eq!(parse("metrics"), Some(Ok(ConsoleCommand::Metrics)));
        assert_eq!(parse("help"), Some(Ok(ConsoleCommand::Help)));
        assert_eq!(parse("   "), None);
    }

    #[test]
    fn anything_else_is_refused_with_the_commands() {
        for bad in [
            "teleport Owner 1",
            "teleport Owner x 2",
            "teleport Owner 1 NaN",
            "kick",
            "kick a b",
            "list all",
            "spawn wolf",
        ] {
            let refused = parse(bad).expect("a line").expect_err(bad);
            assert!(
                refused.contains("not a") || refused.contains("console commands"),
                "{refused}"
            );
        }
    }

    #[test]
    fn a_command_reads_back_as_typed() {
        let command = ConsoleCommand::Teleport {
            name: "Owner".into(),
            x: 1.5,
            z: -2.0,
        };
        assert_eq!(parse(&command.to_string()), Some(Ok(command)));
    }
}
