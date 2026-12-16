//! Uncompressed PC ERF V2.0 archives for Dragon Age: Origins.
//!
//! [Wire layout](https://www.datoolset.net/wiki/ERF#Version_2.0).
//! Resource names are archive metadata. Treat them as untrusted when extracting files.

use std::borrow::Cow;
use std::fmt;

const SIGNATURE: &[u8; 16] = b"E\0R\0F\0 \0V\x002\0.\x000\0";
const HEADER_SIZE: usize = 32;
const ENTRY_SIZE: usize = 72;
const NAME_UNITS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErfError {
    InvalidSignature,
    InvalidDirectory,
    InvalidResourceRange { index: usize },
    InvalidName,
    FileTooLarge,
}

impl fmt::Display for ErfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSignature => f.write_str("expected Dragon Age ERF V2.0"),
            Self::InvalidDirectory => f.write_str("invalid ERF V2.0 directory"),
            Self::InvalidResourceRange { index } => write!(f, "invalid range for resource {index}"),
            Self::InvalidName => {
                f.write_str("expected a name of 1 to 32 UTF-16 units without NULs")
            }
            Self::FileTooLarge => f.write_str("ERF V2.0 exceeds the 32-bit wire layout"),
        }
    }
}

impl std::error::Error for ErfError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource<'a> {
    name: [u16; NAME_UNITS],
    pub data: Cow<'a, [u8]>,
}

impl<'a> Resource<'a> {
    pub fn new(name: &str, data: impl Into<Cow<'a, [u8]>>) -> Result<Self, ErfError> {
        let mut resource = Self {
            name: [0; NAME_UNITS],
            data: data.into(),
        };
        resource.rename(name)?;
        Ok(resource)
    }

    pub fn rename(&mut self, name: &str) -> Result<(), ErfError> {
        let mut encoded = [0; NAME_UNITS];
        if name.is_empty() || name.contains('\0') {
            return Err(ErfError::InvalidName);
        }
        for (index, unit) in name.encode_utf16().enumerate() {
            *encoded.get_mut(index).ok_or(ErfError::InvalidName)? = unit;
        }
        self.name = encoded;
        Ok(())
    }

    pub fn name(&self) -> Result<String, std::string::FromUtf16Error> {
        let len = self
            .name
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(NAME_UNITS);
        String::from_utf16(&self.name[..len])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErfFile<'a> {
    pub year_since_1900: u32,
    pub day_of_year: u32,
    pub reserved: u32,
    pub resources: Vec<Resource<'a>>,
}

impl<'a> ErfFile<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, ErfError> {
        if !bytes.starts_with(SIGNATURE) {
            return Err(ErfError::InvalidSignature);
        }
        let header = bytes.get(..HEADER_SIZE).ok_or(ErfError::InvalidDirectory)?;
        let count = read_u32(header, 16) as usize;
        let directory_end = count
            .checked_mul(ENTRY_SIZE)
            .and_then(|size| HEADER_SIZE.checked_add(size))
            .filter(|end| *end <= bytes.len())
            .ok_or(ErfError::InvalidDirectory)?;
        let resources = bytes[HEADER_SIZE..directory_end]
            .chunks_exact(ENTRY_SIZE)
            .enumerate()
            .map(|(index, row)| {
                let offset = read_u32(row, 64) as usize;
                let length = read_u32(row, 68) as usize;
                let data = if length == 0 && offset == 0 {
                    &[][..]
                } else {
                    offset
                        .checked_add(length)
                        .filter(|_| offset >= directory_end)
                        .and_then(|end| bytes.get(offset..end))
                        .ok_or(ErfError::InvalidResourceRange { index })?
                };
                let name = std::array::from_fn(|unit| {
                    let start = 2 * unit;
                    u16::from_le_bytes([row[start], row[start + 1]])
                });
                Ok(Resource {
                    name,
                    data: Cow::Borrowed(data),
                })
            })
            .collect::<Result<_, ErfError>>()?;

        Ok(Self {
            year_since_1900: read_u32(header, 20),
            day_of_year: read_u32(header, 24),
            reserved: read_u32(header, 28),
            resources,
        })
    }

    /// Serialize with contiguous resource data in original directory order.
    pub fn to_bytes(&self) -> Result<Vec<u8>, ErfError> {
        let directory_end = self.resources.len() as u64 * ENTRY_SIZE as u64 + HEADER_SIZE as u64;
        let mut offset = u32::try_from(directory_end).map_err(|_| ErfError::FileTooLarge)?;
        let file_size = self.resources.iter().try_fold(offset, |size, resource| {
            u32::try_from(resource.data.len())
                .ok()
                .and_then(|length| size.checked_add(length))
                .ok_or(ErfError::FileTooLarge)
        })?;

        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(file_size as usize)
            .map_err(|_| ErfError::FileTooLarge)?;
        bytes.extend_from_slice(SIGNATURE);
        bytes.extend_from_slice(&(self.resources.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&self.year_since_1900.to_le_bytes());
        bytes.extend_from_slice(&self.day_of_year.to_le_bytes());
        bytes.extend_from_slice(&self.reserved.to_le_bytes());
        for resource in &self.resources {
            let length = resource.data.len() as u32;
            for unit in resource.name {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
            bytes.extend_from_slice(&offset.to_le_bytes());
            bytes.extend_from_slice(&length.to_le_bytes());
            offset += length;
        }
        for resource in &self.resources {
            bytes.extend_from_slice(&resource.data);
        }
        Ok(bytes)
    }
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}
