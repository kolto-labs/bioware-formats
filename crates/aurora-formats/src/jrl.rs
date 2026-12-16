//! The shared JRL quest categories and entries used by Neverwinter Nights and KotOR.

use crate::{
    error::{PatchError, Result},
    gff::{ExoLocString, FieldValue, GffFile, GffStruct},
};

/// A quest category in a module journal.
#[derive(Debug)]
pub struct Quest<'a> {
    pub tag: Option<&'a str>,
    pub name: Option<&'a ExoLocString>,
    pub comment: Option<&'a str>,
    pub priority: Option<u32>,
    pub picture: Option<u16>,
    pub xp: Option<u32>,
    pub entries: Vec<Entry<'a>>,
    source: &'a GffStruct,
}

impl<'a> Quest<'a> {
    /// The original category, including fields specific to a game.
    pub fn source(&self) -> &'a GffStruct {
        self.source
    }
}

/// A journal entry selected by the quest's state ID.
#[derive(Debug)]
pub struct Entry<'a> {
    pub id: Option<u32>,
    pub end: Option<u16>,
    pub text: Option<&'a ExoLocString>,
    source: &'a GffStruct,
}

impl<'a> Entry<'a> {
    /// The original entry, including fields specific to a game.
    pub fn source(&self) -> &'a GffStruct {
        self.source
    }
}

/// Read a module journal in file order, retaining references to its original fields.
pub fn read_journal(file: &GffFile) -> Result<Vec<Quest<'_>>> {
    if file.file_type != *b"JRL " {
        return Err(invalid("expected a JRL module journal"));
    }
    list(&file.root, "Categories")?
        .iter()
        .map(|source| {
            let entries = list(source, "EntryList")?
                .iter()
                .map(|source| {
                    Ok(Entry {
                        id: dword(source, "ID")?,
                        end: word(source, "End")?,
                        text: locstring(source, "Text")?,
                        source,
                    })
                })
                .collect::<Result<_>>()?;
            Ok(Quest {
                tag: string(source, "Tag")?,
                name: locstring(source, "Name")?,
                comment: string(source, "Comment")?,
                priority: dword(source, "Priority")?,
                picture: word(source, "Picture")?,
                xp: dword(source, "XP")?,
                entries,
                source,
            })
        })
        .collect()
}

/// Change the existing WORD completion flag for one uniquely identified entry.
///
/// Quest tags are ASCII case-insensitive. Missing and ambiguous targets are errors.
pub fn set_entry_end(file: &mut GffFile, tag: &str, id: u32, end: bool) -> Result<()> {
    let journal = read_journal(file)?;
    let mut quests = journal.iter().enumerate().filter(|(_, quest)| {
        quest
            .tag
            .is_some_and(|value| !value.is_empty() && value.eq_ignore_ascii_case(tag))
    });
    let (quest_index, quest) = quests
        .next()
        .ok_or_else(|| invalid("quest tag was not found"))?;
    if quests.next().is_some() {
        return Err(invalid("quest tag is ambiguous"));
    }
    let mut entries = quest
        .entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.id == Some(id));
    let (entry_index, entry) = entries
        .next()
        .ok_or_else(|| invalid("quest entry ID was not found"))?;
    if entries.next().is_some() {
        return Err(invalid("quest entry ID is ambiguous"));
    }
    if entry.end.is_none() {
        return Err(invalid("quest entry is missing End"));
    }

    let path = format!("Categories\\{quest_index}\\EntryList\\{entry_index}\\End");
    let value = if end { "1" } else { "0" };
    if !file.change_field_value(&path, value)? {
        return Err(invalid("quest entry is missing End"));
    }
    Ok(())
}

fn field<'a, T>(
    source: &'a GffStruct,
    label: &str,
    read: impl FnOnce(&'a FieldValue) -> Option<T>,
) -> Result<Option<T>> {
    source
        .field(label)
        .map(|field| read(&field.value).ok_or_else(|| invalid(format!("invalid type for {label}"))))
        .transpose()
}

fn list<'a>(source: &'a GffStruct, label: &str) -> Result<&'a [GffStruct]> {
    Ok(field(source, label, |value| match value {
        FieldValue::List(items) => Some(items.as_slice()),
        _ => None,
    })?
    .unwrap_or_default())
}

fn string<'a>(source: &'a GffStruct, label: &str) -> Result<Option<&'a str>> {
    field(source, label, |value| match value {
        FieldValue::ExoString(value) => Some(value.as_str()),
        _ => None,
    })
}

fn locstring<'a>(source: &'a GffStruct, label: &str) -> Result<Option<&'a ExoLocString>> {
    field(source, label, |value| match value {
        FieldValue::ExoLocString(value) => Some(value),
        _ => None,
    })
}

fn word(source: &GffStruct, label: &str) -> Result<Option<u16>> {
    field(source, label, |value| match value {
        FieldValue::Word(value) => Some(*value),
        _ => None,
    })
}

fn dword(source: &GffStruct, label: &str) -> Result<Option<u32>> {
    field(source, label, |value| match value {
        FieldValue::Dword(value) => Some(*value),
        _ => None,
    })
}

fn invalid(message: impl Into<String>) -> PatchError {
    PatchError::general(1, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gff::GffField;

    #[test]
    fn edits_only_the_selected_entry_completion_word() {
        let mut file = GffFile::new_file("JRL ", "example.jrl");
        let mut quest = GffStruct::new();
        quest.add_field(GffField::new(
            "Tag",
            FieldValue::ExoString("Example".into()),
        ));
        quest.add_field(GffField::new("Picture", FieldValue::Word(12)));
        let mut entry = GffStruct::new();
        entry.add_field(GffField::new("ID", FieldValue::Dword(10)));
        entry.add_field(GffField::new("End", FieldValue::Word(0)));
        entry.add_field(GffField::new("XP_Percentage", FieldValue::Float(0.5)));
        quest.add_field(GffField::new("EntryList", FieldValue::List(vec![entry])));
        file.root
            .add_field(GffField::new("Categories", FieldValue::List(vec![quest])));

        let before = file.to_bytes().unwrap();
        assert!(set_entry_end(&mut file, "example", 99, true).is_err());
        assert_eq!(file.to_bytes().unwrap(), before);
        set_entry_end(&mut file, "example", 10, true).unwrap();
        let bytes = file.to_bytes().unwrap();
        let decoded = GffFile::parse(&bytes, "edited.jrl").unwrap();
        let categories = read_journal(&decoded).unwrap();
        assert_eq!(categories[0].picture, Some(12));
        assert_eq!(categories[0].entries[0].end, Some(1));
        assert_eq!(
            bytes.iter().zip(before).filter(|(a, b)| **a != *b).count(),
            1
        );
    }
}
