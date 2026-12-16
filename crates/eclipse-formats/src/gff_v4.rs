//! GFF V4.0 template inspection and lossless edits to inline root scalars.
//!
//! [Dragon Age Toolset wire layout](https://www.datoolset.net/wiki/GFF).
//! Unknown field types, references, and unedited data are retained as bytes.

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;

const HEADER_SIZE: usize = 28;
const STRUCT_SIZE: usize = 16;
const FIELD_SIZE: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidHeader,
    UnsupportedPlatform([u8; 4]),
    InvalidDirectory,
    InvalidRoot,
    MissingField(u32),
    UnsupportedField(u32),
    InvalidFieldRange(u32),
    WrongScalarType(u32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidHeader => f.write_str("expected a GFF V4.0 header"),
            Self::UnsupportedPlatform(tag) => write!(f, "unsupported GFF V4.0 platform {tag:?}"),
            Self::InvalidDirectory => f.write_str("invalid GFF V4.0 template directory"),
            Self::InvalidRoot => f.write_str("invalid GFF V4.0 root data range"),
            Self::MissingField(label) => write!(f, "missing root field {label}"),
            Self::UnsupportedField(label) => {
                write!(f, "root field {label} is not an inline scalar")
            }
            Self::InvalidFieldRange(label) => {
                write!(f, "invalid data range for root field {label}")
            }
            Self::WrongScalarType(label) => {
                write!(f, "scalar type does not match root field {label}")
            }
        }
    }
}

impl std::error::Error for Error {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Field {
    pub label: u32,
    pub type_id: u16,
    pub flags: u16,
    pub offset: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructTemplate {
    pub tag: [u8; 4],
    pub size: usize,
    pub fields: Vec<Field>,
}

/// Inline integer and floating-point values. Floating-point bit patterns are
/// kept as integers so edits can preserve all IEEE representations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scalar {
    U8(u8),
    I8(i8),
    U16(u16),
    I16(i16),
    U32(u32),
    I32(i32),
    U64(u64),
    I64(i64),
    F32Bits(u32),
    F64Bits(u64),
}

#[derive(Debug, Clone)]
pub struct GffFile<'a> {
    bytes: Cow<'a, [u8]>,
    data_start: usize,
    big_endian: bool,
    templates: Vec<StructTemplate>,
}

impl<'a> GffFile<'a> {
    /// Parse the template directory without materializing referenced data.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        let header = bytes.get(..HEADER_SIZE).ok_or(Error::InvalidHeader)?;
        if &header[..8] != b"GFF V4.0" {
            return Err(Error::InvalidHeader);
        }
        let big_endian = match &header[8..12] {
            b"PC  " => false,
            b"X360" | b"PS3 " => true,
            _ => return Err(Error::UnsupportedPlatform(tag_at(header, 8))),
        };
        let count = word(header, 20, big_endian) as usize;
        let data_start = word(header, 24, big_endian) as usize;
        let directory = bytes.get(..data_start).ok_or(Error::InvalidDirectory)?;
        let struct_range = bounded_records(HEADER_SIZE, count, STRUCT_SIZE, directory.len())?;
        if count == 0 {
            return Err(Error::InvalidDirectory);
        }

