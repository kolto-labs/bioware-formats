//! Source-layout serialization for GFF V3.x documents.

use std::ops::Range;

use super::{
    encode_complex, read_u32, FieldValue, GffFile, GffParseOptions, GffStruct, Header, PatchError,
    Result, FIELD_ENTRY_SIZE, HEADER_SIZE, LABEL_ENTRY_SIZE, STRUCT_ENTRY_SIZE,
};

/// Select how a source-backed GFF is serialized.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GffWriteMode {
    /// Keep the original layout. Reject edits that cannot fit it safely.
    Preserve,
    /// Rebuild the section tables from the current tree, allowing structural edits.
    #[default]
    Rebuild,
}

/// An editable GFF and the original bytes from which it was read.
///
/// The source reader retains repeated field labels in order. Path lookups still
/// find the first matching label. Use the ordered field slices to address a
/// later occurrence. [`GffFile::parse`] keeps the historical first-label policy.
#[derive(Debug)]
pub struct GffDocument<'a> {
    source: &'a [u8],
    options: GffParseOptions,
    file: GffFile,
}

impl<'a> GffDocument<'a> {
    /// Parse a strict V3.2 document and retain its original layout.
    pub fn parse(source: &'a [u8], path: &str) -> Result<Self> {
        Self::parse_with(source, path, GffParseOptions::default())
    }

    /// Parse a source-backed document with the specified version and type options.
    pub fn parse_with(source: &'a [u8], path: &str, options: GffParseOptions) -> Result<Self> {
        Header::read(source)?.validate_source_layout(source.len())?;
        let file = GffFile::parse_internal(source, path, options, &mut Some(Vec::new()))?;
        Ok(Self {
            source,
            options,
            file,
        })
    }

    /// The decoded document, with field and list order retained.
    pub fn file(&self) -> &GffFile {
        &self.file
    }

    /// Edit the decoded document. The serialization mode determines which edits can be written.
    pub fn file_mut(&mut self) -> &mut GffFile {
        &mut self.file
    }

    /// Rebuild section tables from the decoded tree.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        self.to_bytes_with(GffWriteMode::default())
    }

    /// Serialize with a deliberate choice between preserving and rebuilding the layout.
    ///
    /// Preserve mode keeps gaps, trailing bytes, and narrow inline padding.
    /// It accepts same-type, same-width data edits. Changes to the tree shape,
    /// labels or header require rebuilding. Conflicting writes to shared bytes
    /// are rejected.
    pub fn to_bytes_with(&self, mode: GffWriteMode) -> Result<Vec<u8>> {
        match mode {
            GffWriteMode::Preserve => self.preserve(),
            GffWriteMode::Rebuild => {
                check_rebuild(&self.file.root)?;
                self.file.to_bytes()
            }
        }
    }

    fn preserve(&self) -> Result<Vec<u8>> {
        let mut offsets = Some(Vec::new());
        let original =
            GffFile::parse_internal(self.source, self.file.path(), self.options, &mut offsets)?;
        if original.file_type != self.file.file_type
            || original.file_version != self.file.file_version
        {
            return Err(layout_error("the file header changed"));
        }

        let header = Header::read(self.source)?;
        let fields = section(header.field_offset, header.field_count, FIELD_ENTRY_SIZE)?;
        let data = section(header.field_data_offset, header.field_data_count, 1)?;
        let mut patches = LayoutEdits {
            source: self.source,
            fields,
            data,
            offsets: offsets
                .expect("source field collection was enabled")
                .into_iter(),
            values: Vec::new(),
        };
        patches.structure(&original.root, &self.file.root)?;
        patches.apply()
    }
}

