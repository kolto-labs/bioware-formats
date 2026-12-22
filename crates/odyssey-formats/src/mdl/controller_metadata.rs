use std::collections::HashMap;
use std::io::Result;
use std::ops::Range;

use super::wire::{model_scopes, names, read_word, walk_nodes, MAX_NODE_ID, MODEL_HEADER};
use super::{floats, invalid, pc_model_geometry, ModelBytes, MDL_PREAMBLE};

const CONTROLLER_SIZE: usize = 16;

impl ModelBytes {
    /// Replace existing time-zero orientation controller values on named render meshes.
    /// Each mesh retains its independent node-header pose and companion MDX.
    pub fn set_mesh_orientation_controllers(
        &mut self,
        orientations: &[(&str, [f32; 4])],
    ) -> Result<()> {
        if orientations.is_empty() {
            return Ok(());
        }
        let mut targets = HashMap::with_capacity(orientations.len());
        for &(name, orientation) in orientations {
            super::animation::validate_orientation(orientation)?;
            if name.is_empty()
                || targets
                    .insert(name.to_ascii_lowercase(), orientation)
                    .is_some()
            {
                return Err(invalid("expected unique render mesh names"));
            }
        }
        let geometry = pc_model_geometry(&self.mdl)?;
        let trees = controller_trees(geometry)?;
        let mut edits = Vec::with_capacity(targets.len());
        for node in &trees[0].nodes {
            let name = node.name.to_ascii_lowercase();
            let Some(&orientation) = targets.get(&name) else {
                continue;
            };
            if node.flags & 0x20 == 0 || node.flags & 0x200 != 0 {
                return Err(invalid(
                    "orientation controller target must be a render mesh",
                ));
            }
            let data = &geometry[node.data.clone()];
            let mut rows = geometry[node.rows.clone()].chunks_exact(CONTROLLER_SIZE);
            let row = rows
                .find(|row| row[..4] == 20_u32.to_le_bytes())
                .ok_or_else(|| invalid("render mesh has no orientation controller"))?;
            let [time, values] = controller_data_spans(row)?;
            if row[6..8] != 1_u16.to_le_bytes()
                || row[12] != 4
                || !data.get(time.clone()).is_some_and(|time| {
                    time == 0_f32.to_le_bytes() || time == (-0_f32).to_le_bytes()
                })
                || data.get(values.clone()).is_none()
                || rows.any(|row| row[..4] == 20_u32.to_le_bytes())
            {
                return Err(invalid(
                    "expected one floating-point orientation row at time zero",
                ));
            }
            let overlaps = |span: Range<usize>| span.start < values.end && values.start < span.end;
            if overlaps(time) {
                return Err(invalid("orientation values overlap their key time"));
            }
            for other in geometry[node.rows.clone()].chunks_exact(CONTROLLER_SIZE) {
                if !std::ptr::eq(other, row)
                    && controller_data_spans(other)?.into_iter().any(overlaps)
                {
                    return Err(invalid("orientation values overlap another controller"));
                }
            }
            edits.push((
                name,
                MDL_PREAMBLE + node.data.start + values.start,
                orientation,
            ));
        }
        for (name, _, _) in &edits {
            if targets.remove(name).is_none() {
                return Err(invalid("ambiguous render mesh orientation target"));
            }
        }
        if !targets.is_empty() {
            return Err(invalid("render mesh orientation target not found"));
        }
        for (_, offset, orientation) in edits {
            floats(&mut self.mdl, offset, &orientation);
        }
        Ok(())
    }

