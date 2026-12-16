//! Deterministic KEY V1 indexes and BIFF V1 archives with packed resource IDs.
//!
//! This encoder creates new files; it does not load or rewrite existing ones.
//! Archive and resource order follow the input. KEY paths use backslashes,
//! resrefs use lowercase ASCII, and build-date/reserved fields are zero.
//! The encoder supports the packed IDs and size convention used by Odyssey
//! and the V1 directory conventions observed in Neverwinter Nights: Enhanced Edition.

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
/// index into the low 20 bits. `drive_flags` is written to every KEY file
/// directory entry. Empty archive lists and empty BIFs are valid.
///
/// # Errors
///
/// Returns the crate's [`PatchError`] (`GEN-1`) for invalid paths/resrefs,
/// duplicate or file/directory-conflicting paths, duplicate `(resref, type)`
/// identities ignoring ASCII case (across all archives), or counts/sizes/offsets
/// that exceed their on-disk widths.
/// The same resref with different resource types is permitted.
pub fn encode_packed_ids(archives: &[BifArchive<'_>], drive_flags: u16) -> Result<KeyBif> {
    encode_v1(archives, drive_flags, BifConvention::PackedArchiveId)
}

/// Encode an uncompressed KEY V1 and BIFF V1 set with NWN EE directory conventions.
///
/// The KEY uses drive flags of zero, a filename length excluding the stored
/// terminator, and the length of the variable-resource table in the BIF size
/// field. BIF IDs repeat the low 12 bits of the resource index in the upper
/// field. KEY IDs still use the archive index in their upper field.
///
/// Input validation and ordering follow [`encode_packed_ids`].
pub fn encode_nwn_ee_v1(archives: &[BifArchive<'_>]) -> Result<KeyBif> {
    encode_v1(archives, 0, BifConvention::NwnEe)
}

#[derive(Clone, Copy)]
enum BifConvention {
    PackedArchiveId,
    NwnEe,
}

fn encode_v1(
    archives: &[BifArchive<'_>],
    drive_flags: u16,
    convention: BifConvention,
) -> Result<KeyBif> {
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
        let table_size = archive.resources.len() * BIF_ENTRY;
        let (declared_size, filename_size) = match convention {
            BifConvention::PackedArchiveId => (bif_sizes[archive_index], path.len() + 1),
            BifConvention::NwnEe => (table_size, path.len()),
        };
        put_u32(&mut key, file_at, declared_size as u32);
        put_u32(&mut key, file_at + 4, name_at as u32);
        put_u16(&mut key, file_at + 8, filename_size as u16);
        put_u16(&mut key, file_at + 10, drive_flags);
        key[name_at..name_at + path.len()].copy_from_slice(path.as_bytes());
        name_at += path.len() + 1;

        let mut bif = vec![0u8; bif_sizes[archive_index]];
        bif[..8].copy_from_slice(b"BIFFV1  ");
        put_u32(&mut bif, 8, archive.resources.len() as u32);
        put_u32(&mut bif, 16, BIF_HEADER as u32);
        let mut data_at = BIF_HEADER + table_size;
        for (resource_index, resource) in archive.resources.iter().enumerate() {
            let id = ((archive_index as u32) << 20) | resource_index as u32;
            let name = resource.resref.to_ascii_lowercase();
            key[key_at..key_at + name.len()].copy_from_slice(name.as_bytes());
            put_u16(&mut key, key_at + 16, resource.resource_type);
            put_u32(&mut key, key_at + 18, id);
            key_at += KEY_ENTRY;

            let entry_at = BIF_HEADER + resource_index * BIF_ENTRY;
            let bif_id = match convention {
                BifConvention::PackedArchiveId => id,
                BifConvention::NwnEe => ((resource_index as u32) << 20) | resource_index as u32,
            };
            put_u32(&mut bif, entry_at, bif_id);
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

/// One BIF reference as recorded in a KEY V1 directory.
///
/// The size field's meaning depends on the producer. It can be the full
/// BIF length or the variable directory length.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyFileRef {
    pub name: String,
    pub declared_size: u32,
    pub drive_flags: u16,
}

/// One resource-directory row from a KEY V1 index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyResource {
    pub resref: String,
    pub resource_type: u16,
    pub id: u32,
}

impl KeyResource {
    pub fn bif_index(&self) -> usize {
        (self.id >> 20) as usize
    }

    pub fn resource_index(&self) -> usize {
        (self.id & 0x000F_FFFF) as usize
    }
}

/// A KEY V1 directory with unresolved paths and uninterpreted file metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyIndex {
    pub files: Vec<KeyFileRef>,
    pub resources: Vec<KeyResource>,
    pub build_year: u32,
    pub build_day: u32,
}

/// One BIFF V1 variable-resource directory entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BifVariable {
    pub id: u32,
    pub offset: u32,
    pub size: u32,
    pub resource_type: u32,
}

/// The BIFF V1 variable directory and the recorded fixed-resource count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BifDirectory {
    pub fixed_count: u32,
    pub variable: Vec<BifVariable>,
}

