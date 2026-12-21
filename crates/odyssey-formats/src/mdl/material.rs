use std::collections::HashSet;
use std::io::Result;

use super::{invalid, pc_model_geometry, resref, MDL_PREAMBLE};

const NODE_HEADER: usize = 80;
const MODEL_HEADER: usize = 196;
const FLAG_HEADER: u16 = 0x0001;
const FLAG_MESH: u16 = 0x0020;
const MATERIAL_WIDTH: usize = 32;

/// A material resource name attached to a PC Odyssey mesh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialSlot {
    Diffuse,
    Lightmap,
}

impl MaterialSlot {
    fn offset(self) -> usize {
        NODE_HEADER
            + match self {
                Self::Diffuse => 88,
                Self::Lightmap => 120,
            }
    }
}

/// Replace matching mesh resource names without rebuilding the model.
///
/// Matching is case-insensitive and limited to the chosen slot. This validates
/// the geometry node tree before writing any changes. No match is an error.
/// The returned count is the number of slots that matched.
pub fn replace_pc_model_material(
    mdl: &mut [u8],
    slot: MaterialSlot,
    from: &str,
    to: &str,
) -> Result<usize> {
    if ![from, to]
        .iter()
        .all(|name| resref(name) && !name.eq_ignore_ascii_case("null"))
    {
        return Err(invalid("expected non-null material resrefs"));
    }
    let geometry = pc_model_geometry(mdl)?;
    let fields = matching_slots(geometry, slot, from)?;
    if fields.is_empty() {
        return Err(invalid("no matching material in the selected mesh slot"));
    }
    for (offset, old_len) in &fields {
        let start = MDL_PREAMBLE + offset;
        let end = start + (*old_len).max(to.len());
        mdl[start..=end].fill(0);
        mdl[start..start + to.len()].copy_from_slice(to.as_bytes());
    }
    Ok(fields.len())
}

fn word_at(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

fn matching_slots(geometry: &[u8], slot: MaterialSlot, from: &str) -> Result<Vec<(usize, usize)>> {
    let node_count = word_at(geometry, 44);
    if node_count == 0 || node_count > geometry.len() / NODE_HEADER {
        return Err(invalid("invalid model node count"));
    }
    let root = word_at(geometry, 40);
    let mut pending = vec![(root, None)];
    let mut visited = HashSet::from([root]);
    let mut fields = Vec::new();
    while let Some((offset, parent)) = pending.pop() {
        let bytes = geometry
            .get(offset..)
            .filter(|_| offset >= MODEL_HEADER)
            .ok_or_else(|| invalid("invalid model node offset"))?;
        let node = bytes
            .get(..NODE_HEADER)
            .ok_or_else(|| invalid("truncated model node"))?;
        let flags = u16::from_le_bytes([node[0], node[1]]);
        if flags & FLAG_HEADER == 0 || parent.is_some_and(|parent| word_at(node, 12) != parent) {
            return Err(invalid("invalid model node header or parent"));
        }
        if flags & FLAG_MESH != 0 {
            let start = slot.offset();
            let name = bytes
                .get(start..start + MATERIAL_WIDTH)
                .ok_or_else(|| invalid("truncated mesh material slot"))?;
            if let Some(end) = name.iter().position(|&byte| byte == 0) {
                if name[..end].eq_ignore_ascii_case(from.as_bytes()) {
                    fields.push((offset + start, end));
                }
            }
        }
        let children = word_at(node, 48);
        if children > node_count || children != word_at(node, 52) {
            return Err(invalid("invalid model child count"));
        }
        if children != 0 {
            let table = geometry
                .get(word_at(node, 44)..)
                .and_then(|bytes| bytes.get(..children * 4))
                .ok_or_else(|| invalid("invalid model child table"))?;
            for entry in table.chunks_exact(4) {
                let child = word_at(entry, 0);
                if !visited.insert(child) || visited.len() > node_count {
                    return Err(invalid("model geometry is not a tree"));
                }
                pending.push((child, Some(offset)));
            }
        }
    }
    if visited.len() != node_count {
        return Err(invalid("model node count does not match its geometry tree"));
    }
    Ok(fields)
}
