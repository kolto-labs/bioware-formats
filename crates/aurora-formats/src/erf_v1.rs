//! Wire codec for the little-endian ERF V1.0 directory used by Aurora and Odyssey.
//!
//! The codec does not interpret resource type IDs or choose archive precedence.
//! RIM and newer ERF layouts have their own directory structures.

use std::borrow::Cow;

use crate::error::{PatchError, Result};
use crate::latin1;

const HEADER_SIZE: usize = 160;
const KEY_SIZE: usize = 24;
const RESOURCE_SIZE: usize = 8;

/// A localized archive description.
#[derive(Debug, Clone)]
pub struct LocString {
    pub language_id: u32,
    pub text: String,
}

/// One ERF V1.0 directory entry and its payload.
#[derive(Debug, Clone)]
pub struct Resource<'a> {
    pub resref: Cow<'a, str>,
    pub res_type: u16,
    pub reserved: u16,
    pub data: &'a [u8],
}

/// The decoded header, descriptions, and directory in on-disk order.
#[derive(Debug, Clone)]
pub struct Archive<'a> {
    pub tag: [u8; 4],
    pub build_year: u32,
    pub build_day: u32,
    pub loc_string_strref: u32,
    pub loc_strings: Vec<LocString>,
    pub resources: Vec<Resource<'a>>,
}

fn supported_tag(tag: &[u8]) -> bool {
    matches!(tag, b"ERF " | b"MOD " | b"HAK " | b"SAV ")
}

fn section(bytes: &[u8], offset: usize, size: usize) -> Result<&[u8]> {
    bytes
        .get(offset..offset.saturating_add(size))
        .ok_or_else(|| PatchError::erf(6, "Archive ends before its directory or data does."))
}

fn u32_at(bytes: &[u8], offset: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        section(bytes, offset, 4)?.try_into().expect("four bytes"),
    ))
}

fn layout_error() -> PatchError {
    PatchError::erf(6, "ERF V1.0 archive exceeds its 32-bit file layout.")
}

/// The original name bytes and numeric fields of an ERF directory entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirectoryEntry<'a> {
    pub resref: &'a [u8; 16],
    pub res_type: u16,
    pub reserved: u16,
    pub offset: u32,
    pub size: u32,
}

/// A borrowed ERF V1.0 directory that does not read payloads or descriptions.
pub struct Directory<'a> {
    keys: &'a [u8],
    offsets: &'a [u8],
}

impl<'a> Directory<'a> {
    pub fn parse(bytes: &'a [u8], path: &str) -> Result<Self> {
        if bytes.len() < 8 || !supported_tag(&bytes[..4]) || &bytes[4..8] != b"V1.0" {
            return Err(PatchError::erf(
                6,
                format!(
                    "Unable to load file \"{path}\", it does not appear to be a valid ERF file type!"
                ),
            ));
        }
        let count = u32_at(bytes, 16)? as usize;
        if count == 0 {
            return Ok(Self {
                keys: &[],
                offsets: &[],
            });
        }
        let keys = section(
            bytes,
            u32_at(bytes, 24)? as usize,
            count.checked_mul(KEY_SIZE).ok_or_else(layout_error)?,
        )?;
        let offsets = section(
            bytes,
            u32_at(bytes, 28)? as usize,
            count.checked_mul(RESOURCE_SIZE).ok_or_else(layout_error)?,
        )?;
        Ok(Self { keys, offsets })
    }

    pub fn len(&self) -> usize {
        self.keys.len() / KEY_SIZE
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Return one entry in stored directory order.
    pub fn entry(&self, index: usize) -> Option<DirectoryEntry<'a>> {
        if index >= self.len() {
            return None;
        }
        let key = &self.keys[index * KEY_SIZE..][..KEY_SIZE];
        let offsets = &self.offsets[index * RESOURCE_SIZE..][..RESOURCE_SIZE];
        Some(DirectoryEntry {
            resref: key[..16].try_into().expect("validated key record"),
            res_type: u16::from_le_bytes([key[20], key[21]]),
            reserved: u16::from_le_bytes([key[22], key[23]]),
            offset: u32::from_le_bytes(offsets[..4].try_into().expect("validated resource record")),
            size: u32::from_le_bytes(offsets[4..].try_into().expect("validated resource record")),
        })
    }

    pub fn entries(&self) -> impl ExactSizeIterator<Item = DirectoryEntry<'a>> + '_ {
        (0..self.len()).map(|index| self.entry(index).expect("index is within the directory"))
    }
}

