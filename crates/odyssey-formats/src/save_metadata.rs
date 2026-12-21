//! Display metadata in the native Odyssey SAVENFO.res resource.

use crate::{
    error::{PatchError, Result},
    gff::{FieldValue, GffField, GffFile, GffStruct},
};

const TITLE: &str = "SAVEGAMENAME";

/// The save browser's name and location, with optional play and cheat data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveMetadata<'a> {
    pub title: Option<&'a str>,
    pub area_name: Option<&'a str>,
    pub last_module: Option<&'a str>,
    pub time_played: Option<u32>,
    /// The cheat flag in bit 0. Other bits can represent non-cheat state.
    pub cheat_used: Option<bool>,
}

/// Read the common K1 and K2 metadata without interpreting optional game fields.
pub fn read_save_metadata(file: &GffFile) -> Result<SaveMetadata<'_>> {
    check_signature(file)?;
    let root = &file.root;
    let time_played = match root.field("TIMEPLAYED").map(|field| &field.value) {
        Some(FieldValue::Dword(value)) => Some(*value),
        None => None,
        _ => return Err(wrong_type("TIMEPLAYED", "DWORD")),
    };
    let cheat_used = match root.field("CHEATUSED").map(|field| &field.value) {
        Some(FieldValue::Byte(value)) => Some(*value & 1 != 0),
        None => None,
        _ => return Err(wrong_type("CHEATUSED", "BYTE")),
    };
    Ok(SaveMetadata {
        title: exo_string(root, TITLE)?,
        area_name: exo_string(root, "AREANAME")?,
        last_module: exo_string(root, "LASTMODULE")?,
        time_played,
        cheat_used,
    })
}

/// Set the display title, inserting it in an unnamed NFO without changing
/// the directory name, location, or any optional or unknown GFF fields.
pub fn set_save_title(file: &mut GffFile, title: &str) -> Result<()> {
    check_signature(file)?;
    if title.trim().is_empty()
        || title
            .chars()
            .any(|ch| ch.is_control() || u32::from(ch) > 255)
    {
        return Err(PatchError::general(
            1,
            "save title must be nonempty Latin-1 text without control characters",
        ));
    }
    match file.root.field_mut(TITLE) {
        Some(field) => match &mut field.value {
            FieldValue::ExoString(existing) => *existing = title.into(),
            _ => return Err(wrong_type(TITLE, "CExoString")),
        },
        None => file
            .root
            .add_field(GffField::new(TITLE, FieldValue::ExoString(title.into()))),
    }
    Ok(())
}

fn check_signature(file: &GffFile) -> Result<()> {
    if file.file_type == *b"NFO " {
        Ok(())
    } else {
        Err(PatchError::general(
            1,
            "expected an NFO save metadata resource",
        ))
    }
}

fn exo_string<'a>(root: &'a GffStruct, label: &str) -> Result<Option<&'a str>> {
    match root.field(label).map(|field| &field.value) {
        Some(FieldValue::ExoString(value)) => Ok(Some(value)),
        None => Ok(None),
        _ => Err(wrong_type(label, "CExoString")),
    }
}

fn wrong_type(label: &str, expected: &str) -> PatchError {
    PatchError::general(1, format!("{label} must be a GFF {expected}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_a_title_to_an_unnamed_slot_and_leaves_native_fields_alone() {
        let mut file = GffFile::new_file("NFO ", "savenfo.res");
        file.root.add_field(GffField::new(
            "LASTMODULE",
            FieldValue::ExoString("study".into()),
        ));
        file.root
            .add_field(GffField::new("PCAUTOSAVE", FieldValue::Byte(1)));
        file.root
            .add_field(GffField::new("TIMEPLAYED", FieldValue::Dword(148)));
        assert_eq!(read_save_metadata(&file).unwrap().title, None);

        set_save_title(&mut file, "Atrium après la visite").unwrap();
        let bytes = file.to_bytes().unwrap();
        let mut reloaded = GffFile::parse(&bytes, "savenfo.res").unwrap();
        let metadata = read_save_metadata(&reloaded).unwrap();
        assert_eq!(metadata.title, Some("Atrium après la visite"));
        assert_eq!(metadata.last_module, Some("study"));
        assert_eq!(metadata.time_played, Some(148));
        assert_eq!(
            reloaded.root.field("PCAUTOSAVE").unwrap().value,
            FieldValue::Byte(1)
        );

        set_save_title(&mut reloaded, "New title").unwrap();
        assert_eq!(
            read_save_metadata(&reloaded).unwrap().title,
            Some("New title")
        );
        assert!(set_save_title(&mut reloaded, "Unsupported 🎮").is_err());
        assert_eq!(
            read_save_metadata(&reloaded).unwrap().title,
            Some("New title")
        );
    }

    #[test]
    fn reads_the_cheat_bit_without_altering_the_native_flags() {
        for flags in [0u8, 1, 2, 3] {
            let mut file = GffFile::new_file("NFO ", "savenfo.res");
            file.root
                .add_field(GffField::new("CHEATUSED", FieldValue::Byte(flags)));
            set_save_title(&mut file, "New title").unwrap();
            let reloaded = GffFile::parse(&file.to_bytes().unwrap(), "savenfo.res").unwrap();
            assert_eq!(
                read_save_metadata(&reloaded).unwrap().cheat_used,
                Some(flags % 2 == 1)
            );
            assert_eq!(
                reloaded.root.field("CHEATUSED").unwrap().value,
                FieldValue::Byte(flags)
            );
        }
    }

    #[test]
    fn refuses_non_metadata_and_mistyped_display_name() {
        let mut wrong = GffFile::new_file("PT  ", "partytable.res");
        assert!(set_save_title(&mut wrong, "Title").is_err());
        assert!(read_save_metadata(&wrong).is_err());

        let mut wrong = GffFile::new_file("NFO ", "savenfo.res");
        wrong
            .root
            .add_field(GffField::new(TITLE, FieldValue::Int(2)));
        assert!(read_save_metadata(&wrong).is_err());
        assert!(set_save_title(&mut wrong, "Title").is_err());
        assert_eq!(wrong.root.field(TITLE).unwrap().value, FieldValue::Int(2));
    }
}