fn read_section(data: &[u8], start: usize, length: usize) -> Result<&[u8]> {
    let end = start
        .checked_add(length)
        .ok_or_else(|| invalid("directory range overflow"))?;
    data.get(start..end).ok_or_else(|| {
        invalid(format!(
            "directory range {start}..{end} exceeds {} bytes",
            data.len()
        ))
    })
}

fn read_table(data: &[u8], offset: u32, count: u32, width: usize) -> Result<&[u8]> {
    if count == 0 {
        return Ok(&[]);
    }
    let length = (count as usize)
        .checked_mul(width)
        .ok_or_else(|| invalid("directory size overflow"))?;
    read_section(data, offset as usize, length)
}

fn read_u32(record: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(
        record[at..at + 4]
            .try_into()
            .expect("validated record size"),
    )
}

fn read_u16(record: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(
        record[at..at + 2]
            .try_into()
            .expect("validated record size"),
    )
}

fn cstr(data: &[u8]) -> String {
    let end = data
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(data.len());
    String::from_utf8_lossy(&data[..end]).into_owned()
}

/// Read a KEY V1 index without resolving BIF paths or interpreting the size field.
pub fn read_key(data: &[u8]) -> Result<KeyIndex> {
    let header = read_section(data, 0, 32)?;
    if &header[..8] != b"KEY V1  " {
        return Err(invalid("expected a KEY V1 index"));
    }
    let files = read_table(data, read_u32(header, 16), read_u32(header, 8), FILE_ENTRY)?;
    let keys = read_table(data, read_u32(header, 20), read_u32(header, 12), KEY_ENTRY)?;
    let mut refs = Vec::with_capacity(files.len() / FILE_ENTRY);
    for row in files.chunks_exact(FILE_ENTRY) {
        let offset = read_u32(row, 4) as usize;
        let suffix = data
            .get(offset..)
            .ok_or_else(|| invalid("BIF filename offset exceeds the KEY"))?;
        let len = usize::from(read_u16(row, 8)).min(suffix.len());
        let mut name = cstr(&suffix[..len]);
        if name.is_empty() {
            name = cstr(suffix);
        }
        refs.push(KeyFileRef {
            name,
            declared_size: read_u32(row, 0),
            drive_flags: read_u16(row, 10),
        });
    }
    let mut resources = Vec::with_capacity(keys.len() / KEY_ENTRY);
    for row in keys.chunks_exact(KEY_ENTRY) {
        let resource = KeyResource {
            resref: cstr(&row[..16]),
            resource_type: read_u16(row, 16),
            id: read_u32(row, 18),
        };
        if resource.bif_index() >= refs.len() {
            return Err(invalid(format!(
                "key entry {} ({}) points at BIF #{} but only {} are declared",
                resources.len(),
                resource.resref,
                resource.bif_index(),
                refs.len()
            )));
        }
        resources.push(resource);
    }
    Ok(KeyIndex {
        files: refs,
        resources,
        build_year: read_u32(header, 24),
        build_day: read_u32(header, 28),
    })
}

/// Read a BIFF V1 variable directory without reading or validating payloads.
/// A caller can supply only the header and table. Fixed rows are not decoded.
pub fn read_bif_directory(data: &[u8]) -> Result<BifDirectory> {
    let header = read_section(data, 0, BIF_HEADER)?;
    if &header[..8] != b"BIFFV1  " {
        return Err(invalid("expected a BIFF V1 archive"));
    }
    let rows = read_table(data, read_u32(header, 16), read_u32(header, 8), BIF_ENTRY)?;
    let variable = rows
        .chunks_exact(BIF_ENTRY)
        .map(|row| BifVariable {
            id: read_u32(row, 0),
            offset: read_u32(row, 4),
            size: read_u32(row, 8),
            resource_type: read_u32(row, 12),
        })
        .collect();
    Ok(BifDirectory {
        fixed_count: read_u32(header, 12),
        variable,
    })
}
