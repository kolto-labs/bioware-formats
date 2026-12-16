//! Deterministic KEY V1 indexes and BIFF V1 variable-resource archives.
//!
//! This encoder creates new files; it does not load or rewrite existing ones.
//! Archive and resource order follow the input. KEY paths use backslashes,
//! resrefs use lowercase ASCII, and build-date/reserved fields are zero.

use std::collections::HashSet;

use crate::error::{PatchError, Result};

const KEY_HEADER: usize = 64;
const FILE_ENTRY: usize = 12;
const KEY_ENTRY: usize = 22;
const BIF_HEADER: usize = 20;
const BIF_ENTRY: usize = 16;
const MAX_ARCHIVES: usize = 1 << 12;
const MAX_RESOURCES: usize = 1 << 20;

/// One variable resource, borrowing its original payload without modification.
#[derive(Debug, Clone, Copy)]
pub struct BifResource<'a> {
    /// Extensionless, 1–16 ASCII bytes: letters, digits, `_`, `-`, `+`, or `!`.
    pub resref: &'a str,
    /// Numeric resource type; the same value is written into KEY and BIF.
    pub resource_type: u16,
    /// Resource bytes. Empty payloads are supported.
    pub data: &'a [u8],
}

/// One archive and its resources, in the order to write them.
#[derive(Debug, Clone, Copy)]
pub struct BifArchive<'a> {
    /// Portable ASCII relative path. Either slash is accepted as a separator.
    /// Empty/dot components, Windows device names, control characters, reserved
    /// filename punctuation, and trailing spaces/dots are rejected.
    pub path: &'a str,
    /// Variable resources. Fixed resources are not supported.
    pub resources: &'a [BifResource<'a>],
}

/// Encoded files, ready for the caller to persist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyBif {
    /// KEY V1 index bytes.
    pub key: Vec<u8>,
    /// BIFF V1 bytes, in the same order as the input archives.
    pub bifs: Vec<Vec<u8>>,
}

