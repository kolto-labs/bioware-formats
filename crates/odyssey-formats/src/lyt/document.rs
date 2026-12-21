//! Source-backed position editing for Odyssey room layouts.

use super::LytFile;
use crate::error::{PatchError, Result};
use std::borrow::Cow;
use std::ops::Range;

/// Selects a counted placement section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LytPositionKind {
    Room,
    Track,
    Obstacle,
    DoorHook,
}

/// An original LYT with editable positions and retained coordinate spans.
#[derive(Clone, Debug)]
pub struct LytDocument<'a> {
    source: &'a [u8],
    layout: LytFile,
    positions: [Vec<PositionTokens>; 4],
    trailing_data_line: Option<usize>,
}

#[derive(Clone, Debug)]
pub(super) struct PositionTokens {
    original: [f32; 3],
    spans: [Range<usize>; 3],
}

impl PositionTokens {
    pub(super) fn new(source: &[u8], fields: &[&str], original: [f32; 3]) -> Self {
        Self {
            original,
            spans: std::array::from_fn(|axis| {
                // The parser takes each token directly from this input slice.
                let field = fields[axis];
                let start = field.as_ptr() as usize - source.as_ptr() as usize;
                start..start + field.len()
            }),
        }
    }
}

impl<'a> LytDocument<'a> {
    /// Read a strict LYT and retain the original bytes for position edits.
    pub fn parse(source: &'a [u8]) -> Result<Self> {
        Self::read(source, false)
    }

    /// Read through `donelayout`, retaining any trailing text.
    pub fn parse_compatible(source: &'a [u8]) -> Result<Self> {
        Self::read(source, true)
    }

    fn read(source: &'a [u8], compatible: bool) -> Result<Self> {
        let mut positions = std::array::from_fn(|_| Vec::new());
        let (layout, trailing_data_line) = LytFile::read(source, compatible, Some(&mut positions))?;
        Ok(Self {
            source,
            layout,
            positions,
            trailing_data_line,
        })
    }

    pub fn layout(&self) -> &LytFile {
        &self.layout
    }

    /// The first non-comment line after `donelayout`, if present.
    pub fn trailing_data_line(&self) -> Option<usize> {
        self.trailing_data_line
    }

    /// Replace the XYZ position of a zero-based row.
    pub fn set_position(
        &mut self,
        kind: LytPositionKind,
        index: usize,
        position: [f32; 3],
    ) -> Result<()> {
        if !position.iter().all(|value| value.is_finite()) {
            return Err(PatchError::general(1, "LYT: expected finite coordinates"));
        }
        let target = match kind {
            LytPositionKind::Room => self
                .layout
                .rooms
                .get_mut(index)
                .map(|row| &mut row.position),
            LytPositionKind::Track => self
                .layout
                .tracks
                .get_mut(index)
                .map(|row| &mut row.position),
            LytPositionKind::Obstacle => self
                .layout
                .obstacles
                .get_mut(index)
                .map(|row| &mut row.position),
            LytPositionKind::DoorHook => self
                .layout
                .door_hooks
                .get_mut(index)
                .map(|row| &mut row.position),
        };
        let target = target.ok_or_else(|| {
            PatchError::general(1, format!("LYT: {kind:?} row {index} is out of range"))
        })?;
        *target = position;
        Ok(())
    }

    /// Rebuild canonical ASCII using the positions in this document.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        self.layout.to_bytes()
    }

    /// Replace changed coordinate tokens while preserving all other input bytes.
    pub fn to_bytes_preserving_source(&self) -> Cow<'a, [u8]> {
        let mut replacements = Vec::new();
        for (rows, positions) in [
            &self.layout.rooms,
            &self.layout.tracks,
            &self.layout.obstacles,
        ]
        .into_iter()
        .zip(&self.positions[..3])
        {
            for (row, tokens) in rows.iter().zip(positions) {
                collect_replacements(&mut replacements, tokens, row.position);
            }
        }
        for (row, tokens) in self.layout.door_hooks.iter().zip(&self.positions[3]) {
            collect_replacements(&mut replacements, tokens, row.position);
        }
        if replacements.is_empty() {
            return Cow::Borrowed(self.source);
        }
        // Source files can declare the counted sections in a different order.
        replacements.sort_unstable_by_key(|(span, _)| span.start);
        let mut output = Vec::with_capacity(self.source.len());
        let mut cursor = 0;
        for (span, value) in replacements {
            output.extend_from_slice(&self.source[cursor..span.start]);
            output.extend_from_slice(value.to_string().as_bytes());
            cursor = span.end;
        }
        output.extend_from_slice(&self.source[cursor..]);
        Cow::Owned(output)
    }
}

