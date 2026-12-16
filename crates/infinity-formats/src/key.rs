//! Infinity Engine KEY V1 directory and lossless resource-name editing.
//!
//! [Infinity Engine Structures Description Project](https://gibberlings3.github.io/iesdp/file_formats/ie_formats/key_v1.htm).

use std::{borrow::Cow, fmt, ops::Range};

const HEADER: usize = 24;
const ARCHIVE_WIDTH: usize = 12;
const RESOURCE_WIDTH: usize = 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Header,
    Directory,
    ArchiveName,
    MissingResource(usize),
    InvalidResRef,
    DuplicateResource,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Header => f.write_str("expected an Infinity Engine KEY V1 header"),
            Self::Directory => f.write_str("invalid Infinity Engine KEY directory"),
            Self::ArchiveName => f.write_str("invalid KEY archive name"),
            Self::MissingResource(index) => write!(f, "no KEY resource at index {index}"),
            Self::InvalidResRef => {
                f.write_str("expected a nonempty printable ASCII resref of at most eight bytes")
            }
            Self::DuplicateResource => {
                f.write_str("KEY already contains this resource name and type")
            }
        }
    }
}
impl std::error::Error for Error {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Archive<'a> {
    /// Stored path without its NUL terminator. Treat it as untrusted metadata.
    pub path: &'a [u8],
    pub length: u32,
    pub location_flags: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resource<'a> {
    /// The eight original bytes, including any NUL padding.
    pub resref: &'a [u8; 8],
    pub resource_type: u16,
    pub locator: u32,
}

impl Resource<'_> {
    pub fn name(&self) -> &[u8] {
        let end = self.resref.iter().position(|byte| *byte == 0).unwrap_or(8);
        &self.resref[..end]
    }

    pub fn archive_index(&self) -> usize {
        (self.locator >> 20) as usize
    }
}

#[derive(Clone, Debug)]
pub struct KeyFile<'a> {
    bytes: Cow<'a, [u8]>,
    archives: Range<usize>,
    resources: Range<usize>,
}

impl<'a> KeyFile<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        let header = bytes.get(..HEADER).ok_or(Error::Header)?;
        if !header.starts_with(b"KEY V1  ") {
            return Err(Error::Header);
        }
        let archives = table(
            dword(header, 16),
            dword(header, 8),
            ARCHIVE_WIDTH,
            bytes.len(),
        )?;
        let resources = table(
            dword(header, 20),
            dword(header, 12),
            RESOURCE_WIDTH,
            bytes.len(),
        )?;
        if overlaps(&archives, &resources) {
            return Err(Error::Directory);
        }
        let file = Self {
            bytes: Cow::Borrowed(bytes),
            archives,
            resources,
        };
        for index in 0..file.archive_count() {
            file.archive(index).ok_or(Error::Directory)??;
        }
        if file
            .resources()
            .any(|resource| resource.archive_index() >= file.archive_count())
        {
            return Err(Error::Directory);
        }
        Ok(file)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn archive_count(&self) -> usize {
        self.archives.len() / ARCHIVE_WIDTH
    }

    pub fn archives(&self) -> impl ExactSizeIterator<Item = Archive<'_>> + '_ {
        (0..self.archive_count()).map(|index| {
            self.archive(index)
                .expect("verified archive index")
                .expect("verified archive metadata")
        })
    }

    fn archive(&self, index: usize) -> Option<Result<Archive<'_>, Error>> {
        let entry = self.bytes[self.archives.clone()]
            .chunks_exact(ARCHIVE_WIDTH)
            .nth(index)?;
        let path_start = dword(entry, 4);
        let path_size = u32::from(word(entry, 8));
        let entry = Archive {
            path: &[],
            length: dword(entry, 0),
            location_flags: word(entry, 10),
        };
        let path = table(path_start, path_size, 1, self.bytes.len())
            .ok()
            .filter(|range| !overlaps(range, &self.archives) && !overlaps(range, &self.resources))
            .and_then(|range| self.bytes[range].strip_suffix(b"\0"))
            .filter(|path| !path.is_empty() && !path.contains(&0));
        Some(
            path.map(|path| Archive { path, ..entry })
                .ok_or(Error::ArchiveName),
        )
    }

    pub fn resources(&self) -> impl ExactSizeIterator<Item = Resource<'_>> + '_ {
        self.bytes[self.resources.clone()]
            .chunks_exact(RESOURCE_WIDTH)
            .map(|entry| Resource {
                resref: entry[..8].try_into().expect("complete resource record"),
                resource_type: word(entry, 8),
                locator: dword(entry, 10),
            })
    }

    /// Rename one record while retaining its archive ID, type, and other bytes.
    pub fn rename_resource(&mut self, index: usize, name: &[u8]) -> Result<(), Error> {
        if name.is_empty() || name.len() > 8 || !name.iter().all(u8::is_ascii_graphic) {
            return Err(Error::InvalidResRef);
        }
        let resource_type = self
            .resources()
            .nth(index)
            .ok_or(Error::MissingResource(index))?
            .resource_type;
        if self.resources().enumerate().any(|(position, resource)| {
            position != index
                && resource.resource_type == resource_type
                && name.eq_ignore_ascii_case(resource.name())
        }) {
            return Err(Error::DuplicateResource);
        }
        let start = self.resources.start + index * RESOURCE_WIDTH;
        let mut encoded = [0; 8];
        encoded[..name.len()].copy_from_slice(name);
        self.bytes.to_mut()[start..start + 8].copy_from_slice(&encoded);
        Ok(())
    }
}

fn overlaps(first: &Range<usize>, second: &Range<usize>) -> bool {
    !first.is_empty() && !second.is_empty() && first.start < second.end && second.start < first.end
}

fn table(offset: u32, count: u32, width: usize, size: usize) -> Result<Range<usize>, Error> {
    let start = offset as usize;
    if count == 0 {
        return Ok(0..0);
    }
    let end = (count as usize)
        .checked_mul(width)
        .and_then(|bytes| start.checked_add(bytes))
        .filter(|end| start >= HEADER && *end <= size)
        .ok_or(Error::Directory)?;
    Ok(start..end)
}

fn word(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(
        bytes[offset..offset + 2]
            .try_into()
            .expect("fixed record field"),
    )
}

fn dword(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(
        bytes[offset..offset + 4]
            .try_into()
            .expect("fixed record field"),
    )
}
