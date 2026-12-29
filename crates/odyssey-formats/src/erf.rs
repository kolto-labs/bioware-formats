//! Archive files (`ERF`, `MOD`, `HAK`, `SAV`, and `RIM`).
//!
//! Archives bundle many game resources into one file. All five share a
//! four-character type tag and version `V1.0`; ERF-family archives carry
//! localized description strings and split their directory into a key list and
//! a resource list, while RIM keeps a single combined directory.
//!
//! Saving rebuilds the whole archive. Existing resources keep their order and
//! newly added ones follow, so the result is reproducible on every platform.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{PatchError, Result};
use crate::{erf_v1, fsutil, latin1, text};

pub use erf_v1::LocString;

const RIM_HEADER_SIZE: u32 = 120;
const RIM_KEY_ENTRY_SIZE: u32 = 32;

/// Which archive flavour a file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    /// Module archive.
    Mod,
    /// Resource pack.
    Hak,
    /// Generic archive.
    Erf,
    /// Saved game.
    Sav,
    /// Room resource archive, with a simpler directory.
    Rim,
}

impl ArchiveKind {
    /// The four-character tag written at the start of the file.
    pub fn tag(self) -> &'static [u8; 4] {
        match self {
            ArchiveKind::Mod => b"MOD ",
            ArchiveKind::Hak => b"HAK ",
            ArchiveKind::Erf => b"ERF ",
            ArchiveKind::Sav => b"SAV ",
            ArchiveKind::Rim => b"RIM ",
        }
    }

    /// Recognise a tag, or `None` when it is not an archive.
    pub fn from_tag(tag: &[u8]) -> Option<Self> {
        match tag {
            b"MOD " => Some(ArchiveKind::Mod),
            b"HAK " => Some(ArchiveKind::Hak),
            b"ERF " => Some(ArchiveKind::Erf),
            b"SAV " => Some(ArchiveKind::Sav),
            b"RIM " => Some(ArchiveKind::Rim),
            _ => None,
        }
    }

    /// True for the RIM layout, which has no description strings.
    pub fn is_rim(self) -> bool {
        matches!(self, ArchiveKind::Rim)
    }
}

/// One on-disk directory entry. Payloads can be borrowed as they are needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchiveEntry<'a> {
    pub resref: &'a [u8; 16],
    pub res_type: u16,
    pub offset: u32,
    pub size: u32,
    reserved_erf: u16,
    reserved_rim: u16,
}

/// Validated archive directory tables with no resource payload copies.
/// Localized description strings and payload ranges are checked by the
/// consumers that read them.
pub struct ArchiveDirectory<'a> {
    kind: ArchiveKind,
    bytes: &'a [u8],
    tables: DirectoryTables<'a>,
}