    /// Restore the native controller halfword and trailing bytes from a source MDL.
    ///
    /// Both models must use the same PC edition, names, ordered trees and clips,
    /// and byte-identical controller data and record shapes. Physical node placement
    /// and node IDs may differ. The MDX and all other MDL fields are left untouched.
    pub fn with_source_controller_metadata(mut self, source_mdl: &[u8]) -> Result<Self> {
        let target = pc_model_geometry(&self.mdl)?;
        let source = pc_model_geometry(source_mdl)?;
        let mut tables = Vec::new();
        match_controllers(target, source, |_, a, b| {
            if target[a.data] != source[b.data] {
                return Err(invalid(
                    "controller metadata requires unchanged controller data and records",
                ));
            }
            tables.push((a.rows, b.rows));
            Ok(())
        })?;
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

    /// Apply controller data from an edited rebuild to this original MDL.
    ///
    /// The original keeps its offsets, controller metadata and MDX. Both
    /// MDLs must have the same edition, ordered node and clip trees, and
    /// controller record shapes. Static pose changes are rejected because
    /// they also affect node transforms and may affect bounds or bind poses.
    pub fn apply_controller_data_from(&mut self, rebuilt_mdl: &[u8]) -> Result<()> {
        let target = pc_model_geometry(&self.mdl)?;
        let rebuilt = pc_model_geometry(rebuilt_mdl)?;
        let mut edits = Vec::new();
        match_controllers(target, rebuilt, |geometry, a, b| {
            let target_data = &target[a.data.clone()];
            let source_data = &rebuilt[b.data.clone()];
            if geometry && a.pose != b.pose {
                return Err(invalid(
                    "controller data editing requires unchanged static poses",
                ));
            }
            for row in target[a.rows].chunks_exact(CONTROLLER_SIZE) {
                let static_pose = geometry && matches!(read_word(row, 0)?, 8 | 20 | 36);
                for range in controller_data_spans(row)? {
                    let before = target_data.get(range.clone());
                    let after = source_data.get(range.clone());
                    let (Some(before), Some(after)) = (before, after) else {
                        return Err(invalid("invalid controller data span"));
                    };
                    if before != after {
                        if static_pose {
                            return Err(invalid(
                                "controller data editing requires unchanged static poses",
                            ));
                        }
                        edits.push((a.data.start + range.start..a.data.start + range.end, after));
                    }
                }
            }
            Ok(())
        })?;
        for (target, bytes) in edits {
            self.mdl[MDL_PREAMBLE + target.start..MDL_PREAMBLE + target.end].copy_from_slice(bytes);
        }
        Ok(())
    }
}

fn controller_data_spans(row: &[u8]) -> Result<[Range<usize>; 2]> {
    let kind = read_word(row, 0)?;
    let word = |at| usize::from(u16::from_le_bytes([row[at], row[at + 1]]));
    let rows = word(6);
    let columns = match row[12] {
        2 if kind == 20 => 1,
        columns if columns & 0x10 != 0 => (usize::from(columns & !0x10) * 3).max(1),
        columns => usize::from(columns).max(1),
    };
    let start = word(10) * 4;
    let time = word(8) * 4;
    Ok([time..time + rows * 4, start..start + rows * columns * 4])
}

fn match_controllers<'a>(
    target: &'a [u8],
    source: &'a [u8],
    mut visit: impl FnMut(bool, ControllerNode<'a>, ControllerNode<'a>) -> Result<()>,
) -> Result<()> {
    if target[..8] != source[..8] {
        return Err(invalid(
            "controller data and metadata require the same PC edition",
        ));
    }
    let target_trees = controller_trees(target)?;
    let source_trees = controller_trees(source)?;
    if target_trees.len() != source_trees.len() {
        return Err(invalid(
            "controller data and metadata require matching animation clips",
        ));
    }
    for (index, (target_tree, source_tree)) in
        target_trees.into_iter().zip(source_trees).enumerate()
    {
        if !target_tree.name.eq_ignore_ascii_case(source_tree.name)
            || target_tree.nodes.len() != source_tree.nodes.len()
        {
            return Err(invalid(
                "controller data and metadata require matching model and clip trees",
            ));
        }
        for (a, b) in target_tree.nodes.into_iter().zip(source_tree.nodes) {
            if a.parent != b.parent || a.flags != b.flags || !a.name.eq_ignore_ascii_case(b.name) {
                return Err(invalid(
                    "controller data and metadata require matching node paths and types",
                ));
            }
            if a.rows.len() != b.rows.len()
                || target[a.rows.clone()]
                    .chunks_exact(CONTROLLER_SIZE)
                    .zip(source[b.rows.clone()].chunks_exact(CONTROLLER_SIZE))
                    .any(|(target, source)| {
                        target[..4] != source[..4] || target[6..13] != source[6..13]
                    })
            {
                return Err(invalid(
                    "controller data and metadata require unchanged record shapes",
                ));
            }
            visit(index == 0, a, b)?;
        }
    }
    Ok(())
}

struct ControllerTree<'a> {
    name: &'a str,
    nodes: Vec<ControllerNode<'a>>,
}

struct ControllerNode<'a> {
    name: &'a str,
    parent: Option<usize>,
    flags: u16,
    pose: &'a [u8],
    rows: Range<usize>,
    data: Range<usize>,
}

fn controller_trees(image: &[u8]) -> Result<Vec<ControllerTree<'_>>> {
    let names = names(image)?;
    let mut trees = Vec::new();
    for (name, root) in model_scopes(image)? {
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
                pose: &image[offset + 16..offset + 44],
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
