//! Odyssey plot and experience fields on top of the shared module journal.

pub use aurora_formats::jrl::{read_journal, set_entry_end, Entry, Quest};

use crate::{
    error::{PatchError, Result},
    gff::{FieldValue, GffStruct},
};

/// The Odyssey tables associated with a quest category.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Plot {
    pub index: Option<i32>,
    pub planet_id: Option<i32>,
}

/// Read Odyssey's signed plot and planet indices.
pub fn plot(quest: &Quest<'_>) -> Result<Plot> {
    Ok(Plot {
        index: integer(quest.source(), "PlotIndex")?,
        planet_id: integer(quest.source(), "PlanetID")?,
    })
}

/// Read the entry's multiplier for the XP budget of its plot.
pub fn xp_percentage(entry: &Entry<'_>) -> Result<Option<f32>> {
    match entry
        .source()
        .field("XP_Percentage")
        .map(|field| &field.value)
    {
        Some(FieldValue::Float(value)) => Ok(Some(*value)),
        None => Ok(None),
        _ => Err(PatchError::general(1, "XP_Percentage must be a GFF FLOAT")),
    }
}

fn integer(source: &GffStruct, label: &str) -> Result<Option<i32>> {
    match source.field(label).map(|field| &field.value) {
        Some(FieldValue::Int(value)) => Ok(Some(*value)),
        None => Ok(None),
        _ => Err(PatchError::general(1, format!("{label} must be a GFF INT"))),
    }
}
