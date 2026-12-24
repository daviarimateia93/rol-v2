//! Reading and writing the cooked files' bytes: little-endian numbers, the magic tag and
//! version that start every file, tagged sections (milestone 7's style: a 4-byte tag, a
//! length `u32` and the payload; a reader skips a tag it does not know), and the errors of
//! bad bytes, each naming what is wrong.

use std::fmt;

/// Why bytes are not a valid cooked file.
#[derive(Debug, Clone, PartialEq)]
pub enum CookedError {
    BadMagic {
        expected: &'static str,
        found: Vec<u8>,
    },
    UnsupportedVersion {
        what: &'static str,
        found: u32,
        supported: u32,
    },
    /// The bytes end before `what` does.
    Truncated {
        what: &'static str,
        needed: usize,
        available: usize,
    },
    /// A section says it is longer than what is left of the file.
    SectionPastEnd {
        tag: [u8; 4],
        length: usize,
        available: usize,
    },
    /// A section's length does not match its contents.
    SectionSize {
        section: &'static str,
        expected: usize,
        found: usize,
    },
    MissingSection(&'static str),
    /// A value that cannot be what it says.
    Invalid {
        what: &'static str,
        reason: String,
    },
}

impl fmt::Display for CookedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadMagic { expected, found } => write!(
                f,
                "not a {expected} file: it starts with {:?}",
                String::from_utf8_lossy(found)
            ),
            Self::UnsupportedVersion {
                what,
                found,
                supported,
            } => write!(
                f,
                "{what} format version {found} is not supported (this reader knows version \
                 {supported})"
            ),
            Self::Truncated {
                what,
                needed,
                available,
            } => write!(
                f,
                "the file is truncated: {what} needs {needed} bytes, only {available} are left"
            ),
            Self::SectionPastEnd {
                tag,
                length,
                available,
            } => write!(
                f,
                "section {} says it has {length} bytes, only {available} are left in the file",
                String::from_utf8_lossy(tag)
            ),
            Self::SectionSize {
                section,
                expected,
                found,
            } => write!(
                f,
                "the {section} section has {found} bytes, its contents need {expected}"
            ),
            Self::MissingSection(section) => write!(f, "the file has no {section} section"),
            Self::Invalid { what, reason } => write!(f, "{what}: {reason}"),
        }
    }
}

impl std::error::Error for CookedError {}

/// An invalid value, as an error.
pub(crate) fn invalid(what: &'static str, reason: impl ToString) -> CookedError {
    CookedError::Invalid {
        what,
        reason: reason.to_string(),
    }
}

/// Reads little-endian numbers from bytes, naming what is missing when they end.
pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    pub(crate) fn left(&self) -> usize {
        self.bytes.len() - self.at
    }

    pub(crate) fn take(
        &mut self,
        count: usize,
        what: &'static str,
    ) -> Result<&'a [u8], CookedError> {
        if self.left() < count {
            return Err(CookedError::Truncated {
                what,
                needed: count,
                available: self.left(),
            });
        }
        let taken = &self.bytes[self.at..self.at + count];
        self.at += count;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self, what: &'static str) -> Result<[u8; N], CookedError> {
        let mut array = [0; N];
        array.copy_from_slice(self.take(N, what)?);
        Ok(array)
    }

    pub(crate) fn u16(&mut self, what: &'static str) -> Result<u16, CookedError> {
        Ok(u16::from_le_bytes(self.array(what)?))
    }

    pub(crate) fn u32(&mut self, what: &'static str) -> Result<u32, CookedError> {
        Ok(u32::from_le_bytes(self.array(what)?))
    }

    pub(crate) fn u64(&mut self, what: &'static str) -> Result<u64, CookedError> {
        Ok(u64::from_le_bytes(self.array(what)?))
    }

    pub(crate) fn f32(&mut self, what: &'static str) -> Result<f32, CookedError> {
        Ok(f32::from_le_bytes(self.array(what)?))
    }

    /// A text: its length (`u16`) and its UTF-8 bytes.
    pub(crate) fn text(&mut self, what: &'static str) -> Result<String, CookedError> {
        let length = usize::from(self.u16(what)?);
        let bytes = self.take(length, what)?;
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| invalid(what, "not valid UTF-8"))
    }

    /// The magic tag and the version, checked.
    pub(crate) fn preamble(
        &mut self,
        magic: &'static [u8; 8],
        what: &'static str,
        supported: u32,
    ) -> Result<(), CookedError> {
        let found = self.take(magic.len().min(self.left()), "the magic tag")?;
        if found != magic {
            return Err(CookedError::BadMagic {
                expected: what,
                found: found.to_vec(),
            });
        }
        let version = self.u32("the format version")?;
        if version != supported {
            return Err(CookedError::UnsupportedVersion {
                what,
                found: version,
                supported,
            });
        }
        Ok(())
    }

    /// The next tagged section: its tag and its payload.
    pub(crate) fn section(&mut self) -> Result<([u8; 4], &'a [u8]), CookedError> {
        let tag = self.array::<4>("a section's tag")?;
        let length = self.u32("a section's length")? as usize;
        if length > self.left() {
            return Err(CookedError::SectionPastEnd {
                tag,
                length,
                available: self.left(),
            });
        }
        Ok((tag, self.take(length, "a section")?))
    }

    /// Refuses bytes left over after a section's contents.
    pub(crate) fn end(&self, section: &'static str) -> Result<(), CookedError> {
        if self.left() == 0 {
            Ok(())
        } else {
            Err(CookedError::SectionSize {
                section,
                expected: self.at,
                found: self.bytes.len(),
            })
        }
    }
}

/// Appends a tagged section.
pub(crate) fn write_section(out: &mut Vec<u8>, tag: [u8; 4], payload: &[u8]) {
    out.extend_from_slice(&tag);
    let length = u32::try_from(payload.len()).expect("a section is smaller than 4 GiB");
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(payload);
}

/// Appends a text: its length (`u16`) and its UTF-8 bytes.
pub(crate) fn write_text(out: &mut Vec<u8>, text: &str) {
    let length = u16::try_from(text.len()).expect("a key is shorter than 64 KiB");
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(text.as_bytes());
}
