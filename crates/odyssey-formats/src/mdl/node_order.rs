use std::collections::{HashMap, HashSet};
use std::io::Result;

use super::wire::{
    model_scopes, names, offsets, read_word, text_field, walk_nodes, MAX_NODE_ID, MODEL_HEADER,
};
use super::{invalid, pc_model_geometry, short, word, ModelBytes, MDL_PREAMBLE};

impl ModelBytes {
    /// Retain a standalone source MDL's geometry and animation node numbering.
    ///
    /// The source and rebuilt model need identical case-sensitive names, node
    /// types, and named paths in the geometry and clips. Child links follow
    /// the source sibling order. The writer repacks the name
    /// strings in index order for tools that read them sequentially. Node
    /// records stay at their rebuilt offsets. Linked supermodels use inherited
    /// node IDs and are outside this operation.
    pub fn with_source_node_numbering(mut self, source_mdl: &[u8]) -> Result<Self> {
        let target = pc_model_geometry(&self.mdl)?;
        let source = pc_model_geometry(source_mdl)?;
        if target[..8] != source[..8] {
            return Err(invalid("node order requires the same PC edition"));
        }
        for image in [target, source] {
            let parent = text_field(image, 136, 32)?;
            if !parent.is_empty() && !parent.eq_ignore_ascii_case("null") {
                return Err(invalid("node order requires standalone models"));
            }
        }
        let target_names = names(target)?;
        let source_names = names(source)?;
        if source_names.len() != target_names.len()
            || source_names.iter().copied().collect::<HashSet<_>>().len() != source_names.len()
            || target_names.iter().copied().collect::<HashSet<_>>().len() != target_names.len()
        {
            return Err(invalid("node order requires matching unique name tables"));
        }
        let target_scopes = model_scopes(target)?;
        let source_scopes = model_scopes(source)?;
        if target_scopes.len() != source_scopes.len() {
            return Err(invalid("node order requires matching animation clips"));
        }
        let name_table = read_word(target, 184)?;
        if name_table < MODEL_HEADER {
            return Err(invalid("invalid rebuilt model name table offset"));
        }
        let name_start = name_table + 4 * target_names.len();
        let mut name_end = name_start;
        for (name, offset) in target_names
            .iter()
            .zip(offsets(target, 184, MAX_NODE_ID + 1)?)
        {
            if offset != name_end {
                return Err(invalid(
                    "expected a rebuilt model with contiguous ordered names",
                ));
            }
            name_end += name.len() + 1;
        }
        let mut rewrites = Vec::new();
        let mut child_links = Vec::new();
        for (index, ((target_name, target_root), (source_name, source_root))) in
            target_scopes.into_iter().zip(source_scopes).enumerate()
        {
            let mut target_nodes = numbered_nodes(target, target_root, &target_names)?;
            let source_nodes = numbered_nodes(source, source_root, &source_names)?;
            if target_name != source_name
                || target_nodes.len() != source_nodes.len()
                || (index == 0 && target_nodes.len() != target_names.len())
            {
                return Err(invalid("node order requires matching model and clip trees"));
            }
            let order: HashMap<_, _> = source_nodes
                .iter()
                .enumerate()
                .map(|(position, node)| (node.name, position))
                .collect();
            target_nodes
                .sort_unstable_by_key(|node| order.get(node.name).copied().unwrap_or(usize::MAX));
            let mut child_tables = HashMap::new();
            for (a, b) in target_nodes.into_iter().zip(source_nodes) {
                if a.parent != b.parent
                    || a.flags != b.flags
                    || a.name != b.name
                    || a.child_count != b.child_count
                {
                    return Err(invalid("node order requires matching node paths and types"));
                }
                if a.offset < name_end {
                    return Err(invalid(
                        "node order requires disjoint name and node regions",
                    ));
                }
                rewrites.push((a.offset, b.id));
                if let Some(parent) = a.parent {
                    let link: &mut usize = child_tables
                        .get_mut(parent)
                        .ok_or_else(|| invalid("model parent has no child table"))?;
                    if read_word(target, *link)? != a.offset {
                        child_links.push((*link, a.offset));
                    }
                    *link += 4;
                }
                if a.child_count != 0 {
                    if a.child_table < name_end {
                        return Err(invalid("overlapping model child and name tables"));
                    }
                    child_tables.insert(a.name, a.child_table);
                }
            }
        }
        let mut strings = Vec::with_capacity(name_end - name_start);
        let mut pointers = Vec::with_capacity(source_names.len());
        for name in source_names {
            pointers.push(name_start + strings.len());
            strings.extend_from_slice(name.as_bytes());
            strings.push(0);
        }
        if strings.len() != name_end - name_start {
            return Err(invalid("node order requires an unchanged name pool size"));
        }
        let output = &mut self.mdl[MDL_PREAMBLE..];
        output[name_start..name_end].copy_from_slice(&strings);
        for (index, offset) in pointers.into_iter().enumerate() {
            word(output, name_table + 4 * index, offset as u32);
        }
        for (offset, id) in rewrites {
            short(output, offset + 2, id);
            short(output, offset + 4, id);
        }
        for (link, node) in child_links {
            word(output, link, node as u32);
        }
        Ok(self)
    }
}

struct NumberedNode<'a> {
    offset: usize,
    parent: Option<&'a str>,
    name: &'a str,
    flags: u16,
    id: u16,
    child_table: usize,
    child_count: usize,
}

fn numbered_nodes<'a>(
    image: &[u8],
    root: usize,
    names: &[&'a str],
) -> Result<Vec<NumberedNode<'a>>> {
    let mut nodes = Vec::new();
    let mut positions = HashMap::new();
    let mut ids = HashSet::new();
    walk_nodes(image, root, names.len(), |offset, parent, bytes| {
        let [flags, id, name_index] =
            [0, 2, 4].map(|at| u16::from_le_bytes([bytes[at], bytes[at + 1]]));
        let name = *names
            .get(usize::from(name_index))
            .filter(|_| id == name_index && ids.insert(id))
            .ok_or_else(|| invalid("node order requires unique local IDs and name indices"))?;
        let parent = parent.map(|parent| positions[&parent]);
        positions.insert(offset, name);
        nodes.push(NumberedNode {
            offset,
            parent,
            name,
            flags,
            id,
            child_table: read_word(bytes, 44)?,
            child_count: read_word(bytes, 48)?,
        });
        Ok(())
    })?;
    Ok(nodes)
}
