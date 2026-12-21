//! Command-line options.
//!
//! Without options the client opens its window. The verification mode renders a
//! fixed number of frames without a window, writes the last one to a BMP file and
//! exits: how an agent (or a test) sees a frame without a screen or a mouse.

use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

use crate::scene::ViewMode;

pub const USAGE: &str = "\
usage: rol-client                                  open the window
       rol-client --frames <N> --capture <file.bmp> [--far | --overview] [--no-mipmaps]
                                                   render N frames offscreen (1/60 s each),
                                                   write the last one as BMP and exit;
                                                   --far looks at the cube 8 km away,
                                                   --overview at the whole cell of terrain,
                                                   --no-mipmaps turns mipmaps off";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Window,
    Capture(CaptureOptions),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureOptions {
    pub frames: u32,
    pub path: PathBuf,
    pub view: ViewMode,
    /// `false` with `--no-mipmaps`: the mipmaps debug toggle off.
    pub mipmaps: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliError {
    UnknownOption(String),
    MissingValue(&'static str),
    BadFrameCount(String),
    NotBmp(PathBuf),
    Repeated(&'static str),
    /// Two options that cannot go together.
    Conflicting(&'static str, &'static str),
    /// `--frames` and `--capture` only make sense together.
    Incomplete,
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
            Self::NotBmp(path) => write!(f, "--capture writes a .bmp file, got {path:?}"),
            Self::Repeated(option) => write!(f, "{option} was given twice"),
            Self::Conflicting(first, second) => {
                write!(f, "{first} and {second} choose different views: give one")
            }
            Self::Incomplete => write!(
                f,
                "--far, --overview and --no-mipmaps need --frames and --capture, which go \
                 together"
            ),
        }
    }
}

/// Parses the arguments after the program name. They are `OsString`s, not
/// `String`s: a file name does not have to be valid UTF-8 (any bytes on Linux,
/// unpaired UTF-16 on Windows), and `std::env::args` would panic on one.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Mode, CliError> {
    let mut frames = None;
    let mut path = None;
    let mut far = false;
    let mut overview = false;
    let mut no_mipmaps = false;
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
            "--far" => {
                if far {
                    return Err(CliError::Repeated("--far"));
                }
                far = true;
            }
            "--overview" => {
                if overview {
                    return Err(CliError::Repeated("--overview"));
                }
                overview = true;
            }
            "--no-mipmaps" => {
                if no_mipmaps {
                    return Err(CliError::Repeated("--no-mipmaps"));
                }
                no_mipmaps = true;
            }
            _ => return Err(CliError::UnknownOption(arg.to_string_lossy().into_owned())),
        }
    }
    if far && overview {
        return Err(CliError::Conflicting("--far", "--overview"));
    }
    let view = match (far, overview) {
        (true, _) => ViewMode::Far,
        (_, true) => ViewMode::Overview,
        _ => ViewMode::Main,
    };
    match (frames, path) {
        (None, None) if view == ViewMode::Main && !no_mipmaps => Ok(Mode::Window),
        (Some(frames), Some(path)) => Ok(Mode::Capture(CaptureOptions {
            frames,
            path,
            view,
            mipmaps: !no_mipmaps,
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
        assert_eq!(parse_str(""), Ok(Mode::Window));
    }

    #[test]
    fn capture_options_parse_in_any_order() {
        let expected = Mode::Capture(CaptureOptions {
            frames: 120,
            path: PathBuf::from("out.bmp"),
            view: ViewMode::Main,
            mipmaps: true,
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
    fn no_mipmaps_turns_mipmaps_off() {
        let Ok(Mode::Capture(options)) = parse_str("--frames 1 --no-mipmaps --capture a.bmp")
        else {
            panic!("expected a capture");
        };
        assert!(!options.mipmaps);
        assert_eq!(options.view, ViewMode::Main);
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
