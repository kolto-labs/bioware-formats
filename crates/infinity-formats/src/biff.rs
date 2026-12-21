//! Uncompressed Infinity Engine BIFF V1 archives and same-size payload edits.
//!
//! [Infinity Engine Structures Description Project](https://gibberlings3.github.io/iesdp/file_formats/ie_formats/bif_v1.htm).

use std::{borrow::Cow, fmt, ops::Range};

use crate::wire::{dword, overlaps, word};

const HEADER: usize = 20;
const FILE_WIDTH: usize = 16;
const TILESET_WIDTH: usize = 20;
const FILE_MASK: u32 = 0x3fff;
const TILESET_MASK: u32 = 0xfc000;
const TIS_TYPE: u16 = 0x03eb;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    Header,
    Directory,
    PayloadRange { locator: u32 },
    MissingResource { locator: u32, resource_type: u16 },
    AmbiguousResource { locator: u32, resource_type: u16 },
    PayloadSize { expected: usize, actual: usize },
    SharedPayload,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Header => f.write_str("expected an uncompressed Infinity Engine BIFF V1 header"),
            Self::Directory => f.write_str("invalid Infinity Engine BIFF directory"),
            Self::PayloadRange { locator } => {
                write!(f, "invalid BIFF payload range for locator {locator:#010x}")
            }
            Self::MissingResource {
                locator,
                resource_type,
            } => {
                write!(
                    f,
                    "no BIFF resource matches locator {locator:#010x} and type {resource_type}"
                )
            }
            Self::AmbiguousResource {
                locator,
                resource_type,
            } => {
                write!(f, "multiple BIFF resources match locator {locator:#010x} and type {resource_type}")
            }
            Self::PayloadSize { expected, actual } => {
                write!(f, "BIFF replacement must be {expected} bytes, got {actual}")
            }
            Self::SharedPayload => {
                f.write_str("BIFF replacement overlaps another resource payload")
            }
        }
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tileset {
    pub tile_count: u32,
    pub tile_size: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resource<'a> {
    /// Original locator word, including any bits outside the entry's index.
    pub locator: u32,
    pub resource_type: u16,
    pub reserved: u16,
    /// Fixed tileset records store their tile count and stride out of band.
    pub tileset: Option<Tileset>,
    /// A tileset payload contains the tiles, without a standalone TIS header.
    pub payload: &'a [u8],
}

#[derive(Clone, Debug)]
pub struct BiffFile<'a> {
    bytes: Cow<'a, [u8]>,
    files: Vec<Entry>,
    tilesets: Vec<Entry>,
}

#[derive(Clone, Debug)]
struct Entry {
    locator: u32,
    resource_type: u16,
    reserved: u16,
    tileset: Option<Tileset>,
    payload: Range<usize>,
}

