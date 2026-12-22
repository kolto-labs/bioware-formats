//! Odyssey ASCII room layouts. Writing canonicalizes formatting and keeps row order.
use crate::error::{PatchError, Result};
use crate::scene_text::{count, error, lines, name};
use std::fmt::Write;

mod document;
use document::PositionTokens;
pub use document::{LytDocument, LytPositionKind};

#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub model: String,
    pub position: [f32; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct DoorHook {
    pub room: String,
    pub door: String,
    /// Third column on disk, normally zero.
    pub reserved: f32,
    pub position: [f32; 3],
    /// Four quaternion components in file order.
    pub orientation: [f32; 4],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LytFile {
    pub file_dependency: Option<String>,
    pub rooms: Vec<Placement>,
    pub tracks: Vec<Placement>,
    pub obstacles: Vec<Placement>,
    pub door_hooks: Vec<DoorHook>,
}

fn invalid(line: usize, message: &str) -> PatchError {
    error("LYT", line, message)
}

fn valid_dependency(dep: &str) -> bool {
    !dep.is_empty()
        && dep.trim() == dep
        && dep
            .bytes()
            .all(|b| b.is_ascii_graphic() || matches!(b, b' ' | b'\t'))
}

fn numbers<const N: usize>(tokens: &[&str], line: usize) -> Result<[f32; N]> {
    let mut values = [0.0; N];
    for (value, token) in values.iter_mut().zip(tokens) {
        *value = token
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| invalid(line, "expected a finite number"))?;
    }
    Ok(values)
}

const SECTIONS: [&str; 4] = ["roomcount", "trackcount", "obstaclecount", "doorhookcount"];

impl LytFile {
    /// Reads counted sections with an optional MAXLAYOUT preamble.
    pub fn parse(data: &[u8]) -> Result<Self> {
        Self::read(data, false, None).map(|(lyt, _)| lyt)
    }

    /// Read a layout through `donelayout`. The second value names the first
    /// ignored non-comment line after the layout. Compatibility also accepts
    /// an empty othercount section immediately before the closing directive.
    pub fn parse_compatible(data: &[u8]) -> Result<(Self, Option<usize>)> {
        Self::read(data, true, None)
    }

    fn read(
        data: &[u8],
        compatible: bool,
        mut positions: Option<&mut [Vec<PositionTokens>; 4]>,
    ) -> Result<(Self, Option<usize>)> {
        let mut rows = lines(data, "LYT")?.peekable();
        let mut layout = Self::default();
        let mut seen = [false; 4];
        let mut began = false;
        let mut ended = false;
        let mut last = 0;
        while let Some((line, row)) = rows.next() {
            last = line;
            if ended {
                if compatible {
                    return Ok((layout, Some(line)));
                }
                return Err(invalid(line, "unexpected data after donelayout"));
            }
            let tokens: Vec<_> = row.split_ascii_whitespace().collect();
            let key = tokens[0].to_ascii_lowercase();
            match key.as_str() {
                "filedependancy" | "filedependency"
                    if !began
                        && !seen.contains(&true)
                        && layout.file_dependency.is_none()
                        && tokens.len() >= 2 =>
                {
                    let dep = row[tokens[0].len()..].trim();
                    if !valid_dependency(dep) {
                        return Err(invalid(line, "invalid file dependency"));
                    }
                    layout.file_dependency = Some(dep.to_string());
                    continue;
                }
                "beginlayout" if !began && !seen.contains(&true) && tokens.len() == 1 => {
                    began = true;
                    continue;
                }
                "othercount"
                    if compatible
                        && seen.contains(&true)
                        && tokens.get(1..) == Some(&["0"])
                        && rows
                            .peek()
                            .is_some_and(|(_, next)| next.eq_ignore_ascii_case("donelayout")) =>
                {
                    continue;
                }
                "donelayout" if tokens.len() == 1 && (began || seen.contains(&true)) => {
                    ended = true;
                    continue;
                }
                _ => {}
            }
            let section = SECTIONS
                .iter()
                .position(|&s| s == key)
                .ok_or_else(|| invalid(line, "unexpected layout directive"))?;
            if seen[section] || tokens.len() != 2 {
                return Err(invalid(line, "duplicate or malformed section"));
            }
            seen[section] = true;
            let n = count(tokens[1]).ok_or_else(|| invalid(line, "invalid section count"))?;
            for _ in 0..n {
                let (at, row) = rows
                    .next()
                    .ok_or_else(|| invalid(line, "truncated section"))?;
                let fields: Vec<_> = row.split_ascii_whitespace().collect();
                if section == 3 {
                    if fields.len() != 10 || !name(fields[0]) || !name(fields[1]) {
                        return Err(invalid(at, "expected a ten-column door hook"));
                    }
                    let position = numbers(&fields[3..6], at)?;
                    if let Some(positions) = positions.as_deref_mut() {
                        positions[section].push(PositionTokens::new(data, &fields[3..6], position));
                    }
                    layout.door_hooks.push(DoorHook {
                        room: fields[0].into(),
                        door: fields[1].into(),
                        reserved: numbers::<1>(&fields[2..3], at)?[0],
                        position,
                        orientation: numbers(&fields[6..], at)?,
                    });
                } else {
                    if fields.len() != 4 || !name(fields[0]) {
                        return Err(invalid(at, "expected model and three coordinates"));
                    }
                    let position = numbers(&fields[1..], at)?;
                    if let Some(positions) = positions.as_deref_mut() {
                        positions[section].push(PositionTokens::new(data, &fields[1..], position));
                    }
                    let placement = Placement {
                        model: fields[0].into(),
                        position,
                    };
                    match section {
                        0 => &mut layout.rooms,
                        1 => &mut layout.tracks,
                        _ => &mut layout.obstacles,
                    }
                    .push(placement);
                }
            }
        }
        if (began && !ended) || (!began && !seen.contains(&true)) {
            return Err(invalid(last + 1, "incomplete layout"));
        }
        Ok((layout, None))
    }

    /// Emits canonical ASCII with CRLF endings after validating all public fields.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let fail = |message| PatchError::general(1, format!("LYT: {message}"));
        let mut out = String::new();
        if let Some(dep) = &self.file_dependency {
            if !valid_dependency(dep) {
                return Err(fail("invalid file dependency"));
            }
            write!(out, "#MAXLAYOUT ASCII\r\nfiledependancy {dep}\r\n").unwrap();
        }
        out.push_str("beginlayout\r\n");
        for (section, entries) in SECTIONS
            .iter()
            .zip([&self.rooms, &self.tracks, &self.obstacles])
        {
            write!(out, "   {section} {}\r\n", entries.len()).unwrap();
            for p in entries {
                if !name(&p.model) || !p.position.iter().all(|x| x.is_finite()) {
                    return Err(fail("invalid placement"));
                }
                let [x, y, z] = p.position;
                write!(out, "      {} {x} {y} {z}\r\n", p.model).unwrap();
            }
        }
        write!(out, "   doorhookcount {}\r\n", self.door_hooks.len()).unwrap();
        for hook in &self.door_hooks {
            if !name(&hook.room)
                || !name(&hook.door)
                || !hook.reserved.is_finite()
                || !hook
                    .position
                    .iter()
                    .chain(&hook.orientation)
                    .all(|v| v.is_finite())
            {
                return Err(fail("invalid door hook"));
            }
            let [x, y, z] = hook.position;
            let [a, b, c, d] = hook.orientation;
            write!(
                out,
                "      {} {} {} {x} {y} {z} {a} {b} {c} {d}\r\n",
                hook.room, hook.door, hook.reserved
            )
            .unwrap();
        }
        out.push_str("donelayout\r\n");
        Ok(out.into_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compatibility_reads_only_an_empty_terminal_other_section() {
        let bytes = b"beginlayout\nroomcount 1\n room_a 1 2 3\nothercount 0\ndonelayout\nlegacy\n";
        assert!(LytFile::parse(bytes).is_err());
        let (layout, trailing_line) = LytFile::parse_compatible(bytes).unwrap();
        assert_eq!(trailing_line, Some(6));
        assert_eq!(layout.rooms[0].position, [1.0, 2.0, 3.0]);
        assert_eq!(layout, LytFile::parse(&layout.to_bytes().unwrap()).unwrap());
        for rejected in [
            &b"beginlayout\nroomcount 0\nothercount 1\n extra 0 0 0\ndonelayout\n"[..],
            b"beginlayout\nroomcount 0\nothercount 0\ntrackcount 0\ndonelayout\n",
            b"beginlayout\nroomcount 0\nothercount 0\nothercount 0\ndonelayout\n",
        ] {
            assert!(LytFile::parse_compatible(rejected).is_err());
        }
    }

    #[test]
    fn compatibility_reports_trailing_data_after_a_complete_layout() {
        let bytes = b"beginlayout\r\nroomcount 1\r\n  atrium 0 0 0\r\ndonelayout\r\n# note\r\nlegacy_room\r\n";
        assert!(LytFile::parse(bytes).is_err());
        let (layout, trailing_line) = LytFile::parse_compatible(bytes).unwrap();
        assert_eq!(trailing_line, Some(6));
        assert_eq!(layout.rooms[0].model, "atrium");
        assert_eq!(LytFile::parse(&layout.to_bytes().unwrap()).unwrap(), layout);
        assert!(LytFile::parse_compatible(b"beginlayout\nroomcount 1\ndonelayout\n").is_err());
    }
}
