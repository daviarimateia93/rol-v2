//! Command-line options.
//!
//! Without options the client opens its window; the options of the world it shows (milestone
//! 12: the sun's elevation, the shadows' reach) work in the window and in captures. The
//! verification mode renders a
//! fixed number of frames without a window, writes the last one to a BMP file and
//! exits: how an agent (or a test) sees a frame without a screen or a mouse.

use std::ffi::OsString;
use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;

use glam::Vec2;

use crate::scene::ViewMode;
use crate::ui::Language;

pub const USAGE: &str = "\
usage: rol-client [world options]                  open the window, offline
       rol-client --connect <address:port> --name <name> [network options] [world options]
                                                  open the window, online: the own character
                                                  predicted, the others mirrors of the
                                                  server's (milestones 13 and 14); the name is
                                                  1 to 24 ASCII letters, digits, _ or -
       rol-client --frames <N> --capture <file.bmp> [--character | --far | --overview]
                  [--walk-to <x>,<z>] [--no-mipmaps] [--lod-tint] [--no-props]
                  [--no-shadows] [--cascade-tint] [world options]
                                                   render N frames offscreen (1/60 s each),
                                                   write the last one as BMP and exit;
                                                   without a view option, the main scene;
                                                   --character follows the character,
                                                   --far looks at the cube 8 km away,
                                                   --overview at the terrain around the origin,
                                                   --walk-to tells the character to walk to
                                                   that point at frame 0,
                                                   --no-mipmaps turns mipmaps off,
                                                   --lod-tint tints the terrain and the props
                                                   by level of detail (L in the window),
                                                   --no-props leaves the props out,
                                                   --no-shadows turns the shadows off,
                                                   --cascade-tint tints the receivers by
                                                   shadow cascade (K in the window)
       world options: --sun-elevation <degrees>    the sun's height above the horizon
                                                   (above 0, at most 90; today's direction)
                      --shadow-reach <meters>      how far shadows reach (at most the
                                                   smallest impostor distance)
                      --impostor-distance <meters> where trees become impostors (at most
                                                   their draw distance)
                      --effect-preview <impact|area|outline|crowd>
                                                  preview authored effects in the world
                      --exposure <multiplier>     adjust the fixed HDR exposure
                      --bloom <strength>          adjust bloom (0 disables it)
                      --character-study           preview the character rigs offline
                      --no-held-item              hide the player's held item
                      --capsule-actors            draw the legacy actor fixtures
       network options (online only): a simulated bad connection, both ways
                      --simulate-latency <ms>      a round trip added, half each way
                      --simulate-jitter <ms>       at most this much more each way
                      --simulate-loss <percent>    segments lost and sent again (TCP)
       window option: --language <en|pt-BR>         interface language (default en)
       rol-client --stress <report.md> [--commit <text>]
                                                   the world stress scene: renders its views
                                                   offscreen, measures each frame and writes
                                                   the report (run by `cargo xtask stress`,
                                                   in the release profile); --commit names
                                                   the code measured";

#[derive(Debug, Clone, PartialEq)]
pub enum Mode {
    /// The window, online with the server's options (milestone 13), offline without.
    Window(WorldOptions, Option<OnlineOptions>, Language),
    Capture(CaptureOptions),
    /// The world stress scene (milestone 10, D11).
    Stress(StressOptions),
}

#[derive(Debug, Clone, PartialEq)]
pub struct StressOptions {
    /// Where the report is written (Markdown).
    pub path: PathBuf,
    /// The code measured, named in the report (`cargo xtask stress` passes the commit).
    pub commit: String,
}

/// `--connect <address:port> --name <name>` (milestone 13): the window plays online.
#[derive(Debug, Clone, PartialEq)]
pub struct OnlineOptions {
    pub server: SocketAddr,
    pub name: String,
    /// A simulated bad connection around the link (milestone 14, D9 (α)), if asked for.
    pub simulate: Option<SimulatedNetwork>,
}

/// `--simulate-latency <ms>`, `--simulate-jitter <ms>`, `--simulate-loss <percent>` (milestone
/// 14, D9 (α)): the network conditioner around the window's link, both ways.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SimulatedNetwork {
    /// The round trip added, half each way.
    pub round_trip: std::time::Duration,
    /// The most each message is delayed on top of it, each way.
    pub jitter: std::time::Duration,
    /// The share of lost segments each way, from 0 to 1.
    pub loss: f64,
}

