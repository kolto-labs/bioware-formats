//! Round-trip readers and writers for BioWare Aurora/Odyssey data formats.
//!
//! For the binary codecs, loading a file and saving it back without edits produces the same bytes,
//! which is what a patcher needs to be trustworthy: it must reproduce
//! everything it does not touch, exactly.
//!
//! That holds for [`ini`] too, which is not a BioWare format but is the one
//! every tool here reads: the instruction file describing what to patch. It
//! keeps comments, spacing and line endings, so an editor can change one value
//! without rewriting the file around it.

pub mod error;
pub mod fsutil;
pub mod latin1;
pub mod text;

pub mod erf;
pub mod gff;
pub mod ini;
pub mod keybif;
pub mod ssf;
pub mod strtok;
pub mod tlk;
pub mod twoda;

pub mod lyt;
pub mod vis;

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
                (!line.is_empty() && !line.starts_with('#')).then_some((index + 1, line))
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