/// Parse the V1.0 directory, borrowing each resource payload from the input.
/// The resource table follows key order, as in the supported engine readers.
pub fn parse<'a>(bytes: &'a [u8], path: &str) -> Result<Archive<'a>> {
    let directory = Directory::parse(bytes, path)?;
    let loc_count = u32_at(bytes, 8)? as usize;
    let mut cursor = u32_at(bytes, 20)? as usize;
    let mut loc_strings = Vec::new();
    for _ in 0..loc_count {
        let header = section(bytes, cursor, 8)?;
        let language_id = u32_at(header, 0)?;
        let size = u32_at(header, 4)? as usize;
        cursor += 8;
        let text = latin1::decode(section(bytes, cursor, size)?);
        cursor += size;
        loc_strings.push(LocString { language_id, text });
    }

    let resources = directory
        .entries()
        .map(|entry| {
            Ok(Resource {
                resref: Cow::Owned(latin1::decode_nul_terminated(entry.resref)),
                res_type: entry.res_type,
                reserved: entry.reserved,
                data: section(bytes, entry.offset as usize, entry.size as usize)?,
            })
        })
        .collect::<Result<_>>()?;

    Ok(Archive {
        tag: bytes[..4].try_into().expect("four bytes"),
        build_year: u32_at(bytes, 32)?,
        build_day: u32_at(bytes, 36)?,
        loc_string_strref: u32_at(bytes, 40)?,
        loc_strings,
        resources,
    })
}

fn put_u32(out: &mut [u8], at: usize, value: u32) {
    out[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

/// Encode an archive in caller-provided resource order.
pub fn encode(
    tag: [u8; 4],
    build_stamp: (u32, u32),
    loc_string_strref: u32,
    loc_strings: &[LocString],
    resources: &[Resource<'_>],
) -> Result<Vec<u8>> {
    if !supported_tag(&tag) {
        return Err(PatchError::erf(6, "Unsupported ERF V1.0 archive tag."));
    }

    let loc_size = loc_strings
        .iter()
        .map(|s| 8 + latin1::byte_len(&s.text) as u64)
        .sum::<u64>();
    let key_offset = HEADER_SIZE as u64 + loc_size;
    let res_offset = key_offset + KEY_SIZE as u64 * resources.len() as u64;
    let data_offset = res_offset + RESOURCE_SIZE as u64 * resources.len() as u64;
    let total = data_offset
        + resources
            .iter()
            .map(|entry| entry.data.len() as u64)
            .sum::<u64>();
    let total = u32::try_from(total).map_err(|_| layout_error())?;
    let mut out = vec![0; total as usize];

    out[..4].copy_from_slice(&tag);
    out[4..8].copy_from_slice(b"V1.0");
    for (i, value) in [
        loc_strings.len() as u32,
        loc_size as u32,
        resources.len() as u32,
        HEADER_SIZE as u32,
        key_offset as u32,
        res_offset as u32,
        build_stamp.0,
        build_stamp.1,
        loc_string_strref,
    ]
    .into_iter()
    .enumerate()
    {
        put_u32(&mut out, 8 + i * 4, value);
    }

    let mut cursor = HEADER_SIZE;
    for entry in loc_strings {
        let encoded = latin1::encode(&entry.text);
        put_u32(&mut out, cursor, entry.language_id);
        put_u32(&mut out, cursor + 4, encoded.len() as u32);
        cursor += 8;
        out[cursor..cursor + encoded.len()].copy_from_slice(&encoded);
        cursor += encoded.len();
    }

    let mut payload_at = data_offset as usize;
    for (i, resource) in resources.iter().enumerate() {
        let key_at = key_offset as usize + i * KEY_SIZE;
        out[key_at..key_at + 16].copy_from_slice(&latin1::encode_fixed::<16>(&resource.resref));
        put_u32(&mut out, key_at + 16, i as u32);
        out[key_at + 20..key_at + 22].copy_from_slice(&resource.res_type.to_le_bytes());
        out[key_at + 22..key_at + 24].copy_from_slice(&resource.reserved.to_le_bytes());

        let res_at = res_offset as usize + i * RESOURCE_SIZE;
        put_u32(&mut out, res_at, payload_at as u32);
        put_u32(&mut out, res_at + 4, resource.data.len() as u32);
        out[payload_at..payload_at + resource.data.len()].copy_from_slice(resource.data);
        payload_at += resource.data.len();
    }

    Ok(out)
}
