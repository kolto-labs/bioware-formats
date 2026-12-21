//! Odyssey ASCII room visibility. Each observer lists its outgoing edges.
use crate::error::{PatchError, Result};
use crate::scene_text::{count, error, name, raw_lines};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VisFile {
    /// Optional leading resource name and version, for example room V3.28.
    pub header: Option<(String, String)>,
    /// Room identifiers are ASCII lowercase. An empty set is an explicit isolated observer.
    /// A target can occur without an observer record of its own.
    pub rooms: BTreeMap<String, BTreeSet<String>>,
}

/// A noncanonical observer record recovered while reading stock visibility data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VisParseDiagnostic {
    MissingCount {
        line: usize,
    },
    CountMismatch {
        line: usize,
        declared: usize,
        observed: usize,
    },
}

fn indented(raw: &str) -> bool {
    raw.starts_with([' ', '\t'])
}

fn version(token: &str) -> bool {
    token.strip_prefix('V').is_some_and(|v| {
        v.split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    })
}

impl VisFile {
    pub fn parse(data: &[u8]) -> Result<Self> {
        Self::read(data, false).map(|(vis, _)| vis)
    }

    /// Prefer the counted format. For stock files with inaccurate counts,
    /// recover targets from indentation and report each affected observer line.
    /// An unindented observer with only a name has an implicit count of zero.
    pub fn parse_compatible(data: &[u8]) -> Result<(Self, Vec<VisParseDiagnostic>)> {
        match Self::parse(data) {
            Ok(vis) => Ok((vis, Vec::new())),
            Err(_) => Self::read(data, true),
        }
    }

    fn read(data: &[u8], compatible: bool) -> Result<(Self, Vec<VisParseDiagnostic>)> {
        let mut rows = raw_lines(data, "VIS")?.peekable();
        let mut vis = Self::default();
        let mut diagnostics = Vec::new();
        while let Some((line, raw)) = rows.next() {
            let mut fields = raw.split_ascii_whitespace();
            let observer = fields.next().unwrap();
            let value = fields.next();
            if fields.next().is_some() || !name(observer) {
                return Err(error("VIS", line, "expected observer and count"));
            }
            if let Some(value) =
                value.filter(|v| vis.header.is_none() && vis.rooms.is_empty() && version(v))
            {
                vis.header = Some((observer.into(), value.into()));
                continue;
            }
            let declared = match value {
                Some(value) => count(value).ok_or_else(|| error("VIS", line, "invalid count"))?,
                None if compatible && !indented(raw) => {
                    diagnostics.push(VisParseDiagnostic::MissingCount { line });
                    0
                }
                None => return Err(error("VIS", line, "missing count")),
            };
            let mut targets = BTreeSet::new();
            let mut observed = 0;
            while if compatible {
                rows.peek()
                    .is_some_and(|(_, raw)| indented(raw) && name(raw.trim()))
            } else {
                observed < declared
            } {
                let (at, room) = rows
                    .next()
                    .ok_or_else(|| error("VIS", line, "missing target"))?;
                let room = room.trim();
                if !name(room) {
                    return Err(error("VIS", at, "expected one target room"));
                }
                targets.insert(room.to_ascii_lowercase());
                observed += 1;
            }
            if observed != declared {
                diagnostics.push(VisParseDiagnostic::CountMismatch {
                    line,
                    declared,
                    observed,
                });
            }
            if vis
                .rooms
                .insert(observer.to_ascii_lowercase(), targets)
                .is_some()
            {
                return Err(error("VIS", line, "duplicate observer"));
            }
        }
        Ok((vis, diagnostics))
    }

    /// Writes observers and their targets in lexical order using CRLF line endings.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = String::new();
        if let Some((resource, v)) = &self.header {
            if !name(resource) || !version(v) {
                return Err(PatchError::general(1, "VIS: invalid version header"));
            }
            write!(out, "{resource} {v}\r\n").unwrap();
        }
        let valid_room = |room: &str| name(room) && !room.bytes().any(|b| b.is_ascii_uppercase());
        for (observer, targets) in &self.rooms {
            if !valid_room(observer) || !targets.iter().all(|target| valid_room(target)) {
                return Err(PatchError::general(
                    1,
                    "VIS: expected lowercase room identifier",
                ));
            }
            write!(out, "{observer} {}\r\n", targets.len()).unwrap();
            for target in targets {
                write!(out, "  {target}\r\n").unwrap();
            }
        }
        Ok(out.into_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compatibility_recovers_indented_targets_and_an_uncounted_observer() {
        let bytes = b"room_a 3\r\n  room_b\r\nroom_b 0\r\n  room_c\r\nroom_c\r\n";
        assert!(VisFile::parse(bytes).is_err());
        let (vis, recovered) = VisFile::parse_compatible(bytes).unwrap();
        assert!(vis.rooms["room_a"].contains("room_b"));
        assert!(vis.rooms["room_b"].contains("room_c"));
        assert!(vis.rooms["room_c"].is_empty());
        assert_eq!(
            recovered,
            vec![
                VisParseDiagnostic::CountMismatch {
                    line: 1,
                    declared: 3,
                    observed: 1
                },
                VisParseDiagnostic::CountMismatch {
                    line: 3,
                    declared: 0,
                    observed: 1
                },
                VisParseDiagnostic::MissingCount { line: 5 },
            ],
        );
        assert_eq!(VisFile::parse(&vis.to_bytes().unwrap()).unwrap(), vis);
        assert!(VisFile::parse_compatible(b"room_a 0\nroom_a 0\n").is_err());
    }

    #[test]
    fn compatibility_prefers_the_existing_counted_reader() {
        let bytes = b"room_a 1\nroom_b\n";
        let strict = VisFile::parse(bytes).unwrap();
        assert_eq!(VisFile::parse_compatible(bytes).unwrap(), (strict, vec![]));
    }
}
