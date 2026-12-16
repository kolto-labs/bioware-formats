//! Odyssey global variable tables (`GLOBALVARS.res` in a KotOR save).
//!
//! The catalogues name slots in four separate value arrays. Retail games pack
//! booleans most-significant-bit first and store locations as six little-endian
//! floats. Location and boolean arrays can contain unused bytes after the
//! named slots. In-place edits preserve those bytes and the rest of the GFF.

use std::mem::size_of;

use crate::error::{PatchError, Result};
use crate::gff::{FieldValue, GffFile, GffStruct};

const LOCATION_BYTES: usize = 6 * size_of::<f32>();

/// A named global variable's value.
#[derive(Debug, Clone, PartialEq)]
pub enum GlobalValue {
    Boolean(bool),
    Number(u8),
    Location {
        position: [f32; 3],
        orientation: [f32; 3],
    },
    String(String),
}

#[derive(Clone, Copy)]
enum Catalogue {
    Boolean,
    Number,
    Location,
    String,
}

impl Catalogue {
    fn fields(self) -> (&'static str, &'static str) {
        match self {
            Self::Boolean => ("CatBoolean", "ValBoolean"),
            Self::Number => ("CatNumber", "ValNumber"),
            Self::Location => ("CatLocation", "ValLocation"),
            Self::String => ("CatString", "ValString"),
        }
    }

    fn items(self, file: &GffFile) -> Result<&[GffStruct]> {
        let (names, _) = self.fields();
        match file.root.field(names).map(|field| &field.value) {
            Some(FieldValue::List(items)) => Ok(items),
            None => Ok(&[]),
            _ => Err(invalid(format!("{names} must be a GFF list"))),
        }
    }