enum DirectoryTables<'a> {
    Erf(erf_v1::Directory<'a>),
    Rim(&'a [u8]),
}

impl<'a> ArchiveDirectory<'a> {
    pub fn parse(bytes: &'a [u8], path: &str) -> Result<Self> {
        let kind = match bytes.get(..8) {
            Some(signature) if &signature[4..] == b"V1.0" => ArchiveKind::from_tag(&signature[..4]),
            _ => None,
        }
        .ok_or_else(|| {
            PatchError::erf(
                6,
                format!("Unable to load file \"{path}\", it does not appear to be a valid ERF file type!"),
            )
        })?;

        let tables = if kind.is_rim() {
            DirectoryTables::Rim(directory_table(
                bytes,
                read_u32(bytes, 16)?,
                read_u32(bytes, 12)?,
                RIM_KEY_ENTRY_SIZE,
            )?)
        } else {
            DirectoryTables::Erf(erf_v1::Directory::parse(bytes, path)?)
        };
        Ok(Self {
            kind,
            bytes,
            tables,
        })
    }

    pub fn kind(&self) -> ArchiveKind {
        self.kind
    }

    /// Return entries in their original directory order.
    pub fn entries(&self) -> impl ExactSizeIterator<Item = ArchiveEntry<'a>> + '_ {
        let count = match &self.tables {
            DirectoryTables::Erf(directory) => directory.len(),
            DirectoryTables::Rim(keys) => keys.len() / RIM_KEY_ENTRY_SIZE as usize,
        };
        (0..count).map(|index| match &self.tables {
            DirectoryTables::Erf(directory) => {
                let entry = directory
                    .entry(index)
                    .expect("index is within the directory");
                ArchiveEntry {
                    resref: entry.resref,
                    res_type: entry.res_type,
                    offset: entry.offset,
                    size: entry.size,
                    reserved_erf: entry.reserved,
                    reserved_rim: 0,
                }
            }
            DirectoryTables::Rim(keys) => {
                let at = index * RIM_KEY_ENTRY_SIZE as usize;
                let key = &keys[at..][..RIM_KEY_ENTRY_SIZE as usize];
                let u16_at = |i| u16::from_le_bytes([key[i], key[i + 1]]);
                let u32_at = |i| {
                    u32::from_le_bytes(key[i..i + 4].try_into().expect("validated RIM directory"))
                };
                ArchiveEntry {
                    resref: key[..16].try_into().expect("validated RIM directory"),
                    res_type: u16_at(16),
                    reserved_erf: u16_at(18),
                    reserved_rim: u16_at(22),
                    offset: u32_at(24),
                    size: u32_at(28),
                }
            }
        })
    }

    /// Borrow one resource after validating its range against the archive.
    pub fn payload(&self, entry: ArchiveEntry<'_>) -> Result<&'a [u8]> {
        read_slice(self.bytes, entry.offset, entry.size)
    }
}

fn directory_table(bytes: &[u8], offset: u32, count: u32, stride: u32) -> Result<&[u8]> {
    // A zero-count table can have an arbitrary unused pointer.
    if count == 0 {
        return Ok(&[]);
    }
    let length = count.checked_mul(stride).ok_or_else(|| {
        PatchError::erf(6, "Archive directory size exceeds the V1.0 offset range")
    })?;
    read_slice(bytes, offset, length)
}

/// One resource stored inside an archive.
#[derive(Debug, Clone)]
pub struct Resource {
    /// Resource name without extension.
    pub resref: String,
    /// Numeric type identifying the resource's extension.
    pub res_type: u16,
    /// Unused field preserved from the directory entry.
    pub reserved_erf: u16,
    /// Unused field preserved from RIM directory entries.
    pub reserved_rim: u16,
    /// The resource's bytes.
    pub data: Vec<u8>,
}

impl Resource {
    /// Filename this resource would have when extracted.
    pub fn file_name(&self) -> String {
        let ext = res_type_to_extension(self.res_type);
        if ext.is_empty() {
            self.resref.clone()
        } else {
            format!("{}.{}", self.resref, ext)
        }
    }
}

/// A file queued to be added when the archive is next saved.
#[derive(Debug, Clone)]
struct PendingAdd {
    source_path: String,
    save_as: String,
}

/// A loaded archive.
#[derive(Debug, Clone)]
pub struct ErfFile {
    /// Which archive flavour this is.
    pub kind: ArchiveKind,
    /// Localized description strings. Always empty for RIM archives.
    pub loc_strings: Vec<LocString>,
    /// String-table reference for the archive description.
    pub loc_string_strref: u32,
    /// Value of the RIM header's unused leading field.
    pub rim_unknown: u32,
    resources: Vec<Resource>,
    pending: Vec<PendingAdd>,
    path: String,
    loaded: bool,
    dirty: bool,
    preserve_directory_order: bool,
    source_build_stamp: Option<(u32, u32)>,
    build_stamp_override: Option<(u32, u32)>,
}

impl Default for ErfFile {
    fn default() -> Self {
        Self {
            kind: ArchiveKind::Erf,
            loc_strings: Vec::new(),
            loc_string_strref: 0,
            rim_unknown: 0,
            resources: Vec::new(),
            pending: Vec::new(),
            path: String::new(),
            loaded: false,
            dirty: false,
            preserve_directory_order: false,
            source_build_stamp: None,
            build_stamp_override: None,
        }
    }
}

impl ErfFile {
    /// An empty, unloaded archive.
    pub fn new() -> Self {
        Self::default()
    }

    /// Start a blank archive of the given flavour.
    pub fn create(path: &str, kind: ArchiveKind) -> Self {
        Self {
            kind,
            path: path.to_string(),
            loaded: true,
            ..Self::default()
        }
    }

    /// Reconstruct an archive from exact native directory entries.
    ///
    /// Serialization keeps the supplied sequence, including repeated names
    /// and case variants of the same name and type. Lookups still return the
    /// first matching member. Use [Self::create] for ordinary authoring with
    /// canonical directory order.
    ///
    /// # Errors
    ///
    /// Returns an error if a name cannot fit in 16 Latin-1 bytes or contains
    /// a control character, path separator, or other forbidden filename
    /// character.
    pub fn from_ordered_resources(
        path: &str,
        kind: ArchiveKind,
        resources: Vec<Resource>,
    ) -> Result<Self> {
        for resource in &resources {
            validate_exact_resource_name(&resource.resref, '\u{ff}')?;
        }
        Ok(Self {
            dirty: !resources.is_empty(),
            resources,
            preserve_directory_order: true,
            ..Self::create(path, kind)
        })
    }

    /// Reconstruct an ERF-family archive with an exact directory and build stamp.
    ///
    /// Serialization writes the supplied raw `(year, day)` words unchanged.
    ///
    /// # Errors
    ///
    /// Rejects RIM archives and names rejected by [Self::from_ordered_resources].
    pub fn from_ordered_resources_with_build_stamp(
        path: &str,
        kind: ArchiveKind,
        resources: Vec<Resource>,
        stamp: (u32, u32),
    ) -> Result<Self> {
        if kind.is_rim() {
            return Err(PatchError::erf(
                6,
                "RIM archives do not have a build stamp.",
            ));
        }
        Ok(Self {
            build_stamp_override: Some(stamp),
            ..Self::from_ordered_resources(path, kind, resources)?
        })
    }

    /// Raw `(year, day)` words read from an ERF-family archive or explicitly
    /// supplied for ordered reconstruction. RIM archives have no build stamp.
    ///
    /// Ordinary writes use the current date, even when a source stamp is known.
    pub fn build_stamp(&self) -> Option<(u32, u32)> {
        if self.kind.is_rim() {
            return None;
        }
        self.build_stamp_override.or(self.source_build_stamp)
    }

    /// True once an archive has been read or created.
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// True when resources have been added or removed since loading.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Path the archive was read from.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Resources currently stored, not counting queued additions.
    pub fn resources(&self) -> &[Resource] {
        &self.resources
    }

    /// Insert bytes using the resource's numeric type, without resolving an extension.
    /// Replaces an existing member with the same name and type.
    pub fn upsert_resource(&mut self, mut resource: Resource) -> Result<()> {
        if !self.loaded {
            return Err(PatchError::erf(
                2,
                "Unable to add resource to file, no ERF file is open!",
            ));
        }

        resource.resref = text::string_to_resref(&resource.resref);
        self.store_resource(resource);
        self.dirty = true;
        Ok(())
    }

    /// Insert a resource with its exact native directory name.
    ///
    /// This supports names found in retail capsules, including embedded
    /// spaces. Use `ArchiveDirectory` to inspect the serialized identity.
    pub fn upsert_exact_resource(&mut self, resource: Resource) -> Result<()> {
        if !self.loaded {
            return Err(PatchError::erf(
                2,
                "Unable to add resource to file, no ERF file is open!",
            ));
        }
        validate_exact_resource_name(&resource.resref, '~')?;
        self.store_resource(resource);
        self.dirty = true;
        Ok(())
    }

    /// Replace only the payload of a stored member, preserving its directory entry.
    ///
    /// Returns false if the exact name and type are absent. Name matching is
    /// ASCII case-insensitive, as in other archive lookups.
    pub fn replace_resource_data(&mut self, name: &str, res_type: u16, data: &[u8]) -> bool {
        let Some(index) = self.position_of(name, res_type) else {
            return false;
        };
        self.resources[index].data.clear();
        self.resources[index].data.extend_from_slice(data);
        self.dirty = true;
        true
    }

    fn store_resource(&mut self, resource: Resource) {
        match self.position_of(&resource.resref, resource.res_type) {
            Some(index) => self.resources[index] = resource,
            None => self.resources.push(resource),
        }
    }

    /// Number of stored resources.
    pub fn count(&self) -> usize {
        self.resources.len()
    }

    /// Number of queued additions.
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    /// Quick check of whether a file on disk is an archive.
    pub fn is_valid_archive(path: &str) -> bool {
        let Ok(bytes) = fsutil::read_file(path) else {
            return false;
        };
        if bytes.len() < 8 {
            return false;
        }
        &bytes[4..8] == b"V1.0" && ArchiveKind::from_tag(&bytes[0..4]).is_some()
    }

    /// Read an archive from disk.
    pub fn load(path: &str) -> Result<Self> {
        if !fsutil::file_exists(path) {
            return Err(PatchError::erf(
                5,
                format!("Unable to load file \"{path}\", file not found!"),
            ));
        }

        let bytes = fsutil::read_file(path)
            .map_err(|e| PatchError::erf(5, format!("Unable to read archive {path}: {e}")))?;
        Self::parse(&bytes, path)
    }

    /// Parse archive bytes using the patcher's legacy name normalization.
    pub fn parse(bytes: &[u8], path: &str) -> Result<Self> {
        Self::parse_with_names(bytes, path, |name| text::string_to_resref(&name))
    }

    /// Parse an existing archive without normalizing its stored resource names.
    pub fn parse_preserving_names(bytes: &[u8], path: &str) -> Result<Self> {
        Self::parse_with_names(bytes, path, |name| name)
    }

    fn parse_with_names(
        bytes: &[u8],
        path: &str,
        resource_name: impl Fn(String) -> String,
    ) -> Result<Self> {
        if bytes.len() < 8 {
            return Err(PatchError::erf(
                6,
                format!("Unable to load file \"{path}\", it does not appear to be a valid ERF file type!"),
            ));
        }

        let kind = ArchiveKind::from_tag(&bytes[0..4]);
        if &bytes[4..8] != b"V1.0" || kind.is_none() {
            return Err(PatchError::erf(
                6,
                format!("Unable to load file \"{path}\", it does not appear to be a valid ERF file type!"),
            ));
        }

        let kind = kind.expect("checked above");
        let mut archive = Self {
            kind,
            path: path.to_string(),
            loaded: true,
            ..Self::default()
        };

        if kind.is_rim() {
            archive.rim_unknown = read_u32(bytes, 8)?;
            let directory = ArchiveDirectory::parse(bytes, path)?;
            for entry in directory.entries() {
                archive.resources.push(Resource {
                    resref: resource_name(latin1::decode_nul_terminated(entry.resref)),
                    res_type: entry.res_type,
                    reserved_erf: entry.reserved_erf,
                    reserved_rim: entry.reserved_rim,
                    data: directory.payload(entry)?.to_vec(),
                });
            }
        } else {
            let decoded = erf_v1::parse(bytes, path)?;
            archive.source_build_stamp = Some((decoded.build_year, decoded.build_day));
            archive.loc_string_strref = decoded.loc_string_strref;
            archive.loc_strings = decoded.loc_strings;
            archive.resources = decoded
                .resources
                .into_iter()
                .map(|entry| Resource {
                    resref: resource_name(entry.resref.into_owned()),
                    res_type: entry.res_type,
                    reserved_erf: entry.reserved,
                    reserved_rim: 0,
                    data: entry.data.to_vec(),
                })
                .collect();
        }

        Ok(archive)
    }

    /// Position of a stored resource matching a name and type.
    fn position_of(&self, resref: &str, res_type: u16) -> Option<usize> {
        self.resources
            .iter()
            .position(|r| r.resref.eq_ignore_ascii_case(resref) && r.res_type == res_type)
    }

    /// True when a resource matching this filename is already stored.
    ///
    /// Queued additions are only considered when `include_pending` is set, so a
    /// caller that adds several files in one session sees each of them as new
    /// unless it asks otherwise.
    pub fn resource_exists(&self, file_name: &str, include_pending: bool) -> Result<bool> {
        if !self.loaded {
            return Err(PatchError::erf(
                3,
                "Unable to get resource from file, no ERF file is open!",
            ));
        }

        let resref = text::string_to_resref(&text::strip_extension(file_name).to_lowercase());
        let res_type = extension_to_res_type(&text::extract_file_ext(file_name));

        if self.position_of(&resref, res_type).is_some() {
            return Ok(true);
        }

        if include_pending {
            for entry in &self.pending {
                let queued_name = text::extract_file_name(&entry.save_as);
                if queued_name.eq_ignore_ascii_case(&text::extract_file_name(file_name)) {
                    return Ok(true);
                }

                let queued_resref =
                    text::string_to_resref(&text::strip_extension(&entry.save_as).to_lowercase());
                let queued_ext = text::extract_file_ext(&entry.save_as);
                if queued_resref == resref
                    && queued_ext.eq_ignore_ascii_case(&text::extract_file_ext(file_name))
                {
                    return Ok(true);
                }
            }
        }

        Ok(false)
    }

    /// Extract a resource's bytes.
    pub fn resource_data(&self, resref: &str, res_type: u16) -> Result<&[u8]> {
        if !self.loaded {
            return Err(PatchError::erf(
                3,
                "Unable to get resource from file, no ERF file is open!",
            ));
        }

        self.position_of(resref, res_type)
            .map(|i| self.resources[i].data.as_slice())
            .ok_or_else(|| {
                PatchError::erf(
                    14,
                    format!(
                        "Resource \"{}.{}\" could not be found in the ERF file. Unable to extract it!",
                        resref,
                        res_type_to_extension(res_type)
                    ),
                )
            })
    }

    /// Extract a resource to a file on disk.
    pub fn extract_to(&self, resref: &str, res_type: u16, destination: &str) -> Result<()> {
        let data = self.resource_data(resref, res_type)?.to_vec();
        fsutil::write_file(destination, &data).map_err(|e| {
            PatchError::erf(
                12,
                format!("Unable to write extracted resource to {destination}: {e}"),
            )
        })
    }

    /// Remove a resource, or cancel a queued addition of it.
    pub fn delete_resource(&mut self, resref: &str, res_type: u16) -> Result<()> {
        if !self.loaded {
            return Err(PatchError::erf(
                4,
                "Unable to delete resource from file, no ERF file is open!",
            ));
        }

        if let Some(index) = self.position_of(resref, res_type) {
            self.resources.remove(index);
            self.dirty = true;
            return Ok(());
        }

        let wanted = format!("{}.{}", resref, res_type_to_extension(res_type)).to_lowercase();
        if let Some(index) = self
            .pending
            .iter()
            .position(|p| text::extract_file_name(&p.source_path).to_lowercase() == wanted)
        {
            self.pending.remove(index);
            return Ok(());
        }

        Err(PatchError::erf(
            8,
            format!("Unable to delete resource from file, resource \"{resref}\" not found!"),
        ))
    }

    /// Queue a file to be added when the archive is saved.
    ///
    /// `save_as` renames the resource; leaving it empty keeps the source
    /// filename. An existing resource of the same name and type is replaced only
    /// when `replace` is set, otherwise this reports an error.
    pub fn add_resource(&mut self, source_path: &str, replace: bool, save_as: &str) -> Result<()> {
        if !self.loaded {
            return Err(PatchError::erf(
                2,
                "Unable to add resource to file, no ERF file is open!",
            ));
        }

        let target_name = if save_as.is_empty() {
            text::extract_file_name(source_path)
        } else {
            save_as.to_string()
        };

        let extension = text::extract_file_ext(&target_name);
        let stem = text::strip_extension(&text::extract_file_name(&target_name)).to_lowercase();
        let ext_no_dot = extension.trim_start_matches('.').to_lowercase();
        let res_type = extension_to_res_type(&extension);

        if res_type == 0xFFFF {
            return Err(PatchError::erf(
                9,
                format!("Cannot add resource \"{stem}\"! Unsupported file type \"{ext_no_dot}\" encountered!"),
            ));
        }

        if self.position_of(&stem, res_type).is_some() {
            if !replace {
                return Err(PatchError::erf(
                    10,
                    format!("Cannot add resource \"{stem}.{ext_no_dot}\"! A file with this name already exists in the ERF!"),
                ));
            }
            self.delete_resource(&stem, res_type)?;
        }

        let source_name = text::extract_file_name(source_path).to_lowercase();
        if let Some(index) = self
            .pending
            .iter()
            .position(|p| text::extract_file_name(&p.source_path).to_lowercase() == source_name)
        {
            if !replace {
                return Err(PatchError::erf(
                    11,
                    format!("Cannot add resource \"{stem}.{ext_no_dot}\"! A file with this name has already been added to the ERF!"),
                ));
            }
            self.pending.remove(index);
        }

        self.pending.push(PendingAdd {
            source_path: source_path.to_string(),
            save_as: target_name,
        });
        self.dirty = true;

        Ok(())
    }

    /// Merge queued additions into the resource list.
    ///
    /// A queued file whose name matches a stored resource replaces it, which is
    /// what happens when both land in the same rebuild.
    fn absorb_pending(&mut self) -> Result<()> {
        let queued = std::mem::take(&mut self.pending);

        for entry in queued {
            let data = fsutil::read_file(&entry.source_path).map_err(|e| {
                PatchError::erf(
                    13,
                    format!(
                        "Unable to read \"{}\" while saving the archive: {e}",
                        entry.source_path
                    ),
                )
            })?;

            let name = text::extract_file_name(&entry.save_as);
            let resref = text::string_to_resref(&text::strip_extension(&name));
            let res_type = extension_to_res_type(&text::extract_file_ext(&name));

            let resource = Resource {
                resref,
                res_type,
                reserved_erf: 0,
                reserved_rim: 0,
                data,
            };

            self.store_resource(resource);
        }

        Ok(())
    }

    /// Serialize the archive, including queued additions.
    pub fn to_bytes(&mut self) -> Result<Vec<u8>> {
        if !self.loaded {
            return Err(PatchError::erf(1, "Unable to save, no ERF file is open!"));
        }

        self.absorb_pending()?;

        let mut ordered: Vec<&Resource> = self.resources.iter().collect();
        if !self.preserve_directory_order {
            // Match how the original rebuilt archives from a working folder.
            ordered.sort_by_key(|r| r.file_name().to_lowercase());
        }

        if self.kind.is_rim() {
            Ok(self.write_rim(&ordered))
        } else {
            self.write_erf(&ordered)
        }
    }

    fn write_rim(&self, ordered: &[&Resource]) -> Vec<u8> {
        let entry_count = ordered.len() as u32;
        let key_offset = RIM_HEADER_SIZE;
        let data_start = key_offset + RIM_KEY_ENTRY_SIZE * entry_count;

        let total: usize =
            data_start as usize + ordered.iter().map(|r| r.data.len()).sum::<usize>();
        let mut out = vec![0u8; total];

        out[0..4].copy_from_slice(self.kind.tag());
        out[4..8].copy_from_slice(b"V1.0");
        put_u32(&mut out, 8, self.rim_unknown);
        put_u32(&mut out, 12, entry_count);
        put_u32(&mut out, 16, key_offset);

        let mut data_at = data_start;
        for (i, resource) in ordered.iter().enumerate() {
            let key_at = (key_offset + RIM_KEY_ENTRY_SIZE * i as u32) as usize;

            out[key_at..key_at + 16].copy_from_slice(&latin1::encode_fixed::<16>(&resource.resref));
            put_u16(&mut out, key_at + 16, resource.res_type);
            put_u16(&mut out, key_at + 18, resource.reserved_erf);
            put_u16(&mut out, key_at + 20, i as u16);
            put_u16(&mut out, key_at + 22, resource.reserved_rim);
            put_u32(&mut out, key_at + 24, data_at);
            put_u32(&mut out, key_at + 28, resource.data.len() as u32);

            let start = data_at as usize;
            out[start..start + resource.data.len()].copy_from_slice(&resource.data);
            data_at += resource.data.len() as u32;
        }

        out
    }

    fn write_erf(&self, ordered: &[&Resource]) -> Result<Vec<u8>> {
        let entries: Vec<_> = ordered
            .iter()
            .map(|resource| erf_v1::Resource {
                resref: resource.resref.as_str().into(),
                res_type: resource.res_type,
                reserved: resource.reserved_erf,
                data: &resource.data,
            })
            .collect();
        erf_v1::encode(
            *self.kind.tag(),
            self.build_stamp_override.unwrap_or_else(build_stamp),
            self.loc_string_strref,
            &self.loc_strings,
            &entries,
        )
    }

    /// Write the archive to disk.
    ///
    /// An unchanged archive saved to its own path is left alone, so opening an
    /// archive without editing it never rewrites the file.
    pub fn save(&mut self, path: Option<&str>) -> Result<()> {
        if !self.loaded {
            return Err(PatchError::erf(1, "Unable to save, no ERF file is open!"));
        }

        if path.is_none() && !self.dirty {
            return Ok(());
        }

        if let Some(target) = path {
            self.path = target.to_string();
        }

        if self.path.is_empty() {
            return Err(PatchError::erf(
                16,
                "Unable to save, no file name has been specified!",
            ));
        }

        let bytes = self.to_bytes()?;
        let target = self.path.clone();
        fsutil::write_file(&target, &bytes)
            .map_err(|e| PatchError::erf(15, format!("Unable to write archive {target}: {e}")))?;

        self.dirty = false;
        Ok(())
    }
}

fn validate_exact_resource_name(name: &str, max_char: char) -> Result<()> {
    if name.is_empty()
        || latin1::byte_len(name) > 16
        || name.starts_with(char::is_whitespace)
        || name.ends_with(|c: char| c == '.' || c.is_whitespace())
        || !name
            .chars()
            .all(|c| c <= max_char && !c.is_control() && !"<>:\"/\\|?*".contains(c))
    {
        return Err(PatchError::erf(
            2,
            format!("Invalid exact resource name: {name:?}"),
        ));
    }
    Ok(())
}

/// Years since 1900 and days since January 1, as the header records them.
fn build_stamp() -> (u32, u32) {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let days = seconds.div_euclid(86_400);
    let (year, day_of_year) = civil_from_days(days);

    ((year - 1900).max(0) as u32, day_of_year)
}

/// Convert days since the Unix epoch into a year and zero-based day of year.
fn civil_from_days(days: i64) -> (i64, u32) {
    // Shift to an era starting 0000-03-01 so leap years fall at the end.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let cumulative: [i64; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let mut day_of_year = cumulative[(m - 1) as usize] + d - 1;
    if leap && m > 2 {
        day_of_year += 1;
    }

    (year, day_of_year.max(0) as u32)
}

fn read_u32(bytes: &[u8], at: u32) -> Result<u32> {
    let at = at as usize;
    if at + 4 > bytes.len() {
        return Err(PatchError::erf(
            6,
            "Archive ends before its directory does.",
        ));
    }
    Ok(u32::from_le_bytes([
        bytes[at],
        bytes[at + 1],
        bytes[at + 2],
        bytes[at + 3],
    ]))
}

fn read_slice(bytes: &[u8], at: u32, len: u32) -> Result<&[u8]> {
    let start = at as usize;
    let end = start + len as usize;
    if end > bytes.len() {
        return Err(PatchError::erf(6, "Archive ends before its data does."));
    }
    Ok(&bytes[start..end])
}

fn put_u32(out: &mut [u8], at: usize, value: u32) {
    out[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u16(out: &mut [u8], at: usize, value: u16) {
    out[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

/// File extension for a resource type number, without the leading dot.
pub fn res_type_to_extension(res_type: u16) -> &'static str {
    crate::resource_type::archive_extension(res_type).unwrap_or("")
}

/// Resource type number for an extension, with or without the leading dot.
/// Returns `0xFFFF` for anything unrecognised.
pub fn extension_to_res_type(extension: &str) -> u16 {
    crate::resource_type::from_archive_extension(extension).unwrap_or(0xFFFF)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("odypatcher-erf-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn archive_with(kind: ArchiveKind) -> ErfFile {
        let mut archive = ErfFile::create("test.mod", kind);
        archive.resources.push(Resource {
            resref: "alpha".into(),
            res_type: extension_to_res_type("uti"),
            reserved_erf: 0,
            reserved_rim: 0,
            data: b"first payload".to_vec(),
        });
        archive.resources.push(Resource {
            resref: "beta".into(),
            res_type: extension_to_res_type("ncs"),
            reserved_erf: 0,
            reserved_rim: 0,
            data: b"second".to_vec(),
        });
        archive.dirty = true;
        archive
    }

    #[test]
    fn directory_and_editor_share_entries_for_every_kind() {
        for kind in [
            ArchiveKind::Erf,
            ArchiveKind::Mod,
            ArchiveKind::Sav,
            ArchiveKind::Hak,
            ArchiveKind::Rim,
        ] {
            let bytes = archive_with(kind).to_bytes().unwrap();
            let directory = ArchiveDirectory::parse(&bytes, "demo").unwrap();
            let parsed = ErfFile::parse(&bytes, "demo").unwrap();
            assert_eq!(directory.kind(), kind);
            assert_eq!(directory.entries().len(), parsed.count());
            for (entry, resource) in directory.entries().zip(parsed.resources()) {
                assert_eq!(latin1::decode_nul_terminated(entry.resref), resource.resref);
                assert_eq!(entry.res_type, resource.res_type);
                let payload = directory.payload(entry).unwrap();
                assert_eq!(payload, resource.data);
                assert_eq!(payload.as_ptr(), bytes[entry.offset as usize..].as_ptr());
            }
        }
    }

    #[test]
    fn exact_capsule_names_with_spaces_keep_distinct_directory_identities() {
        let resource = |name: &str, data: u8| Resource {
            resref: name.to_owned(),
            res_type: extension_to_res_type("tpc"),
            reserved_erf: 0,
            reserved_rim: 0,
            data: vec![data],
        };

        for kind in [ArchiveKind::Erf, ArchiveKind::Rim] {
            let mut archive = ErfFile::create("original", kind);
            archive
                .upsert_exact_resource(resource("tech01 copy", 1))
                .unwrap();
            archive.upsert_resource(resource("tech01copy", 2)).unwrap();
            archive
                .upsert_exact_resource(resource("TECH01 COPY", 3))
                .unwrap();
            assert!(archive
                .upsert_exact_resource(resource("../foreign", 4))
                .is_err());

            let bytes = archive.to_bytes().unwrap();
            let directory = ArchiveDirectory::parse(&bytes, "original").unwrap();
            let entries: Vec<_> = directory
                .entries()
                .map(|entry| {
                    (
                        latin1::decode_nul_terminated(entry.resref),
                        directory.payload(entry).unwrap()[0],
                    )
                })
                .collect();
            assert_eq!(
                entries,
                [("TECH01 COPY".into(), 3), ("tech01copy".into(), 2)]
            );

            let tpc = extension_to_res_type("tpc");
            let legacy = ErfFile::parse(&bytes, "original").unwrap();
            assert!(legacy.resource_data("tech01 copy", tpc).is_err());

            let mut archive = ErfFile::parse_preserving_names(&bytes, "original").unwrap();
            assert_eq!(archive.resource_data("tech01 copy", tpc).unwrap(), &[3]);
            assert_eq!(archive.resource_data("tech01copy", tpc).unwrap(), &[2]);
            assert!(archive.replace_resource_data("tech01 copy", tpc, &[4]));
            assert!(!archive.replace_resource_data("missing", tpc, &[5]));
            let bytes = archive.to_bytes().unwrap();
            let reread = ErfFile::parse_preserving_names(&bytes, "original").unwrap();
            assert_eq!(reread.resource_data("tech01 copy", tpc).unwrap(), &[4]);
            assert_eq!(reread.resource_data("tech01copy", tpc).unwrap(), &[2]);
        }
    }

    #[test]
    fn ordered_reconstruction_keeps_every_directory_entry() {
        for kind in [ArchiveKind::Erf, ArchiveKind::Rim] {
            let res_type = extension_to_res_type("uti");
            let names = ["zulu", "Copy", "copy", "Copy", "alpha"];
            let resources = names
                .into_iter()
                .enumerate()
                .map(|(index, name)| Resource {
                    resref: name.into(),
                    res_type,
                    reserved_erf: index as u16,
                    reserved_rim: if kind.is_rim() { 50 + index as u16 } else { 0 },
                    data: vec![index as u8],
                })
                .collect();
            let mut archive = ErfFile::from_ordered_resources("original", kind, resources).unwrap();
            let bytes = archive.to_bytes().unwrap();
            let directory = ArchiveDirectory::parse(&bytes, "original").unwrap();
            assert_eq!(directory.entries().len(), names.len());
            for (index, (entry, name)) in directory.entries().zip(names).enumerate() {
                assert_eq!(latin1::decode_nul_terminated(entry.resref), name);
                assert_eq!(entry.res_type, res_type);
                assert_eq!(entry.reserved_erf, index as u16);
                assert_eq!(
                    entry.reserved_rim,
                    if kind.is_rim() { 50 + index as u16 } else { 0 }
                );
                assert_eq!(directory.payload(entry).unwrap(), &[index as u8]);
            }
            let archive = ErfFile::parse_preserving_names(&bytes, "original").unwrap();
            assert_eq!(archive.resource_data("copy", res_type).unwrap(), &[1]);
        }
    }

    #[test]
    fn ordered_reconstruction_preserves_raw_build_stamp() {
        let stamp = (0xf123_4567, 0xffff_ffff);
        for kind in [
            ArchiveKind::Erf,
            ArchiveKind::Mod,
            ArchiveKind::Hak,
            ArchiveKind::Sav,
        ] {
            let mut resources = archive_with(kind).resources;
            resources.reverse();
            let mut original =
                ErfFile::from_ordered_resources("original", kind, resources).unwrap();
            original.loc_string_strref = 42;
            original.loc_strings.push(LocString {
                language_id: 0,
                text: "Example".into(),
            });
            let mut bytes = original.to_bytes().unwrap();
            put_u32(&mut bytes, 32, stamp.0);
            put_u32(&mut bytes, 36, stamp.1);

            let parsed = ErfFile::parse_preserving_names(&bytes, "original").unwrap();
            assert_eq!(parsed.build_stamp(), Some(stamp));
            let mut rebuilt = ErfFile::from_ordered_resources_with_build_stamp(
                "rebuilt",
                kind,
                parsed.resources,
                stamp,
            )
            .unwrap();
            rebuilt.loc_string_strref = parsed.loc_string_strref;
            rebuilt.loc_strings = parsed.loc_strings;

            assert_eq!(rebuilt.build_stamp(), Some(stamp));
            let rebuilt = rebuilt.to_bytes().unwrap();
            assert_eq!(read_u32(&rebuilt, 32).unwrap(), stamp.0);
            assert_eq!(read_u32(&rebuilt, 36).unwrap(), stamp.1);
            assert_eq!(rebuilt, bytes);
        }
    }

    #[test]
    fn ordinary_writes_use_current_date_even_with_a_parsed_stamp() {
        let stamp = (0xffff_ffff, 0xffff_ffff);
        let mut bytes = archive_with(ArchiveKind::Mod).to_bytes().unwrap();
        put_u32(&mut bytes, 32, stamp.0);
        put_u32(&mut bytes, 36, stamp.1);
        let mut parsed = ErfFile::parse(&bytes, "original").unwrap();
        assert_eq!(parsed.build_stamp(), Some(stamp));
        let mut unstamped =
            ErfFile::from_ordered_resources("rebuilt", ArchiveKind::Mod, parsed.resources.clone())
                .unwrap();
        assert_eq!(unstamped.build_stamp(), None);

        for archive in [&mut parsed, &mut unstamped] {
            let before = build_stamp();
            let written = archive.to_bytes().unwrap();
            let after = build_stamp();
            let stored = (
                read_u32(&written, 32).unwrap(),
                read_u32(&written, 36).unwrap(),
            );
            assert_ne!(stored, stamp);
            assert!(stored == before || stored == after);
        }
    }

    #[test]
    fn rim_does_not_support_a_build_stamp() {
        let mut original = archive_with(ArchiveKind::Rim);
        assert_eq!(original.build_stamp(), None);
        let bytes = original.to_bytes().unwrap();
        let parsed = ErfFile::parse_preserving_names(&bytes, "original").unwrap();
        assert_eq!(parsed.build_stamp(), None);
        assert!(ErfFile::from_ordered_resources_with_build_stamp(
            "rebuilt",
            ArchiveKind::Rim,
            parsed.resources,
            (1, 2),
        )
        .is_err());
    }

    #[test]
    fn ordered_reconstruction_preserves_latin1_resrefs_at_wire_width() {
        let resource = |name: String| Resource {
            resref: name,
            res_type: extension_to_res_type("uti"),
            reserved_erf: 0,
            reserved_rim: 0,
            data: vec![5],
        };
        let short_name = "señor";
        let full_name = "é".repeat(16);
        let mut ordinary = ErfFile::create("original", ArchiveKind::Erf);
        assert!(ordinary
            .upsert_exact_resource(resource(short_name.into()))
            .is_err());
        for kind in [ArchiveKind::Mod, ArchiveKind::Rim] {
            let resources = vec![resource(short_name.into()), resource(full_name.clone())];
            let mut archive = ErfFile::from_ordered_resources("original", kind, resources).unwrap();
            let bytes = archive.to_bytes().unwrap();
            let directory = ArchiveDirectory::parse(&bytes, "original").unwrap();
            let entries: Vec<_> = directory.entries().collect();
            assert_eq!(entries.len(), 2);
            let mut short_wire = [0; 16];
            short_wire[..5].copy_from_slice(b"se\xf1or");
            assert_eq!(entries[0].resref, &short_wire);
            assert_eq!(entries[1].resref, &[0xe9; 16]);
            let parsed = ErfFile::parse_preserving_names(&bytes, "original").unwrap();
            assert_eq!(parsed.resources()[0].resref, short_name);
            assert_eq!(parsed.resources()[1].resref, full_name);
            assert_eq!(
                parsed
                    .resource_data(short_name, extension_to_res_type("uti"))
                    .unwrap(),
                &[5]
            );
        }
    }

    #[test]
    fn ordered_reconstruction_rejects_invalid_exact_names() {
        let overlong = "é".repeat(17);
        for name in [
            "../foreign",
            r"folder\señor",
            "señor:stream",
            "métro.",
            "señor\u{a0}",
            "s\u{85}or",
            "s\0or",
            "señor\u{100}",
            &overlong,
        ] {
            let resource = Resource {
                resref: name.into(),
                res_type: extension_to_res_type("uti"),
                reserved_erf: 0,
                reserved_rim: 0,
                data: Vec::new(),
            };
            assert!(
                ErfFile::from_ordered_resources("original", ArchiveKind::Erf, vec![resource])
                    .is_err(),
                "accepted invalid ResRef {name:?}"
            );
        }
    }

    #[test]
    fn directory_can_be_read_without_loading_missing_payload() {
        let bytes = archive_with(ArchiveKind::Mod).to_bytes().unwrap();
        let original = ArchiveDirectory::parse(&bytes, "demo").unwrap();
        let offset = original.entries().next().unwrap().offset as usize;
        let directory = ArchiveDirectory::parse(&bytes[..offset], "demo").unwrap();
        assert_eq!(directory.entries().len(), 2);
        let first = directory.entries().next().unwrap();
        assert!(directory.payload(first).is_err());
        assert!(ErfFile::parse(&bytes[..offset], "demo").is_err());
    }

    #[test]
    fn extension_mapping_is_reversible() {
        assert_eq!(extension_to_res_type(".uti"), 0x07E9);
        assert_eq!(extension_to_res_type("UTI"), 0x07E9);
        assert_eq!(res_type_to_extension(0x07E9), "uti");
        assert_eq!(extension_to_res_type(".unknown"), 0xFFFF);
        assert_eq!(res_type_to_extension(0xFFFF), "");
    }

    #[test]
    fn erf_round_trips_through_bytes() {
        let mut original = archive_with(ArchiveKind::Mod);
        let bytes = original.to_bytes().unwrap();
        let reloaded = ErfFile::parse(&bytes, "test.mod").unwrap();

        assert_eq!(reloaded.kind, ArchiveKind::Mod);
        assert_eq!(reloaded.count(), 2);
        assert_eq!(
            reloaded
                .resource_data("alpha", extension_to_res_type("uti"))
                .unwrap(),
            b"first payload"
        );
        assert_eq!(
            reloaded
                .resource_data("beta", extension_to_res_type("ncs"))
                .unwrap(),
            b"second"
        );
    }

    #[test]
    fn rim_round_trips_through_bytes() {
        let mut original = archive_with(ArchiveKind::Rim);
        let bytes = original.to_bytes().unwrap();
        let reloaded = ErfFile::parse(&bytes, "test.rim").unwrap();

        assert_eq!(reloaded.kind, ArchiveKind::Rim);
        assert_eq!(reloaded.count(), 2);
        assert_eq!(
            reloaded
                .resource_data("alpha", extension_to_res_type("uti"))
                .unwrap(),
            b"first payload"
        );
    }

    #[test]
    fn headers_use_the_documented_offsets() {
        let erf = archive_with(ArchiveKind::Erf).to_bytes().unwrap();
        assert_eq!(&erf[0..4], b"ERF ");
        assert_eq!(&erf[4..8], b"V1.0");
        assert_eq!(u32::from_le_bytes(erf[20..24].try_into().unwrap()), 160);

        let rim = archive_with(ArchiveKind::Rim).to_bytes().unwrap();
        assert_eq!(&rim[0..4], b"RIM ");
        assert_eq!(u32::from_le_bytes(rim[16..20].try_into().unwrap()), 120);
    }

    #[test]
    fn saving_twice_produces_the_same_directory() {
        let mut archive = archive_with(ArchiveKind::Mod);
        let first = archive.to_bytes().unwrap();

        let mut reloaded = ErfFile::parse(&first, "test.mod").unwrap();
        reloaded.dirty = true;
        let second = reloaded.to_bytes().unwrap();

        // Build stamps differ by design; the directory and payloads must not.
        assert_eq!(first.len(), second.len());
        assert_eq!(first[44..], second[44..]);
    }

    #[test]
    fn description_strings_survive() {
        let mut archive = archive_with(ArchiveKind::Mod);
        archive.loc_strings.push(LocString {
            language_id: 0,
            text: "A test module".into(),
        });

        let bytes = archive.to_bytes().unwrap();
        let reloaded = ErfFile::parse(&bytes, "test.mod").unwrap();

        assert_eq!(reloaded.loc_strings.len(), 1);
        assert_eq!(reloaded.loc_strings[0].text, "A test module");
        assert_eq!(reloaded.loc_strings[0].language_id, 0);
    }

    #[test]
    fn queued_files_are_added_on_save() {
        let dir = temp_dir("add");
        let source = format!("{}\\gamma.ncs", dir.to_string_lossy());
        fsutil::write_file(&source, b"compiled").unwrap();

        let mut archive = archive_with(ArchiveKind::Mod);
        archive.add_resource(&source, false, "").unwrap();
        assert_eq!(archive.pending_count(), 1);

        let bytes = archive.to_bytes().unwrap();
        let reloaded = ErfFile::parse(&bytes, "test.mod").unwrap();

        assert_eq!(reloaded.count(), 3);
        assert_eq!(
            reloaded
                .resource_data("gamma", extension_to_res_type("ncs"))
                .unwrap(),
            b"compiled"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_queued_file_can_be_renamed() {
        let dir = temp_dir("rename");
        let source = format!("{}\\source.ncs", dir.to_string_lossy());
        fsutil::write_file(&source, b"payload").unwrap();

        let mut archive = archive_with(ArchiveKind::Mod);
        archive.add_resource(&source, false, "renamed.ncs").unwrap();

        let bytes = archive.to_bytes().unwrap();
        let reloaded = ErfFile::parse(&bytes, "test.mod").unwrap();
        assert!(reloaded
            .resource_data("renamed", extension_to_res_type("ncs"))
            .is_ok());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn adding_an_existing_name_needs_replace() {
        let dir = temp_dir("replace");
        let source = format!("{}\\alpha.uti", dir.to_string_lossy());
        fsutil::write_file(&source, b"new content").unwrap();

        let mut archive = archive_with(ArchiveKind::Mod);
        assert_eq!(
            archive.add_resource(&source, false, "").unwrap_err().code(),
            10
        );

        archive.add_resource(&source, true, "").unwrap();
        let bytes = archive.to_bytes().unwrap();
        let reloaded = ErfFile::parse(&bytes, "test.mod").unwrap();

        assert_eq!(reloaded.count(), 2);
        assert_eq!(
            reloaded
                .resource_data("alpha", extension_to_res_type("uti"))
                .unwrap(),
            b"new content"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unsupported_extensions_are_refused() {
        let mut archive = archive_with(ArchiveKind::Mod);
        let err = archive.add_resource("thing.zzz", false, "").unwrap_err();
        assert_eq!(err.code(), 9);
    }

    #[test]
    fn existence_checks_can_ignore_queued_files() {
        let dir = temp_dir("exists");
        let source = format!("{}\\gamma.ncs", dir.to_string_lossy());
        fsutil::write_file(&source, b"x").unwrap();

        let mut archive = archive_with(ArchiveKind::Mod);
        archive.add_resource(&source, false, "").unwrap();

        assert!(!archive.resource_exists("gamma.ncs", false).unwrap());
        assert!(archive.resource_exists("gamma.ncs", true).unwrap());
        assert!(archive.resource_exists("alpha.uti", false).unwrap());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn deleting_removes_a_stored_resource() {
        let mut archive = archive_with(ArchiveKind::Mod);
        archive
            .delete_resource("alpha", extension_to_res_type("uti"))
            .unwrap();
        assert_eq!(archive.count(), 1);
        assert_eq!(
            archive
                .delete_resource("missing", extension_to_res_type("uti"))
                .unwrap_err()
                .code(),
            8
        );
    }

    #[test]
    fn unchanged_archives_are_not_rewritten() {
        let dir = temp_dir("clean");
        let path = format!("{}\\clean.mod", dir.to_string_lossy());

        let mut archive = archive_with(ArchiveKind::Mod);
        archive.save(Some(&path)).unwrap();

        let before = fs::metadata(fsutil::native_path(&path)).unwrap().len();
        let mut reopened = ErfFile::load(&path).unwrap();
        reopened.save(None).unwrap();
        let after = fs::metadata(fsutil::native_path(&path)).unwrap().len();

        assert_eq!(before, after);
        assert!(!reopened.is_dirty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn archive_detection_checks_the_header() {
        let dir = temp_dir("detect");
        let good = format!("{}\\good.mod", dir.to_string_lossy());
        let bad = format!("{}\\bad.txt", dir.to_string_lossy());

        let bytes = archive_with(ArchiveKind::Mod).to_bytes().unwrap();
        fsutil::write_file(&good, &bytes).unwrap();
        fsutil::write_file(&bad, b"not an archive at all").unwrap();

        assert!(ErfFile::is_valid_archive(&good));
        assert!(!ErfFile::is_valid_archive(&bad));
        assert!(!ErfFile::is_valid_archive("/no/such/file.mod"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resource_names_are_filtered_to_the_allowed_characters() {
        let dir = temp_dir("filter");
        let source = format!("{}\\odd.ncs", dir.to_string_lossy());
        fsutil::write_file(&source, b"x").unwrap();

        let mut archive = ErfFile::create("test.mod", ArchiveKind::Mod);
        archive
            .add_resource(&source, false, "my file!.ncs")
            .unwrap();

        let bytes = archive.to_bytes().unwrap();
        let reloaded = ErfFile::parse(&bytes, "test.mod").unwrap();
        // The space goes, the bang stays. Delphi's StringToResRef drops `!`,
        // but real script resrefs carry it (`k_pkor_!knexcav`) and stripping
        // it would leave the resource unfindable. See `text::string_to_resref`.
        assert!(reloaded
            .resource_data("myfile!", extension_to_res_type("ncs"))
            .is_ok());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_stamp_is_plausible() {
        let (year, day) = build_stamp();
        // Years since 1900, so anything current is well past 100.
        assert!(year > 100, "unexpected year offset {year}");
        assert!(day < 366, "unexpected day of year {day}");
    }

    #[test]
    fn day_of_year_handles_leap_years() {
        // 2024-03-01 is day 60 in a leap year (January 1 is day 0).
        let days = 19_783; // 2024-03-01
        let (year, doy) = civil_from_days(days);
        assert_eq!(year, 2024);
        assert_eq!(doy, 60);
    }
}