impl<'a> BiffFile<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        let header = bytes.get(..HEADER).ok_or(Error::Header)?;
        if !header.starts_with(b"BIFFV1  ") {
            return Err(Error::Header);
        }
        let file_count = dword(header, 8) as usize;
        let tileset_count = dword(header, 12) as usize;
        let directory_start = dword(header, 16) as usize;
        let tileset_start = table_end(directory_start, file_count, FILE_WIDTH)?;
        let directory_end = table_end(tileset_start, tileset_count, TILESET_WIDTH)?;
        let directory = bytes
            .get(directory_start..directory_end)
            .filter(|_| directory_start >= HEADER)
            .ok_or(Error::Directory)?;
        let (files, tilesets) = directory.split_at(tileset_start - directory_start);
        Ok(Self {
            bytes: Cow::Borrowed(bytes),
            files: parse_table(files, FILE_WIDTH, directory_end, bytes.len())?,
            tilesets: parse_table(tilesets, TILESET_WIDTH, directory_end, bytes.len())?,
        })
    }

    /// Return the source bytes, including any same-size payload changes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Enumerate ordinary files in directory order.
    pub fn files(&self) -> impl ExactSizeIterator<Item = Resource<'_>> + '_ {
        self.files.iter().map(|entry| self.payload(entry))
    }

    /// Enumerate fixed tilesets in directory order.
    pub fn tilesets(&self) -> impl ExactSizeIterator<Item = Resource<'_>> + '_ {
        self.tilesets.iter().map(|entry| self.payload(entry))
    }

    /// Match a KEY locator and wire type in the archive selected by that KEY.
    /// The archive-number bits are ignored here.
    pub fn resource(&self, locator: u32, resource_type: u16) -> Result<Resource<'_>, Error> {
        self.entry(locator, resource_type)
            .map(|entry| self.payload(entry))
    }

    /// Replace one payload without moving records or modifying the directory.
    /// The replacement must fit the original range and must not affect another entry.
    pub fn replace_resource(
        &mut self,
        locator: u32,
        resource_type: u16,
        data: &[u8],
    ) -> Result<(), Error> {
        let entry = self.entry(locator, resource_type)?;
        let range = entry.payload.clone();
        if data.len() != range.len() {
            return Err(Error::PayloadSize {
                expected: range.len(),
                actual: data.len(),
            });
        }
        if data == &self.bytes[range.clone()] {
            return Ok(());
        }
        if self
            .files
            .iter()
            .chain(&self.tilesets)
            .any(|other| !std::ptr::eq(entry, other) && overlaps(&range, &other.payload))
        {
            return Err(Error::SharedPayload);
        }
        self.bytes.to_mut()[range].copy_from_slice(data);
        Ok(())
    }

    fn entry(&self, locator: u32, resource_type: u16) -> Result<&Entry, Error> {
        let (entries, mask) = if resource_type == TIS_TYPE {
            (&self.tilesets, TILESET_MASK)
        } else {
            (&self.files, FILE_MASK)
        };
        let mut matches = entries.iter().filter(|entry| {
            entry.resource_type == resource_type && entry.locator & mask == locator & mask
        });
        let entry = matches.next().ok_or(Error::MissingResource {
            locator,
            resource_type,
        })?;
        if matches.next().is_some() {
            return Err(Error::AmbiguousResource {
                locator,
                resource_type,
            });
        }
        Ok(entry)
    }

    fn payload(&self, entry: &Entry) -> Resource<'_> {
        Resource {
            locator: entry.locator,
            resource_type: entry.resource_type,
            reserved: entry.reserved,
            tileset: entry.tileset,
            payload: &self.bytes[entry.payload.clone()],
        }
    }
}

fn table_end(start: usize, count: usize, width: usize) -> Result<usize, Error> {
    count
        .checked_mul(width)
        .and_then(|size| start.checked_add(size))
        .ok_or(Error::Directory)
}

fn parse_table(
    bytes: &[u8],
    width: usize,
    data_start: usize,
    data_end: usize,
) -> Result<Vec<Entry>, Error> {
    bytes
        .chunks_exact(width)
        .map(|row| {
            let locator = dword(row, 0);
            let size = dword(row, 8) as usize;
            let tileset = (width == TILESET_WIDTH).then(|| Tileset {
                tile_count: dword(row, 8),
                tile_size: dword(row, 12),
            });
            let invalid = Error::PayloadRange { locator };
            let length = if let Some(tileset) = tileset {
                size.checked_mul(tileset.tile_size as usize)
                    .ok_or(invalid)?
            } else {
                size
            };
            let payload = if length == 0 {
                0..0
            } else {
                let start = dword(row, 4) as usize;
                let end = start
                    .checked_add(length)
                    .filter(|end| start >= data_start && *end <= data_end)
                    .ok_or(invalid)?;
                start..end
            };
            Ok(Entry {
                locator,
                resource_type: word(row, width - 4),
                reserved: word(row, width - 2),
                tileset,
                payload,
            })
        })
        .collect()
}