    fn read(self, field: &FieldValue, index: usize) -> Option<GlobalValue> {
        match (self, field) {
            (Self::Boolean, FieldValue::Void(bytes)) => bytes
                .get(index / 8)
                .map(|byte| GlobalValue::Boolean(byte & mask(index) != 0)),
            (Self::Number, FieldValue::Void(bytes)) => {
                bytes.get(index).copied().map(GlobalValue::Number)
            }
            (Self::Location, FieldValue::Void(bytes)) => {
                let offset = index.checked_mul(LOCATION_BYTES)?;
                let raw: &[u8; LOCATION_BYTES] = bytes.get(offset..)?.first_chunk()?;
                let components: [f32; 6] = std::array::from_fn(|i| {
                    let offset = i * size_of::<f32>();
                    f32::from_le_bytes([
                        raw[offset],
                        raw[offset + 1],
                        raw[offset + 2],
                        raw[offset + 3],
                    ])
                });
                let [x, y, z, ox, oy, oz] = components;
                Some(GlobalValue::Location {
                    position: [x, y, z],
                    orientation: [ox, oy, oz],
                })
            }
            (Self::String, FieldValue::List(items)) => {
                match &items.get(index)?.field("String")?.value {
                    FieldValue::ExoString(value) => Some(GlobalValue::String(value.clone())),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

/// Read named global variables in catalogue order.
pub fn read_globals(file: &GffFile) -> Result<Vec<(&str, GlobalValue)>> {
    check_signature(file)?;
    let mut globals = Vec::new();
    for kind in [
        Catalogue::Boolean,
        Catalogue::Number,
        Catalogue::Location,
        Catalogue::String,
    ] {
        let (catalogue, values) = kind.fields();
        let items = kind.items(file)?;
        if items.is_empty() {
            continue;
        }
        let field = file
            .root
            .field(values)
            .ok_or_else(|| invalid(format!("{values} is missing")))?;
        for (index, item) in items.iter().enumerate() {
            let name = slot_name(item, catalogue, index)?;
            let value = kind.read(&field.value, index).ok_or_else(|| {
                invalid(format!("invalid or missing {values}[{index}] for {name}"))
            })?;
            globals.push((name, value));
        }
    }
    Ok(globals)
}

/// Replace one existing value. The value variant selects the catalogue.
///
/// A name matches case-insensitively, as it does in the game. A duplicate
/// matching name within that catalogue is an error.
pub fn set_global(file: &mut GffFile, name: &str, value: GlobalValue) -> Result<()> {
    check_signature(file)?;
    let kind = match &value {
        GlobalValue::Boolean(_) => Catalogue::Boolean,
        GlobalValue::Number(_) => Catalogue::Number,
        GlobalValue::Location { .. } => Catalogue::Location,
        GlobalValue::String(_) => Catalogue::String,
    };
    let (catalogue, values) = kind.fields();
    let mut slot = None;
    for (index, item) in kind.items(file)?.iter().enumerate() {
        if slot_name(item, catalogue, index)?.eq_ignore_ascii_case(name)
            && slot.replace(index).is_some()
        {
            return Err(invalid(format!("duplicate {catalogue} variable {name}")));
        }
    }
    let index = slot.ok_or_else(|| invalid(format!("no {catalogue} variable named {name}")))?;
    let bad_slot = || invalid(format!("invalid or missing {values}[{index}] for {name}"));
    let field = file.root.field_mut(values).ok_or_else(bad_slot)?;
    match (value, &mut field.value) {
        (GlobalValue::Boolean(value), FieldValue::Void(bytes)) => {
            let byte = bytes.get_mut(index / 8).ok_or_else(bad_slot)?;
            let mask = mask(index);
            *byte = (*byte & !mask) | if value { mask } else { 0 };
        }
        (GlobalValue::Number(value), FieldValue::Void(bytes)) => {
            *bytes.get_mut(index).ok_or_else(bad_slot)? = value;
        }
        (
            GlobalValue::Location {
                position,
                orientation,
            },
            FieldValue::Void(bytes),
        ) => {
            let offset = index.checked_mul(LOCATION_BYTES).ok_or_else(bad_slot)?;
            let raw = bytes
                .get_mut(offset..)
                .and_then(|tail| tail.get_mut(..LOCATION_BYTES))
                .ok_or_else(bad_slot)?;
            let components = position.into_iter().chain(orientation);
            for (bytes, value) in raw.chunks_exact_mut(size_of::<f32>()).zip(components) {
                bytes.copy_from_slice(&value.to_le_bytes());
            }
        }
        (GlobalValue::String(value), FieldValue::List(items)) => {
            if value.chars().any(|c| c == '\0' || u32::from(c) > 0xff) {
                return Err(invalid(
                    "global string cannot be encoded in the GFF character set",
                ));
            }
            let field = items
                .get_mut(index)
                .and_then(|item| item.field_mut("String"))
                .ok_or_else(bad_slot)?;
            let FieldValue::ExoString(existing) = &mut field.value else {
                return Err(bad_slot());
            };
            *existing = value;
        }
        _ => return Err(bad_slot()),
    }
    Ok(())
}

fn check_signature(file: &GffFile) -> Result<()> {
    if file.file_type == *b"GVT " {
        Ok(())
    } else {
        Err(invalid("expected a GVT global variable table"))
    }
}

fn slot_name<'a>(item: &'a GffStruct, catalogue: &str, index: usize) -> Result<&'a str> {
    match item.field("Name").map(|field| &field.value) {
        Some(FieldValue::ExoString(name)) if !name.is_empty() => Ok(name),
        _ => Err(invalid(format!("{catalogue}[{index}] is missing a name"))),
    }
}

fn mask(index: usize) -> u8 {
    0x80 >> (index % 8)
}

fn invalid(message: impl Into<String>) -> PatchError {
    PatchError::general(1, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gff::GffField;

    fn names(names: &[&str]) -> FieldValue {
        FieldValue::List(
            names
                .iter()
                .map(|name| {
                    let mut field = GffStruct::new();
                    field.add_field(GffField::new("Name", FieldValue::ExoString((*name).into())));
                    field
                })
                .collect(),
        )
    }

    #[test]
    fn native_catalogue_edits_preserve_neighboring_bits_and_location_slots() {
        let mut table = GffFile::new_file("GVT ", "globalvars.res");
        table.root.add_field(GffField::new(
            "CatBoolean",
            names(&[
                "FIRST", "SECOND", "THIRD", "FOURTH", "FIFTH", "SIXTH", "SEVENTH", "EIGHTH",
                "NINTH",
            ]),
        ));
        table.root.add_field(GffField::new(
            "ValBoolean",
            FieldValue::Void(vec![0x81, 0x80]),
        ));
        table
            .root
            .add_field(GffField::new("CatLocation", names(&["ORIGIN", "TARGET"])));
        let mut locations = vec![0; 2400];
        locations[48..].fill(0xa5);
        table
            .root
            .add_field(GffField::new("ValLocation", FieldValue::Void(locations)));

        let globals = read_globals(&table).unwrap();
        assert_eq!(globals[0], ("FIRST", GlobalValue::Boolean(true)));
        assert_eq!(globals[1], ("SECOND", GlobalValue::Boolean(false)));
        assert_eq!(globals[7], ("EIGHTH", GlobalValue::Boolean(true)));
        assert_eq!(globals[8], ("NINTH", GlobalValue::Boolean(true)));
        set_global(&mut table, "second", GlobalValue::Boolean(true)).unwrap();

        let target = GlobalValue::Location {
            position: [21., 22., 23.],
            orientation: [0., -1., 0.],
        };
        set_global(&mut table, "TARGET", target.clone()).unwrap();
        let bytes = table.to_bytes().unwrap();
        let readback = GffFile::parse(&bytes, "globalvars.res").unwrap();
        let boolean = &readback.root.field("ValBoolean").unwrap().value;
        assert_eq!(boolean, &FieldValue::Void(vec![0xc1, 0x80]));
        let FieldValue::Void(raw) = &readback.root.field("ValLocation").unwrap().value else {
            unreachable!();
        };
        assert_eq!(&raw[..24], &[0; 24]);
        assert_eq!(&raw[24..28], &21f32.to_le_bytes());
        assert_eq!(&raw[40..44], &(-1f32).to_le_bytes());
        assert!(raw[48..].iter().all(|&byte| byte == 0xa5));
        assert_eq!(read_globals(&readback).unwrap()[10], ("TARGET", target));
    }

    #[test]
    fn missing_value_slot_and_duplicate_name_are_errors() {
        let mut table = GffFile::new_file("GVT ", "globalvars.res");
        table
            .root
            .add_field(GffField::new("CatNumber", names(&["NUMBER", "number"])));
        table
            .root
            .add_field(GffField::new("ValNumber", FieldValue::Void(vec![4])));
        assert!(read_globals(&table).is_err());
        assert!(set_global(&mut table, "NUMBER", GlobalValue::Number(5)).is_err());
        assert_eq!(
            table.root.field("ValNumber").unwrap().value,
            FieldValue::Void(vec![4])
        );
    }
}