/// The options of the world shown, in the window and in captures (milestone 12).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WorldOptions {
    /// `--sun-elevation <degrees>` (D8): the sun's height above the horizon, its horizontal
    /// direction kept.
    pub sun_elevation: Option<f32>,
    /// `--shadow-reach <meters>` (D1): how far shadows reach, at most the smallest impostor
    /// distance.
    pub shadow_reach: Option<f32>,
    /// `--impostor-distance <meters>` (the owner's addition to D1): the impostor distance of
    /// every prop kind that has one, instead of the region's manifest's.
    pub impostor_distance: Option<f32>,
    pub effect_preview: Option<EffectPreview>,
    pub exposure: Option<f32>,
    pub bloom: Option<f32>,
    pub character_study: bool,
    pub no_held_item: bool,
    pub capsule_actors: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectPreview {
    Impact,
    Area,
    Outline,
    Crowd,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CaptureOptions {
    pub frames: u32,
    pub path: PathBuf,
    pub view: ViewMode,
    /// `false` with `--no-mipmaps`: the mipmaps debug toggle off.
    pub mipmaps: bool,
    /// `--walk-to <x>,<z>`: where the character walks from frame 0.
    pub walk_to: Option<Vec2>,
    /// `true` with `--lod-tint`: the terrain tinted by level of detail (milestone 8).
    pub lod_tint: bool,
    /// `false` with `--no-props`: the props left out (milestone 9), for the bare terrain.
    pub props: bool,
    /// `false` with `--no-shadows`: no shadows, and no shadow pass (milestone 12).
    pub shadows: bool,
    /// `true` with `--cascade-tint`: the receivers tinted by cascade (milestone 12, `K`).
    pub cascade_tint: bool,
    pub world: WorldOptions,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliError {
    UnknownOption(String),
    MissingValue(&'static str),
    BadFrameCount(String),
    /// `--walk-to` needs two finite numbers separated by a comma.
    BadWalkTo(String),
    BadEffectPreview(String),
    NotBmp(PathBuf),
    Repeated(&'static str),
    /// Two options that cannot go together.
    Conflicting(&'static str, &'static str),
    /// `--frames` and `--capture` only make sense together.
    Incomplete,
    /// `--stress` takes no option but `--commit`, which needs it.
    StressOptions,
    /// An option's value is not a number in its range: the option and the value given.
    OutOfRange(&'static str, String),
    /// `--connect` needs an address and a port.
    BadAddress(String),
    BadLanguage(String),
    LanguageNeedsWindow,
    /// `--connect` and `--name` go together, and only with the window.
    Online,
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownOption(option) => write!(f, "unknown option {option:?}"),
            Self::MissingValue(option) => write!(f, "{option} needs a value"),
            Self::BadFrameCount(value) => {
                write!(
                    f,
                    "--frames needs a whole number of at least 1, got {value:?}"
                )
            }
            Self::BadWalkTo(value) => write!(
                f,
                "--walk-to needs a point on the ground as <x>,<z> (two numbers in meters), \
                 got {value:?}"
            ),
            Self::BadEffectPreview(value) => write!(
                f,
                "--effect-preview needs impact, area, outline or crowd, got {value:?}"
            ),
            Self::NotBmp(path) => write!(f, "--capture writes a .bmp file, got {path:?}"),
            Self::Repeated(option) => write!(f, "{option} was given twice"),
            Self::Conflicting(first, second) => {
                write!(f, "{first} and {second} choose different views: give one")
            }
            Self::Incomplete => write!(
                f,
                "--character, --far, --overview, --walk-to, --no-mipmaps, --lod-tint, \
                 --no-props, --no-shadows and --cascade-tint need --frames and --capture, which \
                 go together"
            ),
            Self::OutOfRange(option, value) => write!(
                f,
                "{option} needs {}, got {value:?}",
                match *option {
                    "--sun-elevation" => "degrees above 0 and at most 90",
                    "--exposure" => "an exposure multiplier above 0 and at most 8",
                    "--bloom" => "a bloom strength from 0 to 2",
                    _ => "a positive number of meters",
                }
            ),
            Self::StressOptions => write!(
                f,
                "--stress takes no other option than --commit, which only goes with --stress"
            ),
            Self::BadAddress(value) => write!(
                f,
                "--connect needs the server's address and port, as 127.0.0.1:7777, got {value:?}"
            ),
            Self::BadLanguage(value) => write!(f, "--language needs en or pt-BR, got {value:?}"),
            Self::LanguageNeedsWindow => write!(f, "--language goes with the interactive window"),
            Self::Online => write!(
                f,
                "--connect and --name go together (each window needs a name of its own), and \
                 only with the window, not with --frames or --stress"
            ),
        }
    }
}

/// A point on the ground as `<x>,<z>`, both finite.
fn parse_point(text: &str) -> Option<Vec2> {
    let (x, z) = text.split_once(',')?;
    let point = Vec2::new(x.trim().parse().ok()?, z.trim().parse().ok()?);
    point.is_finite().then_some(point)
}

/// The value after `option`: a finite number in `range` (excluding its start), or an error
/// naming the option.
/// A number of milliseconds as a duration, to the microsecond.
fn milliseconds(ms: f32) -> std::time::Duration {
    std::time::Duration::from_micros((f64::from(ms) * 1000.0).round() as u64)
}

fn parse_number(
    option: &'static str,
    value: Option<OsString>,
    low: f32,
    high: f32,
) -> Result<f32, CliError> {
    let value = value.ok_or(CliError::MissingValue(option))?;
    value
        .to_str()
        .and_then(|text| text.trim().parse::<f32>().ok())
        .filter(|number| number.is_finite() && *number > low && *number <= high)
        .ok_or_else(|| CliError::OutOfRange(option, value.to_string_lossy().into_owned()))
}

/// Parses the arguments after the program name. They are `OsString`s, not
/// `String`s: a file name does not have to be valid UTF-8 (any bytes on Linux,
/// unpaired UTF-16 on Windows), and `std::env::args` would panic on one.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Mode, CliError> {
    let mut frames = None;
    let mut path = None;
    // the view options given, in order: (option, view)
    let mut views: Vec<(&'static str, ViewMode)> = Vec::new();
    let mut walk_to = None;
    let mut no_mipmaps = false;
    let mut lod_tint = false;
    let mut no_props = false;
    let mut no_shadows = false;
    let mut cascade_tint = false;
    let mut world = WorldOptions::default();
    let mut stress = None;
    let mut connect = None;
    let mut simulate: Option<SimulatedNetwork> = None;
    let mut name = None;
    let mut language = None;
    let mut commit = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.to_str().unwrap_or_default() {
            "--frames" => {
                let value = args.next().ok_or(CliError::MissingValue("--frames"))?;
                let count = value
                    .to_str()
                    .and_then(|text| text.parse::<u32>().ok())
                    .filter(|&count| count >= 1)
                    .ok_or_else(|| CliError::BadFrameCount(value.to_string_lossy().into_owned()))?;
                if frames.replace(count).is_some() {
                    return Err(CliError::Repeated("--frames"));
                }
            }
            "--capture" => {
                let value = PathBuf::from(args.next().ok_or(CliError::MissingValue("--capture"))?);
                let is_bmp = value
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("bmp"));
                if !is_bmp {
                    return Err(CliError::NotBmp(value));
                }
                if path.replace(value).is_some() {
                    return Err(CliError::Repeated("--capture"));
                }
            }
            option @ ("--character" | "--far" | "--overview") => {
                let (option, view) = match option {
                    "--character" => ("--character", ViewMode::Character),
                    "--far" => ("--far", ViewMode::Far),
                    _ => ("--overview", ViewMode::Overview),
                };
                if views.iter().any(|&(given, _)| given == option) {
                    return Err(CliError::Repeated(option));
                }
                views.push((option, view));
            }
            "--walk-to" => {
                let value = args.next().ok_or(CliError::MissingValue("--walk-to"))?;
                let point = value
                    .to_str()
                    .and_then(parse_point)
                    .ok_or_else(|| CliError::BadWalkTo(value.to_string_lossy().into_owned()))?;
                if walk_to.replace(point).is_some() {
                    return Err(CliError::Repeated("--walk-to"));
                }
            }
            "--no-mipmaps" => {
                if no_mipmaps {
                    return Err(CliError::Repeated("--no-mipmaps"));
                }
                no_mipmaps = true;
            }
            "--lod-tint" => {
                if lod_tint {
                    return Err(CliError::Repeated("--lod-tint"));
                }
                lod_tint = true;
            }
            "--no-props" => {
                if no_props {
                    return Err(CliError::Repeated("--no-props"));
                }
                no_props = true;
            }
            "--no-shadows" => {
                if no_shadows {
                    return Err(CliError::Repeated("--no-shadows"));
                }
                no_shadows = true;
            }
            "--cascade-tint" => {
                if cascade_tint {
                    return Err(CliError::Repeated("--cascade-tint"));
                }
                cascade_tint = true;
            }
            "--sun-elevation" => {
                let degrees = parse_number("--sun-elevation", args.next(), 0.0, 90.0)?;
                if world.sun_elevation.replace(degrees).is_some() {
                    return Err(CliError::Repeated("--sun-elevation"));
                }
            }
            "--shadow-reach" => {
                let meters = parse_number("--shadow-reach", args.next(), 0.0, f32::MAX)?;
                if world.shadow_reach.replace(meters).is_some() {
                    return Err(CliError::Repeated("--shadow-reach"));
                }
            }
            "--impostor-distance" => {
                let meters = parse_number("--impostor-distance", args.next(), 0.0, f32::MAX)?;
                if world.impostor_distance.replace(meters).is_some() {
                    return Err(CliError::Repeated("--impostor-distance"));
                }
            }
            "--effect-preview" => {
                let option = "--effect-preview";
                let value = args.next().ok_or(CliError::MissingValue(option))?;
                let preview = match value.to_str() {
                    Some("impact") => EffectPreview::Impact,
                    Some("area") => EffectPreview::Area,
                    Some("outline") => EffectPreview::Outline,
                    Some("crowd") => EffectPreview::Crowd,
                    _ => {
                        return Err(CliError::BadEffectPreview(
                            value.to_string_lossy().into_owned(),
                        ));
                    }
                };
                if world.effect_preview.replace(preview).is_some() {
                    return Err(CliError::Repeated(option));
                }
            }
            option @ ("--exposure" | "--bloom") => {
                let (name, value, max) = if option == "--bloom" {
                    ("--bloom", &mut world.bloom, 2.0)
                } else {
                    ("--exposure", &mut world.exposure, 8.0)
                };
                let value_given = if name == "--bloom" {
                    let raw = args.next().ok_or(CliError::MissingValue(name))?;
                    raw.to_str()
                        .and_then(|text| text.parse::<f32>().ok())
                        .filter(|strength| (0.0..=max).contains(strength))
                        .ok_or_else(|| {
                            CliError::OutOfRange(name, raw.to_string_lossy().into_owned())
                        })?
                } else {
                    parse_number(name, args.next(), 0.0, max)?
                };
                if value.replace(value_given).is_some() {
                    return Err(CliError::Repeated(name));
                }
            }
            "--character-study" => {
                if std::mem::replace(&mut world.character_study, true) {
                    return Err(CliError::Repeated("--character-study"));
                }
            }
            "--capsule-actors" => {
                if std::mem::replace(&mut world.capsule_actors, true) {
                    return Err(CliError::Repeated("--capsule-actors"));
                }
            }
            "--no-held-item" => {
                if std::mem::replace(&mut world.no_held_item, true) {
                    return Err(CliError::Repeated("--no-held-item"));
                }
            }
            "--connect" => {
                let value = args.next().ok_or(CliError::MissingValue("--connect"))?;
                let text = value.to_string_lossy().into_owned();
                let server = text
                    .trim()
                    .parse::<SocketAddr>()
                    .map_err(|_| CliError::BadAddress(text))?;
                if connect.replace(server).is_some() {
                    return Err(CliError::Repeated("--connect"));
                }
            }
            "--name" => {
                let value = args.next().ok_or(CliError::MissingValue("--name"))?;
                if name.replace(value.to_string_lossy().into_owned()).is_some() {
                    return Err(CliError::Repeated("--name"));
                }
            }
            "--language" => {
                let value = args.next().ok_or(CliError::MissingValue("--language"))?;
                let text = value.to_string_lossy();
                let choice = Language::from_code(&text)
                    .ok_or_else(|| CliError::BadLanguage(text.into_owned()))?;
                if language.replace(choice).is_some() {
                    return Err(CliError::Repeated("--language"));
                }
            }
            "--simulate-latency" => {
                let ms = parse_number("--simulate-latency", args.next(), 0.0, 10_000.0)?;
                simulate.get_or_insert_default().round_trip = milliseconds(ms);
            }
            "--simulate-jitter" => {
                let ms = parse_number("--simulate-jitter", args.next(), 0.0, 10_000.0)?;
                simulate.get_or_insert_default().jitter = milliseconds(ms);
            }
            "--simulate-loss" => {
                let percent = parse_number("--simulate-loss", args.next(), 0.0, 100.0)?;
                simulate.get_or_insert_default().loss = f64::from(percent) / 100.0;
            }
            "--stress" => {
                let value = PathBuf::from(args.next().ok_or(CliError::MissingValue("--stress"))?);
                if stress.replace(value).is_some() {
                    return Err(CliError::Repeated("--stress"));
                }
            }
            "--commit" => {
                let value = args.next().ok_or(CliError::MissingValue("--commit"))?;
                if commit
                    .replace(value.to_string_lossy().into_owned())
                    .is_some()
                {
                    return Err(CliError::Repeated("--commit"));
                }
            }
            _ => return Err(CliError::UnknownOption(arg.to_string_lossy().into_owned())),
        }
    }
    let capture_options = frames.is_some()
        || path.is_some()
        || !views.is_empty()
        || walk_to.is_some()
        || no_mipmaps
        || lod_tint
        || no_props
        || no_shadows
        || cascade_tint;
    if language.is_some() && (capture_options || stress.is_some()) {
        return Err(CliError::LanguageNeedsWindow);
    }
    let world_options = world != WorldOptions::default();
    if world.character_study && world.capsule_actors {
        return Err(CliError::Conflicting(
            "--character-study",
            "--capsule-actors",
        ));
    }
    if world.character_study && connect.is_some() {
        return Err(CliError::Conflicting("--character-study", "--connect"));
    }
    let online = match (connect, name) {
        (None, None) if simulate.is_none() => None,
        (Some(server), Some(name)) if stress.is_none() && !capture_options => Some(OnlineOptions {
            server,
            name,
            simulate,
        }),
        _ => return Err(CliError::Online),
    };
    match (stress, capture_options) {
        (Some(path), false) if !world_options => {
            return Ok(Mode::Stress(StressOptions {
                path,
                commit: commit.unwrap_or_else(|| "unknown".to_owned()),
            }));
        }
        (Some(_), _) => return Err(CliError::StressOptions),
        (None, _) if commit.is_some() => return Err(CliError::StressOptions),
        (None, _) => {}
    }
    if let [(first, _), (second, _), ..] = views[..] {
        return Err(CliError::Conflicting(first, second));
    }
    let view = views.first().map_or(ViewMode::Main, |&(_, view)| view);
    match (frames, path) {
        (None, None) if !capture_options => {
            Ok(Mode::Window(world, online, language.unwrap_or_default()))
        }
        (Some(frames), Some(path)) => Ok(Mode::Capture(CaptureOptions {
            frames,
            path,
            view,
            mipmaps: !no_mipmaps,
            walk_to,
            lod_tint,
            props: !no_props,
            shadows: !no_shadows,
            cascade_tint,
            world,
        })),
        _ => Err(CliError::Incomplete),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_str(args: &str) -> Result<Mode, CliError> {
        parse(args.split_whitespace().map(OsString::from))
    }

    /// A file name that is not valid UTF-8 is still a file name: it must not
    /// panic, and as a capture path it is accepted as is.
    #[cfg(unix)]
    #[test]
    fn non_utf8_arguments_do_not_panic() {
        use std::os::unix::ffi::OsStringExt;

        let name = OsString::from_vec(b"frame-\xFF.bmp".to_vec());
        let args = [
            OsString::from("--frames"),
            OsString::from("2"),
            OsString::from("--capture"),
            name.clone(),
        ];
        let Ok(Mode::Capture(options)) = parse(args) else {
            panic!("expected a capture");
        };
        assert_eq!(options.path, PathBuf::from(name));

        let bad_option = OsString::from_vec(b"--\xFF".to_vec());
        assert!(matches!(
            parse([bad_option]),
            Err(CliError::UnknownOption(_))
        ));
        let bad_count = OsString::from_vec(b"\xFF".to_vec());
        let args = [
            OsString::from("--frames"),
            bad_count,
            OsString::from("--capture"),
            OsString::from("a.bmp"),
        ];
        assert!(matches!(parse(args), Err(CliError::BadFrameCount(_))));
    }

    #[test]
    fn no_options_open_the_window() {
        assert_eq!(
            parse_str(""),
            Ok(Mode::Window(
                WorldOptions::default(),
                None,
                Language::English
            ))
        );
    }

    #[test]
    fn the_language_option_selects_the_windows_catalog() {
        assert!(matches!(
            parse_str("--language pt-BR"),
            Ok(Mode::Window(_, None, Language::BrazilianPortuguese))
        ));
        assert_eq!(
            parse_str("--language de"),
            Err(CliError::BadLanguage("de".into()))
        );
        assert_eq!(
            parse_str("--language en --language pt-BR"),
            Err(CliError::Repeated("--language"))
        );
    }

    /// Milestone 14 (D9 (α)): the simulated network's options go with `--connect`, each alone
    /// too; without it they are refused; their values are checked.
    #[test]
    fn the_simulated_network_options_condition_the_link() {
        let Ok(Mode::Window(_, Some(online), _)) = parse_str(
            "--connect 127.0.0.1:7777 --name Owner --simulate-latency 150 --simulate-jitter 20 \
             --simulate-loss 2",
        ) else {
            panic!("online");
        };
        assert_eq!(
            online.simulate,
            Some(SimulatedNetwork {
                round_trip: std::time::Duration::from_millis(150),
                jitter: std::time::Duration::from_millis(20),
                loss: 0.02,
            })
        );
        let Ok(Mode::Window(_, Some(online), _)) =
            parse_str("--connect 127.0.0.1:7777 --name Owner --simulate-loss 5")
        else {
            panic!("online");
        };
        assert_eq!(online.simulate.map(|network| network.loss), Some(0.05));
        assert_eq!(parse_str("--simulate-latency 150"), Err(CliError::Online));
        assert!(matches!(
            parse_str("--connect 127.0.0.1:7777 --name Owner --simulate-loss 120"),
            Err(CliError::OutOfRange("--simulate-loss", _))
        ));
    }

    /// Milestone 13: `--connect` and `--name` together open the window online; either alone,
    /// or with a capture or the stress scene, is refused; a bad address is named.
    #[test]
    fn connect_and_name_open_the_window_online() {
        assert_eq!(
            parse_str("--connect 127.0.0.1:7777 --name Owner --sun-elevation 35"),
            Ok(Mode::Window(
                WorldOptions {
                    sun_elevation: Some(35.0),
                    ..WorldOptions::default()
                },
                Some(OnlineOptions {
                    server: "127.0.0.1:7777".parse().expect("an address"),
                    name: "Owner".into(),
                    simulate: None,
                }),
                Language::English,
            ))
        );
        for refused in [
            "--connect 127.0.0.1:7777",
            "--name Owner",
            "--connect 127.0.0.1:7777 --name Owner --frames 1 --capture a.bmp",
            "--connect 127.0.0.1:7777 --name Owner --stress r.md",
        ] {
            assert_eq!(parse_str(refused), Err(CliError::Online), "{refused}");
        }
        assert_eq!(
            parse_str("--connect localhost --name Owner"),
            Err(CliError::BadAddress("localhost".into()))
        );
        assert_eq!(
            parse_str("--connect 127.0.0.1:1 --connect 127.0.0.1:2 --name a"),
            Err(CliError::Repeated("--connect"))
        );
    }

    /// `[check: command line tests]` (milestone 12): the world's options are taken in the window
    /// and in captures, each value checked, a bad or repeated one refused naming the option.
    #[test]
    fn world_options_work_in_the_window_and_in_captures() {
        let world = WorldOptions {
            sun_elevation: Some(35.0),
            shadow_reach: Some(150.0),
            impostor_distance: Some(170.0),
            ..WorldOptions::default()
        };
        assert_eq!(
            parse_str("--sun-elevation 35 --shadow-reach 150 --impostor-distance 170"),
            Ok(Mode::Window(world, None, Language::English))
        );
        let Ok(Mode::Capture(options)) = parse_str(
            "--frames 1 --capture a.bmp --impostor-distance 170 --shadow-reach 150 \
             --sun-elevation 35",
        ) else {
            panic!("expected a capture");
        };
        assert_eq!(options.world, world);
        assert!(options.shadows && !options.cascade_tint);
        for (args, option, value) in [
            ("--sun-elevation 0", "--sun-elevation", "0"),
            ("--sun-elevation 90.5", "--sun-elevation", "90.5"),
            ("--sun-elevation -10", "--sun-elevation", "-10"),
            ("--sun-elevation high", "--sun-elevation", "high"),
            ("--shadow-reach 0", "--shadow-reach", "0"),
            ("--shadow-reach -5", "--shadow-reach", "-5"),
            ("--shadow-reach inf", "--shadow-reach", "inf"),
            ("--shadow-reach NaN", "--shadow-reach", "NaN"),
            ("--impostor-distance 0", "--impostor-distance", "0"),
            ("--impostor-distance -1", "--impostor-distance", "-1"),
        ] {
            assert_eq!(
                parse_str(args),
                Err(CliError::OutOfRange(option, value.into())),
                "{args}"
            );
        }
        assert!(
            CliError::OutOfRange("--sun-elevation", "0".into())
                .to_string()
                .contains("at most 90")
        );
        assert_eq!(parse_str("--sun-elevation 90"), {
            Ok(Mode::Window(
                WorldOptions {
                    sun_elevation: Some(90.0),
                    ..WorldOptions::default()
                },
                None,
                Language::English,
            ))
        });
        for option in ["--sun-elevation", "--shadow-reach", "--impostor-distance"] {
            assert_eq!(
                parse_str(&format!("{option} 30 {option} 40")),
                Err(CliError::Repeated(option))
            );
            assert_eq!(parse_str(option), Err(CliError::MissingValue(option)));
        }
        assert_eq!(
            parse_str("--stress s.md --sun-elevation 30"),
            Err(CliError::StressOptions)
        );
    }

    /// Milestone 12: `--no-shadows` and `--cascade-tint` go with captures, as `K` in the window.
    #[test]
    fn shadow_options_go_with_captures() {
        let Ok(Mode::Capture(options)) =
            parse_str("--frames 1 --no-shadows --cascade-tint --capture a.bmp")
        else {
            panic!("expected a capture");
        };
        assert!(!options.shadows && options.cascade_tint);
        for option in ["--no-shadows", "--cascade-tint"] {
            assert_eq!(parse_str(option), Err(CliError::Incomplete));
            assert_eq!(
                parse_str(&format!("--frames 1 {option} {option} --capture a.bmp")),
                Err(CliError::Repeated(option))
            );
        }
    }

    #[test]
    fn capture_options_parse_in_any_order() {
        let expected = Mode::Capture(CaptureOptions {
            frames: 120,
            path: PathBuf::from("out.bmp"),
            view: ViewMode::Main,
            mipmaps: true,
            walk_to: None,
            lod_tint: false,
            props: true,
            shadows: true,
            cascade_tint: false,
            world: WorldOptions::default(),
        });
        assert_eq!(
            parse_str("--frames 120 --capture out.bmp"),
            Ok(expected.clone())
        );
        assert_eq!(parse_str("--capture out.bmp --frames 120"), Ok(expected));
    }

    #[test]
    fn far_selects_the_far_view() {
        let Ok(Mode::Capture(options)) = parse_str("--far --frames 1 --capture far.BMP") else {
            panic!("expected a capture");
        };
        assert_eq!(options.view, ViewMode::Far);
        assert_eq!(options.frames, 1);
        assert!(options.mipmaps);
    }

    #[test]
    fn overview_selects_the_overview() {
        let Ok(Mode::Capture(options)) = parse_str("--frames 1 --overview --capture o.bmp") else {
            panic!("expected a capture");
        };
        assert_eq!(options.view, ViewMode::Overview);
        assert_eq!(
            parse_str("--frames 1 --far --overview --capture o.bmp"),
            Err(CliError::Conflicting("--far", "--overview"))
        );
        assert_eq!(parse_str("--overview"), Err(CliError::Incomplete));
        assert_eq!(
            parse_str("--frames 1 --overview --overview --capture o.bmp"),
            Err(CliError::Repeated("--overview"))
        );
    }

    #[test]
    fn character_selects_the_chase_view() {
        let Ok(Mode::Capture(options)) = parse_str("--frames 3 --character --capture c.bmp") else {
            panic!("expected a capture");
        };
        assert_eq!(options.view, ViewMode::Character);
        assert_eq!(options.walk_to, None);
        for (args, first, second) in [
            ("--character --far", "--character", "--far"),
            ("--overview --character", "--overview", "--character"),
        ] {
            assert_eq!(
                parse_str(&format!("--frames 1 {args} --capture o.bmp")),
                Err(CliError::Conflicting(first, second)),
                "{args}"
            );
        }
        assert_eq!(parse_str("--character"), Err(CliError::Incomplete));
        assert_eq!(
            parse_str("--frames 1 --character --character --capture o.bmp"),
            Err(CliError::Repeated("--character"))
        );
    }

    #[test]
    fn walk_to_parses_a_point_on_the_ground() {
        let Ok(Mode::Capture(options)) =
            parse_str("--frames 90 --character --walk-to 10,-5 --capture w.bmp")
        else {
            panic!("expected a capture");
        };
        assert_eq!(options.walk_to, Some(Vec2::new(10.0, -5.0)));
        assert_eq!(options.view, ViewMode::Character);
        let Ok(Mode::Capture(options)) =
            parse_str("--walk-to -3.5,7.25 --frames 2 --capture w.bmp")
        else {
            panic!("expected a capture");
        };
        assert_eq!(options.walk_to, Some(Vec2::new(-3.5, 7.25)));
        assert_eq!(options.view, ViewMode::Main);
        for value in ["10", "a,b", "NaN,0", "1,inf", "1,2,3", ",4"] {
            assert_eq!(
                parse_str(&format!("--frames 1 --walk-to {value} --capture w.bmp")),
                Err(CliError::BadWalkTo(value.into())),
                "{value}"
            );
        }
        assert!(
            CliError::BadWalkTo("a,b".into())
                .to_string()
                .contains("<x>,<z>")
        );
        assert_eq!(parse_str("--walk-to 1,2"), Err(CliError::Incomplete));
        assert_eq!(
            parse_str("--frames 1 --walk-to"),
            Err(CliError::MissingValue("--walk-to"))
        );
        assert_eq!(
            parse_str("--frames 1 --walk-to 1,2 --walk-to 3,4 --capture w.bmp"),
            Err(CliError::Repeated("--walk-to"))
        );
    }

    #[test]
    fn no_mipmaps_turns_mipmaps_off() {
        let Ok(Mode::Capture(options)) = parse_str("--frames 1 --no-mipmaps --capture a.bmp")
        else {
            panic!("expected a capture");
        };
        assert!(!options.mipmaps);
        assert_eq!(options.view, ViewMode::Main);
    }

    /// Milestone 8: `--lod-tint` captures the terrain tinted by level of detail, as `L`
    /// shows it in the window.
    #[test]
    fn lod_tint_tints_the_capture() {
        let Ok(Mode::Capture(options)) = parse_str("--frames 1 --lod-tint --capture a.bmp") else {
            panic!("expected a capture");
        };
        assert!(options.lod_tint && options.mipmaps);
        assert_eq!(parse_str("--lod-tint"), Err(CliError::Incomplete));
        assert_eq!(
            parse_str("--frames 1 --lod-tint --lod-tint --capture a.bmp"),
            Err(CliError::Repeated("--lod-tint"))
        );
    }

    /// Milestone 9: `--no-props` captures the bare terrain.
    #[test]
    fn no_props_leaves_the_props_out() {
        let Ok(Mode::Capture(options)) = parse_str("--frames 1 --no-props --capture a.bmp") else {
            panic!("expected a capture");
        };
        assert!(!options.props);
        assert_eq!(parse_str("--no-props"), Err(CliError::Incomplete));
        assert_eq!(
            parse_str("--frames 1 --no-props --no-props --capture a.bmp"),
            Err(CliError::Repeated("--no-props"))
        );
    }

    /// Milestone 10: `--stress` runs the world stress scene, alone or with `--commit`.
    #[test]
    fn stress_runs_the_stress_scene() {
        assert_eq!(
            parse_str("--stress target/stress/a.md --commit abc1234"),
            Ok(Mode::Stress(StressOptions {
                path: PathBuf::from("target/stress/a.md"),
                commit: "abc1234".into()
            }))
        );
        let Ok(Mode::Stress(options)) = parse_str("--stress s.md") else {
            panic!("expected the stress scene");
        };
        assert_eq!(options.commit, "unknown");
        for args in [
            "--stress s.md --frames 1 --capture a.bmp",
            "--stress s.md --overview",
            "--commit abc",
        ] {
            assert_eq!(parse_str(args), Err(CliError::StressOptions), "{args}");
        }
        assert_eq!(
            parse_str("--stress a.md --stress b.md"),
            Err(CliError::Repeated("--stress"))
        );
        assert_eq!(
            parse_str("--stress"),
            Err(CliError::MissingValue("--stress"))
        );
    }

    #[test]
    fn bad_values_are_rejected() {
        let cases = [
            (
                "--frames 0 --capture a.bmp",
                CliError::BadFrameCount("0".into()),
            ),
            (
                "--frames -3 --capture a.bmp",
                CliError::BadFrameCount("-3".into()),
            ),
            (
                "--frames ten --capture a.bmp",
                CliError::BadFrameCount("ten".into()),
            ),
            ("--frames", CliError::MissingValue("--frames")),
            ("--frames 2 --capture", CliError::MissingValue("--capture")),
            (
                "--frames 2 --capture a.png",
                CliError::NotBmp("a.png".into()),
            ),
            ("--frames 2 --capture a", CliError::NotBmp("a".into())),
            (
                "--frames 2 --frames 3 --capture a.bmp",
                CliError::Repeated("--frames"),
            ),
            (
                "--frames 2 --far --far --capture a.bmp",
                CliError::Repeated("--far"),
            ),
            ("--frames 2", CliError::Incomplete),
            ("--capture a.bmp", CliError::Incomplete),
            ("--far", CliError::Incomplete),
            ("--no-mipmaps", CliError::Incomplete),
            (
                "--frames 2 --no-mipmaps --no-mipmaps --capture a.bmp",
                CliError::Repeated("--no-mipmaps"),
            ),
            ("--fast", CliError::UnknownOption("--fast".into())),
        ];
        for (args, expected) in cases {
            assert_eq!(parse_str(args), Err(expected), "{args}");
        }
    }
}