// Public fields can be changed directly, bypassing setters that maintain their
// wire lengths. Check those values before the existing writer allocates tables.
fn check_rebuild(root: &GffStruct) -> Result<()> {
    for field in root.fields() {
        match &field.value {
            FieldValue::Struct(child) => check_rebuild(child)?,
            FieldValue::List(children) => {
                for child in children {
                    check_rebuild(child)?;
                }
            }
            value => {
                check_text_value(value)?;
                match value {
                    FieldValue::ExoLocString(loc)
                        if (loc.byte_size as usize).checked_add(4) != Some(value_width(value)?) =>
                    {
                        return Err(PatchError::gff(
                            5,
                            "Localized string has a stale byte size.",
                        ));
                    }
                    FieldValue::StrRef { byte_size, .. } if *byte_size != 4 => {
                        return Err(PatchError::gff(5, "StrRef byte size must be 4."));
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

struct LayoutEdits<'a> {
    source: &'a [u8],
    fields: Range<usize>,
    data: Range<usize>,
    offsets: std::vec::IntoIter<u32>,
    values: Vec<(Range<usize>, Vec<u8>)>,
}

impl LayoutEdits<'_> {
    fn structure(&mut self, original: &GffStruct, current: &GffStruct) -> Result<()> {
        if original.type_id != current.type_id || original.len() != current.len() {
            return Err(layout_error("a structure type or field count changed"));
        }
        for (old, new) in original.fields().iter().zip(current.fields()) {
            let at = self
                .offsets
                .next()
                .expect("one source entry per decoded field");
            if old.label_raw() != new.label_raw() || old.type_code() != new.type_code() {
                return Err(layout_error("a field label, order or type changed"));
            }

            match (&old.value, &new.value) {
                (FieldValue::Struct(old), FieldValue::Struct(new)) => self.structure(old, new)?,
                (FieldValue::List(old), FieldValue::List(new)) => {
                    if old.len() != new.len() {
                        return Err(layout_error("a list length changed"));
                    }
                    for (old, new) in old.iter().zip(new) {
                        self.structure(old, new)?;
                    }
                }
                (old, new) => self.value(at, old, new)?,
            }
        }
        Ok(())
    }

    fn value(&mut self, at: u32, original: &FieldValue, current: &FieldValue) -> Result<()> {
        let field = section(at, 1, FIELD_ENTRY_SIZE)?;
        if !contains(&self.fields, &field) {
            return Err(layout_error("a field points outside its table"));
        }

        let bytes = value_bytes(current)?;
        let len = u32::try_from(bytes.len()).map_err(|_| layout_error("a field is too large"))?;
        if bytes.len() != value_width(original)? {
            return Err(layout_error("an encoded field width changed"));
        }
        let payload = at + 8;
        let range = if current.is_complex() {
            let relative = read_u32(self.source, payload)? as usize;
            let start = self
                .data
                .start
                .checked_add(relative)
                .and_then(|start| u32::try_from(start).ok())
                .ok_or_else(|| layout_error("a field data offset overflowed"))?;
            let span = section(start, len, 1)?;
            if !contains(&self.data, &span) {
                return Err(layout_error(
                    "a value points outside the field data section",
                ));
            }
            span
        } else {
            section(payload, len, 1)?
        };
        self.values.push((range, bytes));
        Ok(())
    }

    fn apply(self) -> Result<Vec<u8>> {
        let mut output = self.source.to_vec();
        for (range, value) in &self.values {
            if self.source[range.clone()] != **value {
                output[range.clone()].copy_from_slice(value);
            }
        }
        // Shared field entries and shared/overlapping data are legal to read.
        // The output must still satisfy every decoded occurrence of each value.
        if self
            .values
            .iter()
            .any(|(range, value)| output[range.clone()] != **value)
        {
            return Err(layout_error(
                "an edit conflicts with another field sharing its bytes",
            ));
        }
        Ok(output)
    }
}

fn contains(section: &Range<usize>, item: &Range<usize>) -> bool {
    item.start >= section.start && item.end <= section.end
}

fn section(offset: u32, count: u32, width: u32) -> Result<Range<usize>> {
    let end = super::wire_address(offset, 0, count, width)?;
    Ok(offset as usize..end as usize)
}

impl Header {
    fn validate_source_layout(self, source_len: usize) -> Result<()> {
        let mut ranges = [
            section(self.struct_offset, self.struct_count, STRUCT_ENTRY_SIZE)?,
            section(self.field_offset, self.field_count, FIELD_ENTRY_SIZE)?,
            section(self.label_offset, self.label_count, LABEL_ENTRY_SIZE)?,
            section(self.field_data_offset, self.field_data_count, 1)?,
            section(self.field_index_offset, self.field_index_count, 1)?,
            section(self.list_index_offset, self.list_index_count, 1)?,
        ];
        ranges.sort_unstable_by_key(|range| range.start);
        let mut end = HEADER_SIZE as usize;
        for range in ranges.into_iter().filter(|range| !range.is_empty()) {
            if range.start < end || range.end > source_len {
                return Err(layout_error(
                    "source sections overlap or extend outside the input",
                ));
            }
            end = range.end;
        }
        Ok(())
    }
}

fn value_width(value: &FieldValue) -> Result<usize> {
    match value {
        FieldValue::StrRef { .. } => Ok(8),
        FieldValue::ExoLocString(loc) => loc.substrings.iter().try_fold(12usize, |size, sub| {
            size.checked_add(8)
                .and_then(|size| size.checked_add(super::latin1::byte_len(&sub.text)))
                .ok_or_else(|| layout_error("localized string size overflowed"))
        }),
        other => Ok(other.data_size() as usize),
    }
}

fn check_text_value(value: &FieldValue) -> Result<()> {
    fn check_text(text: &str) -> Result<()> {
        if text.chars().any(|ch| ch > '\u{ff}') {
            return Err(PatchError::gff(
                5,
                "GFF text falls outside the lossless Latin-1 mapping.",
            ));
        }
        Ok(())
    }

    match value {
        FieldValue::ResRef(text) => {
            check_text(text)?;
            if super::latin1::byte_len(text) > 16 {
                return Err(PatchError::gff(8, "GFF ResRef exceeds 16 bytes."));
            }
        }
        FieldValue::ExoString(text) => check_text(text)?,
        FieldValue::ExoLocString(loc) => {
            for sub in &loc.substrings {
                check_text(&sub.text)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn value_bytes(value: &FieldValue) -> Result<Vec<u8>> {
    check_text_value(value)?;
    let bytes = match value {
        FieldValue::Byte(v) | FieldValue::Char(v) => vec![*v],
        FieldValue::Word(v) => v.to_le_bytes().to_vec(),
        FieldValue::Short(v) => v.to_le_bytes().to_vec(),
        FieldValue::Dword(v) => v.to_le_bytes().to_vec(),
        FieldValue::Int(v) => v.to_le_bytes().to_vec(),
        FieldValue::Float(v) => v.to_bits().to_le_bytes().to_vec(),
        other => {
            let mut out = vec![0; value_width(other)?];
            encode_complex(&mut out, other)?;
            out
        }
    };
    Ok(bytes)
}

fn layout_error(reason: &str) -> PatchError {
    PatchError::gff(5, format!("Cannot preserve GFF source layout: {reason}."))
}
