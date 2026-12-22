use std::collections::HashMap;
use std::io::Result;
use std::ops::Range;

use super::wire::{names, offsets, read_word, text_field, walk_nodes, MAX_NODE_ID, MODEL_HEADER};
use super::{invalid, pc_model_geometry, ModelBytes, MDL_PREAMBLE};

const CONTROLLER_SIZE: usize = 16;

impl ModelBytes {
    /// Restore the native controller halfword and trailing bytes from a source MDL.
    ///
    /// Both models must use the same PC edition, names, ordered trees and clips,
    /// and byte-identical controller data and record shapes. Physical node placement
    /// and node IDs may differ. The MDX and all other MDL fields are left untouched.
    pub fn with_source_controller_metadata(mut self, source_mdl: &[u8]) -> Result<Self> {
        let target = pc_model_geometry(&self.mdl)?;
        let source = pc_model_geometry(source_mdl)?;
        if target[..8] != source[..8] {
            return Err(invalid("controller metadata requires the same PC edition"));
        }
        let target_trees = controller_trees(target)?;
        let source_trees = controller_trees(source)?;
        if target_trees.len() != source_trees.len() {
            return Err(invalid(
                "controller metadata requires matching animation clips",
            ));
        }
        let mut tables = Vec::new();
        for (target_tree, source_tree) in target_trees.into_iter().zip(source_trees) {
            if !target_tree.name.eq_ignore_ascii_case(source_tree.name)
                || target_tree.nodes.len() != source_tree.nodes.len()
            {
                return Err(invalid(
                    "controller metadata requires matching model and clip trees",
                ));
            }
            for (a, b) in target_tree.nodes.into_iter().zip(source_tree.nodes) {
                if a.parent != b.parent
                    || a.flags != b.flags
                    || !a.name.eq_ignore_ascii_case(b.name)
                {
                    return Err(invalid(
                        "controller metadata requires matching node paths and types",
                    ));
                }
                if target[a.data.clone()] != source[b.data.clone()]
                    || a.rows.len() != b.rows.len()
                    || target[a.rows.clone()]
                        .chunks_exact(CONTROLLER_SIZE)
                        .zip(source[b.rows.clone()].chunks_exact(CONTROLLER_SIZE))
                        .any(|(target, source)| {
                            target[..4] != source[..4] || target[6..13] != source[6..13]
                        })
                {
                    return Err(invalid(
                        "controller metadata requires unchanged controller data and records",
                    ));
                }
                if !a.rows.is_empty() {
                    tables.push((a.rows, b.rows));
                }
            }
        }
        for (target, source_rows) in tables {
            let target = &mut self.mdl[MDL_PREAMBLE + target.start..MDL_PREAMBLE + target.end];
            for (target, source) in target
                .chunks_exact_mut(CONTROLLER_SIZE)
                .zip(source[source_rows].chunks_exact(CONTROLLER_SIZE))
            {
                target[4..6].copy_from_slice(&source[4..6]);
                target[13..].copy_from_slice(&source[13..]);
            }
        }
        Ok(self)
    }
}

struct ControllerTree<'a> {
    name: &'a str,
    nodes: Vec<ControllerNode<'a>>,
}

struct ControllerNode<'a> {
    name: &'a str,
    parent: Option<usize>,
    flags: u16,
    rows: Range<usize>,
    data: Range<usize>,
}

fn controller_trees(image: &[u8]) -> Result<Vec<ControllerTree<'_>>> {
    let names = names(image)?;
    let mut trees = Vec::new();
    let scopes = std::iter::once(0).chain(offsets(image, 88, MAX_NODE_ID + 1)?);
    for (index, header) in scopes.enumerate() {
        let scope = image
            .get(header..)
            .filter(|_| index == 0 || header >= MODEL_HEADER)
            .ok_or_else(|| invalid("invalid animation header offset"))?;
        let name = text_field(scope, 8, 32)?;
        let root = read_word(scope, 40)?;
        let mut nodes = Vec::new();
        let mut positions = HashMap::new();
        walk_nodes(image, root, MAX_NODE_ID + 1, |offset, parent, bytes| {
            let name_index = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
            let name = *names
                .get(name_index)
                .ok_or_else(|| invalid("invalid model node name index"))?;
            let parent = parent.map(|parent| positions[&parent]);
            positions.insert(offset, nodes.len());
            nodes.push(ControllerNode {
                name,
                parent,
                flags: u16::from_le_bytes([bytes[0], bytes[1]]),
                rows: controller_range(image, bytes, 56, CONTROLLER_SIZE)?,
                data: controller_range(image, bytes, 68, 4)?,
            });
            Ok(())
        })?;
        trees.push(ControllerTree { name, nodes });
    }
    let mut ranges: Vec<_> = trees
        .iter()
        .flat_map(|tree| &tree.nodes)
        .flat_map(|node| [&node.rows, &node.data])
        .filter(|range| !range.is_empty())
        .collect();
    ranges.sort_unstable_by_key(|range| range.start);
    if ranges.windows(2).any(|pair| pair[0].end > pair[1].start) {
        return Err(invalid("overlapping controller tables or data"));
    }
    Ok(trees)
}

fn controller_range(
    image: &[u8],
    node: &[u8],
    header: usize,
    stride: usize,
) -> Result<Range<usize>> {
    let count = read_word(node, header + 4)?;
    if count != read_word(node, header + 8)? {
        return Err(invalid("mismatched controller array counts"));
    }
    if count == 0 {
        return Ok(0..0);
    }
    let start = read_word(node, header)?;
    let end = count
        .checked_mul(stride)
        .and_then(|length| start.checked_add(length))
        .filter(|&end| start >= MODEL_HEADER && end <= image.len())
        .ok_or_else(|| invalid("invalid controller array range"))?;
    Ok(start..end)
}