        let mut templates = Vec::with_capacity(count);
        let mut next_field_start = struct_range.end;
        for entry in directory[struct_range.clone()].chunks_exact(STRUCT_SIZE) {
            let field_count = word(entry, 4, big_endian) as usize;
            let field_start = word(entry, 8, big_endian) as usize;
            let size = word(entry, 12, big_endian) as usize;
            let mut fields = Vec::new();
            if field_count != 0 {
                if field_start < next_field_start {
                    return Err(Error::InvalidDirectory);
                }
                let range = bounded_records(field_start, field_count, FIELD_SIZE, directory.len())?;
                next_field_start = range.end;
                fields.reserve(field_count);
                for field in directory[range].chunks_exact(FIELD_SIZE) {
                    let type_and_flags = word(field, 4, big_endian);
                    let label = word(field, 0, big_endian);
                    if fields
                        .last()
                        .is_some_and(|previous: &Field| previous.label >= label)
                    {
                        return Err(Error::InvalidDirectory);
                    }
                    fields.push(Field {
                        label,
                        type_id: type_and_flags as u16,
                        flags: (type_and_flags >> 16) as u16,
                        offset: word(field, 8, big_endian) as usize,
                    });
                }
            }
            templates.push(StructTemplate {
                tag: tag_at(entry, 0),
                size,
                fields,
            });
        }
        if templates[0].size > bytes.len() - data_start {
            return Err(Error::InvalidRoot);
        }
        Ok(Self {
            bytes: Cow::Borrowed(bytes),
            data_start,
            big_endian,
            templates,
        })
    }

    pub fn file_type(&self) -> [u8; 4] {
        tag_at(&self.bytes, 12)
    }

    pub fn file_version(&self) -> [u8; 4] {
        tag_at(&self.bytes, 16)
    }

    pub fn platform(&self) -> [u8; 4] {
        tag_at(&self.bytes, 8)
    }

    pub fn templates(&self) -> &[StructTemplate] {
        &self.templates
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn root_scalar(&self, label: u32) -> Result<Scalar, Error> {
        let (type_id, range) = self.root_scalar_slot(label)?;
        let mut bytes = [0; 8];
        let width = range.len();
        bytes[..width].copy_from_slice(&self.bytes[range]);
        if self.big_endian {
            bytes[..width].reverse();
        }
        let bits = u64::from_le_bytes(bytes);
        Ok(match type_id {
            0 => Scalar::U8(bits as u8),
            1 => Scalar::I8(bits as i8),
            2 => Scalar::U16(bits as u16),
            3 => Scalar::I16(bits as i16),
            4 => Scalar::U32(bits as u32),
            5 => Scalar::I32(bits as i32),
            6 => Scalar::U64(bits),
            7 => Scalar::I64(bits as i64),
            8 => Scalar::F32Bits(bits as u32),
            9 => Scalar::F64Bits(bits),
            _ => return Err(Error::UnsupportedField(label)),
        })
    }

    /// Edit one existing scalar of the same wire type, leaving all other
    /// bytes, including padding and unrecognized fields, intact.
    pub fn set_root_scalar(&mut self, label: u32, value: Scalar) -> Result<(), Error> {
        let (type_id, range) = self.root_scalar_slot(label)?;
        let (value_type, bits) = match value {
            Scalar::U8(value) => (0, u64::from(value)),
            Scalar::I8(value) => (1, value as u64),
            Scalar::U16(value) => (2, u64::from(value)),
            Scalar::I16(value) => (3, value as u64),
            Scalar::U32(value) => (4, u64::from(value)),
            Scalar::I32(value) => (5, value as u64),
            Scalar::U64(value) => (6, value),
            Scalar::I64(value) => (7, value as u64),
            Scalar::F32Bits(value) => (8, u64::from(value)),
            Scalar::F64Bits(value) => (9, value),
        };
        if value_type != type_id {
            return Err(Error::WrongScalarType(label));
        }
        let width = range.len();
        let mut bytes = bits.to_le_bytes();
        if self.big_endian {
            bytes[..width].reverse();
        }
        self.bytes.to_mut()[range].copy_from_slice(&bytes[..width]);
        Ok(())
    }

    fn root_scalar_slot(&self, label: u32) -> Result<(u16, Range<usize>), Error> {
        let root = &self.templates[0];
        let index = root
            .fields
            .binary_search_by_key(&label, |field| field.label)
            .map_err(|_| Error::MissingField(label))?;
        let field = root.fields[index];
        let width = match (field.flags, field.type_id) {
            (0, 0 | 1) => 1,
            (0, 2 | 3) => 2,
            (0, 4 | 5 | 8) => 4,
            (0, 6 | 7 | 9) => 8,
            _ => return Err(Error::UnsupportedField(label)),
        };
        let range = bounded_records(field.offset, 1, width, root.size)
            .map_err(|_| Error::InvalidFieldRange(label))?;
        Ok((
            field.type_id,
            self.data_start + range.start..self.data_start + range.end,
        ))
    }
}

fn bounded_records(
    start: usize,
    count: usize,
    size: usize,
    limit: usize,
) -> Result<Range<usize>, Error> {
    let end = count
        .checked_mul(size)
        .and_then(|bytes| start.checked_add(bytes))
        .filter(|end| *end <= limit)
        .ok_or(Error::InvalidDirectory)?;
    Ok(start..end)
}

fn tag_at(record: &[u8], offset: usize) -> [u8; 4] {
    [
        record[offset],
        record[offset + 1],
        record[offset + 2],
        record[offset + 3],
    ]
}

fn word(record: &[u8], offset: usize, big_endian: bool) -> u32 {
    let bytes = tag_at(record, offset);
    if big_endian {
        u32::from_be_bytes(bytes)
    } else {
        u32::from_le_bytes(bytes)
    }
}
