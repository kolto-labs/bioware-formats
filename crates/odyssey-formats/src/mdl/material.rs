use std::collections::HashSet;
use std::io::Result;

use super::{invalid, pc_model_geometry, resref, MDL_PREAMBLE};

const NODE_HEADER: usize = 80;
const MODEL_HEADER: usize = 196;
const SUPERMODEL_NAME: std::ops::Range<usize> = 136..168;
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
    let supermodel = geometry
        .get(SUPERMODEL_NAME)
        .ok_or_else(|| invalid("truncated model supermodel field"))?;
    let name = supermodel
        .split(|&byte| byte == 0)
        .next()
        .unwrap_or_default();
    let has_supermodel = !name.is_empty() && !name.eq_ignore_ascii_case(b"null");
    // The header count of a linked model can include inherited slots that
    // have no node bytes in this MDL. Bound the walk by the local bytes too.
    let local_limit = node_count.min(geometry.len() / NODE_HEADER);
    if local_limit == 0 || (!has_supermodel && local_limit != node_count) {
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
        if children > local_limit || children != word_at(node, 52) {
            return Err(invalid("invalid model child count"));
        }
        if children != 0 {
            let table = geometry
                .get(word_at(node, 44)..)
                .and_then(|bytes| bytes.get(..children * 4))
                .ok_or_else(|| invalid("invalid model child table"))?;
            for entry in table.chunks_exact(4) {
                let child = word_at(entry, 0);
                if !visited.insert(child) || visited.len() > local_limit {
                    return Err(invalid("model geometry is not a tree"));
                }
                pending.push((child, Some(offset)));
            }
        }
    }
    if !has_supermodel && visited.len() != node_count {
        return Err(invalid("model node count does not match its geometry tree"));
    }
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdl::{encode_static_mesh, Edition, Vertex};

    #[test]
    fn replaces_local_material_with_inherited_node_count() {
        for edition in [Edition::K1, Edition::K2] {
            let vertices = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]].map(|position| Vertex {
                position,
                normal: [0., 0., 1.],
                uv: [position[0], position[1]],
            });
            let mut mdl = encode_static_mesh(edition, "room", "old_tex", &vertices, &[[0, 1, 2]])
                .unwrap()
                .mdl;
            let count = MDL_PREAMBLE + 44;
            mdl[count..count + 4].copy_from_slice(&99u32.to_le_bytes());
            let original = mdl.clone();
            assert!(replace_pc_model_material(
                &mut mdl,
                MaterialSlot::Diffuse,
                "old_tex",
                "new_tex"
            )
            .is_err());
            assert_eq!(mdl, original);

            let name = MDL_PREAMBLE + SUPERMODEL_NAME.start;
            mdl[name..name + 8].copy_from_slice(b"base_fx\0");
            let mut expected = mdl.clone();
            let offset = expected
                .windows(b"old_tex\0".len())
                .position(|bytes| bytes == b"old_tex\0")
                .unwrap();
            expected[offset..offset + 7].copy_from_slice(b"new_tex");
            assert_eq!(
                replace_pc_model_material(&mut mdl, MaterialSlot::Diffuse, "old_tex", "new_tex")
                    .unwrap(),
                1
            );
            assert_eq!(mdl, expected);
        }
    }
}
