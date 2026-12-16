//! Infinity Engine talk tables with the `TLK V1  ` signature.
//!
//! [Wire layout](https://gibberlings3.github.io/iesdp/file_formats/ie_formats/tlk_v1.htm)
//! used by Baldur's Gate and Icewind Dale. Text stays in its original encoding.

use std::borrow::Cow;
use std::fmt;

const SIGNATURE: &[u8; 8] = b"TLK V1  ";
const HEADER_SIZE: usize = 18;
const ENTRY_SIZE: usize = 26;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlkError {
    InvalidSignature,
    InvalidEntryTable,
    InvalidTextRange { strref: usize },
    FileTooLarge,
}

impl fmt::Display for TlkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSignature => f.write_str("expected Infinity Engine TLK V1"),
            Self::InvalidEntryTable => f.write_str("invalid TLK V1 entry table"),
            Self::InvalidTextRange { strref } => {
                write!(f, "invalid text range for strref {strref}")
            }
            Self::FileTooLarge => f.write_str("TLK V1 exceeds the 32-bit wire layout"),
        }
    }
}

impl std::error::Error for TlkError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlkEntry<'a> {
    /// Raw flags, including bits unknown to this codec.
    pub flags: u16,
    pub sound_resref: [u8; 8],
    pub volume_variance: u32,
    pub pitch_variance: u32,
    /// Raw bytes, including any stored terminators.
    pub text: Cow<'a, [u8]>,
}

impl TlkEntry<'_> {
    /// Replace text and mark it present. The caller chooses the game encoding.
    pub fn replace_text(&mut self, text: impl Into<Vec<u8>>) {
        self.text = Cow::Owned(text.into());
        self.flags |= 1;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlkFile<'a> {
    pub language: u16,
    /// Entry position is the string reference.
    pub entries: Vec<TlkEntry<'a>>,
}

impl<'a> TlkFile<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, TlkError> {
        if !bytes.starts_with(SIGNATURE) {
            return Err(TlkError::InvalidSignature);
        }
        let header = bytes
            .get(..HEADER_SIZE)
            .ok_or(TlkError::InvalidEntryTable)?;
        let count = read_u32(header, 10) as usize;
        let text_start = read_u32(header, 14) as usize;
        let table_end = count
            .checked_mul(ENTRY_SIZE)
            .and_then(|size| HEADER_SIZE.checked_add(size))
            .filter(|end| *end <= text_start && text_start <= bytes.len())
            .ok_or(TlkError::InvalidEntryTable)?;
        let text = &bytes[text_start..];
        let entries = bytes[HEADER_SIZE..table_end]
            .chunks_exact(ENTRY_SIZE)
            .enumerate()
            .map(|(strref, entry)| {
                let start = read_u32(entry, 18) as usize;
                let len = read_u32(entry, 22) as usize;
                // A zero-length entry can contain an unused offset.
                let text = if len == 0 {
                    &[][..]
                } else {
                    start
                        .checked_add(len)
                        .and_then(|end| text.get(start..end))
                        .ok_or(TlkError::InvalidTextRange { strref })?
                };
                Ok(TlkEntry {
                    flags: u16::from_le_bytes(entry[..2].try_into().unwrap()),
                    sound_resref: entry[2..10].try_into().unwrap(),
                    volume_variance: read_u32(entry, 10),
                    pitch_variance: read_u32(entry, 14),
                    text: Cow::Borrowed(text),
                })
            })
            .collect::<Result<_, TlkError>>()?;

        Ok(Self {
            language: u16::from_le_bytes(header[8..10].try_into().unwrap()),
            entries,
        })
    }

    /// Serialize with a packed entry table and a contiguous string section.
    pub fn to_bytes(&self) -> Result<Vec<u8>, TlkError> {
        let table_end = self.entries.len() as u64 * ENTRY_SIZE as u64 + HEADER_SIZE as u64;
        let table_end = u32::try_from(table_end).map_err(|_| TlkError::FileTooLarge)?;
        let file_size = self.entries.iter().try_fold(table_end, |size, entry| {
            u32::try_from(entry.text.len())
                .ok()
                .and_then(|len| size.checked_add(len))
                .ok_or(TlkError::FileTooLarge)
        })?;

        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(file_size as usize)
            .map_err(|_| TlkError::FileTooLarge)?;
        bytes.extend_from_slice(SIGNATURE);
        bytes.extend_from_slice(&self.language.to_le_bytes());
        bytes.extend_from_slice(&(self.entries.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&table_end.to_le_bytes());

        let mut offset = 0u32;
        for entry in &self.entries {
            let length = entry.text.len() as u32;
            bytes.extend_from_slice(&entry.flags.to_le_bytes());
            bytes.extend_from_slice(&entry.sound_resref);
            bytes.extend_from_slice(&entry.volume_variance.to_le_bytes());
            bytes.extend_from_slice(&entry.pitch_variance.to_le_bytes());
            bytes.extend_from_slice(&offset.to_le_bytes());
            bytes.extend_from_slice(&length.to_le_bytes());
            offset += length;
        }
        for entry in &self.entries {
            bytes.extend_from_slice(&entry.text);
        }
        Ok(bytes)
    }
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}