/// Encode a KEY index and its BIF archives without accessing the filesystem.
///
/// KEY filename lengths include their terminating NUL. All offsets are
/// absolute file offsets; the BIF variable table begins at byte 20. IDs in
/// both files pack the archive index into the high 12 bits and the resource
/// index into the low 20 bits. Empty archive lists and empty BIFs are valid.
///
/// # Errors
///
/// Returns the crate's [`PatchError`] (`GEN-1`) for invalid paths/resrefs,
/// duplicate or file/directory-conflicting paths, duplicate `(resref, type)`
/// identities ignoring ASCII case (across all archives), or counts/sizes/offsets
/// that exceed their on-disk widths.
/// The same resref with different resource types is permitted.
pub fn encode(archives: &[BifArchive<'_>]) -> Result<KeyBif> {
    if archives.len() > MAX_ARCHIVES {
        return Err(invalid("more than 4096 archives cannot fit a resource ID"));
    }

    let mut paths = Vec::with_capacity(archives.len());
    let mut seen_paths = HashSet::new();
    let mut seen_resources = HashSet::new();
    let mut bif_sizes = Vec::with_capacity(archives.len());
    let mut resource_count = 0usize;
    let mut names_size = 0usize;

    // Validate and plan every size before allocating the encoded files.
    for archive in archives {
        let path = archive_path(archive.path)?;
        if !seen_paths.insert(path.to_ascii_lowercase()) {
            return Err(invalid(format!("duplicate archive path: {}", archive.path)));
        }
        let name_size = sum(path.len(), 1)?;
        u16::try_from(name_size).map_err(|_| invalid("archive filename exceeds 65535 bytes"))?;
        names_size = sum(names_size, name_size)?;
        paths.push(path);

        if archive.resources.len() > MAX_RESOURCES {
            return Err(invalid(
                "more than 1048576 resources cannot fit a BIF index",
            ));
        }
        resource_count = sum(resource_count, archive.resources.len())?;
        let mut size = table_end(BIF_HEADER, archive.resources.len(), BIF_ENTRY)?;
        for resource in archive.resources {
            validate_resref(resource.resref)?;
            if !seen_resources
                .insert((resource.resref.to_ascii_lowercase(), resource.resource_type))
            {
                return Err(invalid(format!(
                    "duplicate resource identity: {} ({})",
                    resource.resref, resource.resource_type
                )));
            }
            size = sum(size, resource.data.len())?;
        }
        bif_sizes.push(size);
    }

    // A BIF cannot also be a parent directory of another BIF. Check the full
    // set so declaration order and path casing cannot hide the conflict.
    for path in &seen_paths {
        for (at, _) in path.match_indices('\\') {
            if seen_paths.contains(&path[..at]) {
                return Err(invalid(format!(
                    "archive path is also a directory: {}",
                    &path[..at]
                )));
            }
        }
    }

    let names_at = table_end(KEY_HEADER, archives.len(), FILE_ENTRY)?;
    let keys_at = sum(names_at, names_size)?;
    let key_size = table_end(keys_at, resource_count, KEY_ENTRY)?;
    let mut key = vec![0u8; key_size];
    key[..8].copy_from_slice(b"KEY V1  ");
    put_u32(&mut key, 8, archives.len() as u32);
    put_u32(&mut key, 12, resource_count as u32);
    put_u32(&mut key, 16, KEY_HEADER as u32);
    put_u32(&mut key, 20, keys_at as u32);

    let mut name_at = names_at;
    let mut key_at = keys_at;
    let mut bifs = Vec::with_capacity(archives.len());
    for (archive_index, archive) in archives.iter().enumerate() {
        let path = &paths[archive_index];
        let file_at = KEY_HEADER + archive_index * FILE_ENTRY;
        put_u32(&mut key, file_at, bif_sizes[archive_index] as u32);
        put_u32(&mut key, file_at + 4, name_at as u32);
        put_u16(&mut key, file_at + 8, (path.len() + 1) as u16);
        put_u16(&mut key, file_at + 10, 1); // BIF resides on the hard drive.
        key[name_at..name_at + path.len()].copy_from_slice(path.as_bytes());
        name_at += path.len() + 1;

        let mut bif = vec![0u8; bif_sizes[archive_index]];
        bif[..8].copy_from_slice(b"BIFFV1  ");
        put_u32(&mut bif, 8, archive.resources.len() as u32);
        put_u32(&mut bif, 16, BIF_HEADER as u32);
        let mut data_at = BIF_HEADER + archive.resources.len() * BIF_ENTRY;
        for (resource_index, resource) in archive.resources.iter().enumerate() {
            let id = ((archive_index as u32) << 20) | resource_index as u32;
            let name = resource.resref.to_ascii_lowercase();
            key[key_at..key_at + name.len()].copy_from_slice(name.as_bytes());
            put_u16(&mut key, key_at + 16, resource.resource_type);
            put_u32(&mut key, key_at + 18, id);
            key_at += KEY_ENTRY;

            let entry_at = BIF_HEADER + resource_index * BIF_ENTRY;
            put_u32(&mut bif, entry_at, id);
            put_u32(&mut bif, entry_at + 4, data_at as u32);
            put_u32(&mut bif, entry_at + 8, resource.data.len() as u32);
            put_u32(&mut bif, entry_at + 12, u32::from(resource.resource_type));
            bif[data_at..data_at + resource.data.len()].copy_from_slice(resource.data);
            data_at += resource.data.len();
        }
        bifs.push(bif);
    }

    Ok(KeyBif { key, bifs })
}

fn invalid(message: impl Into<String>) -> PatchError {
    PatchError::general(1, format!("KEY/BIF: {}", message.into()))
}

/// Addition used for every on-disk size/offset, including the final file size.
fn sum(a: usize, b: usize) -> Result<usize> {
    a.checked_add(b)
        .filter(|&size| u32::try_from(size).is_ok())
        .ok_or_else(|| invalid("file size or offset exceeds the 32-bit format limit"))
}

fn table_end(start: usize, count: usize, width: usize) -> Result<usize> {
    let size = count
        .checked_mul(width)
        .ok_or_else(|| invalid("resource table size overflow"))?;
    sum(start, size)
}

fn validate_resref(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 16
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+' | b'!'))
    {
        return Err(invalid(format!("invalid resref: {name:?}")));
    }
    Ok(())
}

fn archive_path(path: &str) -> Result<String> {
    if path.is_empty()
        || !path.is_ascii()
        || path.bytes().any(|b| {
            b.is_ascii_control() || matches!(b, b'<' | b'>' | b':' | b'"' | b'|' | b'?' | b'*')
        })
    {
        return Err(invalid(format!("invalid archive path: {path:?}")));
    }
    for part in path.split(['/', '\\']) {
        let stem = part
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end_matches(' ')
            .to_ascii_lowercase();
        let device = matches!(
            stem.as_str(),
            "con" | "prn" | "aux" | "nul" | "conin$" | "conout$"
        ) || (stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'));
        if part.is_empty() || part.ends_with(['.', ' ']) || device {
            return Err(invalid(format!("unsafe archive path: {path:?}")));
        }
    }
    Ok(path.replace('/', "\\"))
}

fn put_u32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u16(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
}
