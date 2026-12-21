//! Odyssey format APIs for Knights of the Old Republic and The Sith Lords.

pub use aurora_formats::{
    bioware_dds, erf_v1, error, fsutil, gff, latin1, ltr, strtok, text, tlk, txi,
};

pub mod audio;
pub mod dds;
pub mod dlg;
pub mod erf;
pub mod gvt;
pub mod inventory;
pub mod jrl;
pub mod keybif;
pub mod lip;
pub mod lyt;
pub mod mdl;
pub mod party_table;
pub mod pth;
pub mod resource_type;
pub mod save_metadata;
pub mod ssf;
pub mod tpc;
pub mod twoda;
pub mod vis;
pub mod walkmesh;

// Shared lexical rules for the two Odyssey ASCII scene formats.
mod scene_text {
    use crate::error::{PatchError, Result};

    pub(super) fn error(format: &str, line: usize, message: &str) -> PatchError {
        PatchError::general(1, format!("{format} line {line}: {message}"))
    }

    pub(super) fn lines<'a>(
        data: &'a [u8],
        format: &str,
    ) -> Result<impl Iterator<Item = (usize, &'a str)>> {
        Ok(raw_lines(data, format)?.map(|(index, raw)| (index, raw.trim())))
    }

    pub(super) fn raw_lines<'a>(
        data: &'a [u8],
        format: &str,
    ) -> Result<impl Iterator<Item = (usize, &'a str)>> {
        if let Some(i) = data
            .iter()
            .position(|b| !b.is_ascii() || (b.is_ascii_control() && !b.is_ascii_whitespace()))
        {
            let line = 1 + data[..i].iter().filter(|&&b| b == b'\n').count();
            return Err(error(format, line, "invalid ASCII text"));
        }
        Ok(std::str::from_utf8(data)
            .unwrap()
            .lines()
            .enumerate()
            .filter_map(|(index, raw)| {
                let line = raw.trim();
                (!line.is_empty() && !line.starts_with('#')).then_some((index + 1, raw))
            }))
    }

    pub(super) fn name(value: &str) -> bool {
        !value.is_empty() && !value.starts_with('#') && value.bytes().all(|b| b.is_ascii_graphic())
    }

    pub(super) fn count(value: &str) -> Option<usize> {
        if value.bytes().all(|b| b.is_ascii_digit()) {
            value.parse().ok()
        } else {
            None
        }
    }
}