fn collect_replacements<'a>(
    replacements: &mut Vec<(&'a Range<usize>, f32)>,
    tokens: &'a PositionTokens,
    position: [f32; 3],
) {
    for ((span, original), value) in tokens.spans.iter().zip(tokens.original).zip(position) {
        if original.to_bits() != value.to_bits() {
            replacements.push((span, value));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_only_xyz_tokens_in_each_section() {
        let source = b"# header\r\nbeginlayout\r\ndoorhookcount 1\n atrium gate 0.00\t1e0  2.50 -0.0 1 0 0 0\r\ntrackcount 1\n  rail 1 2 3\r\nobstaclecount 1\n block -3 0 5\nroomcount 1\r\n atrium 3.00 0 11\r\ndonelayout\n";
        let expected = b"# header\r\nbeginlayout\r\ndoorhookcount 1\n atrium gate 0.00\t1e0  2.50 0 1 0 0 0\r\ntrackcount 1\n  rail 10 2 3\r\nobstaclecount 1\n block -3 1 5\nroomcount 1\r\n atrium 3.00 0 -1024.25\r\ndonelayout\n";
        let mut doc = LytDocument::parse(source).unwrap();
        doc.set_position(LytPositionKind::Room, 0, [3., 0., -1024.25])
            .unwrap();
        doc.set_position(LytPositionKind::Obstacle, 0, [-3., 1., 5.])
            .unwrap();
        doc.set_position(LytPositionKind::Track, 0, [10., 2., 3.])
            .unwrap();
        doc.set_position(LytPositionKind::DoorHook, 0, [1., 2.5, 0.])
            .unwrap();
        assert_eq!(doc.to_bytes_preserving_source().as_ref(), expected);
        assert_eq!(LytFile::parse(expected).unwrap(), *doc.layout());
    }

    #[test]
    fn retains_trailing_text_and_borrows_the_original_after_reverting() {
        let source = b"beginlayout\r\nroomcount 1\r\n atrium 1e0 2 3\r\ndonelayout\r\n# extra\r\nlegacy_room\r\n";
        assert!(LytDocument::parse(source).is_err());
        let mut doc = LytDocument::parse_compatible(source).unwrap();
        assert_eq!(doc.trailing_data_line(), Some(6));
        assert!(
            matches!(doc.to_bytes_preserving_source(), Cow::Borrowed(bytes) if bytes == source)
        );
        assert!(doc
            .set_position(LytPositionKind::Room, 0, [0., f32::INFINITY, 0.])
            .is_err());
        assert!(doc.set_position(LytPositionKind::Room, 1, [0.; 3]).is_err());
        doc.set_position(LytPositionKind::Room, 0, [100., 2., 3.])
            .unwrap();
        let output = doc.to_bytes_preserving_source();
        let expected = b"beginlayout\r\nroomcount 1\r\n atrium 100 2 3\r\ndonelayout\r\n# extra\r\nlegacy_room\r\n";
        assert_eq!(output.as_ref(), expected);
        assert_eq!(
            LytFile::parse(&doc.to_bytes().unwrap()).unwrap(),
            *doc.layout()
        );
        doc.set_position(LytPositionKind::Room, 0, [1., 2., 3.])
            .unwrap();
        assert!(
            matches!(doc.to_bytes_preserving_source(), Cow::Borrowed(bytes) if bytes == source)
        );
    }
}
