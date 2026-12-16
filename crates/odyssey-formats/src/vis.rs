//! Odyssey ASCII room visibility. Each observer lists its outgoing edges.
use crate::error::{PatchError, Result};
use crate::scene_text::{count, error, lines, name};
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

fn version(token: &str) -> bool {
    token.strip_prefix('V').is_some_and(|v| {
        v.split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    })
}

impl VisFile {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut rows = lines(data, "VIS")?;
        let mut vis = Self::default();
        while let Some((line, row)) = rows.next() {
            let mut fields = row.split_ascii_whitespace();
            let observer = fields.next().unwrap();
            let value = fields
                .next()
                .ok_or_else(|| error("VIS", line, "missing count"))?;
            if fields.next().is_some() || !name(observer) {
                return Err(error("VIS", line, "expected observer and count"));
            }
            if vis.header.is_none() && vis.rooms.is_empty() && version(value) {
                vis.header = Some((observer.into(), value.into()));
                continue;
            }
            let n = count(value).ok_or_else(|| error("VIS", line, "invalid count"))?;
            let mut targets = BTreeSet::new();
            for _ in 0..n {
                let (at, room) = rows
                    .next()
                    .ok_or_else(|| error("VIS", line, "missing target"))?;
                if !name(room) {
                    return Err(error("VIS", at, "expected one target room"));
                }
                targets.insert(room.to_ascii_lowercase());
            }
            if vis
                .rooms
                .insert(observer.to_ascii_lowercase(), targets)
                .is_some()
            {
                return Err(error("VIS", line, "duplicate observer"));
            }
        }
        Ok(vis)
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
