use std::collections::{HashMap, HashSet};
use std::io::Result;

use super::{invalid, pc_model_geometry, resref, short, word, ModelBytes, MDL_PREAMBLE};

const MODEL_HEADER: usize = 196;
const NODE_HEADER: usize = 80;
const MAX_NODE_ID: usize = i16::MAX as usize;

impl ModelBytes {
    /// Bind a newly encoded model to the supplied same-edition PC binary supermodel.
    ///
    /// The child keeps its local name indices and MDX bytes. Geometry and animation
    /// node IDs are synchronized with the parent model, including when that parent
    /// already inherits from another model.
    ///
    /// # Errors
    ///
    /// Returns invalid input for malformed or mismatched models, existing child
    /// bindings, ambiguous names in a branch, or node IDs outside the PC range.
    pub fn with_supermodel(mut self, resource: &str, supermodel: &[u8]) -> Result<Self> {
        let child = pc_model_geometry(&self.mdl)?;
        let parent = pc_model_geometry(supermodel)?;
        let child_name = text_field(child, 8, 32)?;
        let ancestor = text_field(parent, 136, 32)?;
        if !resref(resource)
            || resource.eq_ignore_ascii_case("null")
            || !resource.eq_ignore_ascii_case(text_field(parent, 8, 32)?)
            || resource.eq_ignore_ascii_case(child_name)
            || ancestor.eq_ignore_ascii_case(resource)
            || ancestor.eq_ignore_ascii_case(child_name)
        {
            return Err(invalid("invalid supermodel resource or cyclic model link"));
        }
        if child[..8] != parent[..8] || !text_field(child, 136, 32)?.eq_ignore_ascii_case("null") {
            return Err(invalid(
                "expected an unbound child and a same-edition supermodel",
            ));
        }

        let child_names = names(child)?;
        let parent_names = names(parent)?;
        let child_nodes = nodes(child, read_word(child, 40)?, &child_names)?;
        let parent_nodes = nodes(parent, read_word(parent, 40)?, &parent_names)?;
        let parent_count = read_word(parent, 44)?;
        let local_count = read_word(child, 44)?;
        if local_count != child_nodes.len()
            || parent_count < parent_nodes.len()
            || parent_count > MAX_NODE_ID
            || child_nodes.iter().any(|node| {
                node.id != node.name_index || usize::from(node.name_index) >= local_count
            })
            || parent_nodes
                .iter()
                .any(|node| usize::from(node.id) >= parent_count)
        {
            return Err(invalid("invalid geometry or inherited node count"));
        }
        let initial_count = parent_count + 1;
        let total_count = initial_count + local_count;
        if total_count > MAX_NODE_ID + 1 {
            return Err(invalid("too many inherited node slots"));
        }

        let bindings = synchronize(&child_nodes, &parent_nodes, initial_count)?;
        let mut edits = child_nodes
            .iter()
            .map(|node| (node.offset, bindings[&node.name_index]))
            .collect::<Vec<_>>();
        for header in offsets(child, 88)? {
            let animation = child
                .get(header..)
                .filter(|_| header >= MODEL_HEADER)
                .ok_or_else(|| invalid("invalid animation header offset"))?;
            if read_word(animation, 44)? != local_count {
                return Err(invalid("animation does not match the local geometry count"));
            }
            let root = read_word(animation, 40)?;
            for node in nodes(child, root, &child_names)? {
                let id = bindings
                    .get(&node.name_index)
                    .ok_or_else(|| invalid("animation node has no local geometry binding"))?;
                edits.push((node.offset, *id));
            }
        }

        let child = &mut self.mdl[MDL_PREAMBLE..];
        word(child, 44, total_count as u32);
        child[136..168].fill(0);
        child[136..136 + resource.len()].copy_from_slice(resource.as_bytes());
        for (offset, id) in edits {
            short(child, offset + 2, id);
        }
        Ok(self)
    }
}

struct Node<'a> {
    offset: usize,
    parent: Option<usize>,
    name: &'a str,
    name_index: u16,
    id: u16,
}

fn synchronize(
    child: &[Node<'_>],
    parent: &[Node<'_>],
    initial_count: usize,
) -> Result<HashMap<u16, u16>> {
    let mut siblings = HashMap::new();
    let mut reserved = HashSet::new();
    for node in parent {
        if siblings
            .insert((node.parent, node.name.to_ascii_lowercase()), node)
            .is_some()
            || !reserved.insert(node.id)
        {
            return Err(invalid("ambiguous supermodel node names or IDs"));
        }
    }
    let mut next_id = reserved
        .into_iter()
        .map(usize::from)
        .max()
        .unwrap_or_default()
        + 1;

    // Both trees are in preorder. A miss cannot match below that branch.
    let mut matched = HashMap::from([(child[0].offset, parent[0].offset)]);
    let mut bindings = HashMap::from([(child[0].name_index, parent[0].id)]);
    let mut assigned = HashSet::from([parent[0].id]);
    for node in &child[1..] {
        let matched_parent = node.parent.and_then(|offset| matched.get(&offset).copied());
        let id = if let Some(offset) = matched_parent {
            if let Some(inherited) = siblings.get(&(Some(offset), node.name.to_ascii_lowercase())) {
                matched.insert(node.offset, inherited.offset);
                inherited.id
            } else {
                let id = next_id as u16;
                next_id += 1;
                id
            }
        } else {
            (initial_count + usize::from(node.name_index)) as u16
        };
        if usize::from(id) > MAX_NODE_ID
            || !assigned.insert(id)
            || bindings.insert(node.name_index, id).is_some()
        {
            return Err(invalid("conflicting or out-of-range supermodel node IDs"));
        }
    }
    Ok(bindings)
}

fn names(image: &[u8]) -> Result<Vec<&str>> {
    offsets(image, 184)?
        .into_iter()
        .map(|offset| text_field(image, offset, image.len().saturating_sub(offset)))
        .collect()
}

fn nodes<'a>(image: &[u8], root: usize, names: &[&'a str]) -> Result<Vec<Node<'a>>> {
    let mut result = Vec::new();
    let mut pending = vec![(root, None)];
    let mut visited = HashSet::from([root]);
    while let Some((offset, parent)) = pending.pop() {
        let bytes = image
            .get(offset..)
            .filter(|_| offset >= MODEL_HEADER)
            .and_then(|tail| tail.get(..NODE_HEADER))
            .ok_or_else(|| invalid("invalid model node offset"))?;
        let [flags, id, name_index] =
            [0, 2, 4].map(|at| u16::from_le_bytes([bytes[at], bytes[at + 1]]));
        if flags & 1 == 0 || parent.is_some_and(|offset| read_word(bytes, 12).ok() != Some(offset))
        {
            return Err(invalid("invalid model node header or parent"));
        }
        let name = *names
            .get(usize::from(name_index))
            .ok_or_else(|| invalid("invalid model node name index"))?;
        result.push(Node {
            offset,
            parent,
            name,
            name_index,
            id,
        });
        for child in offsets(image, offset + 44)?.into_iter().rev() {
            if visited.len() > MAX_NODE_ID || !visited.insert(child) {
                return Err(invalid("model node graph is not a tree"));
            }
            pending.push((child, Some(offset)));
        }
    }
    Ok(result)
}

fn offsets(image: &[u8], header: usize) -> Result<Vec<usize>> {
    let at = read_word(image, header)?;
    let count = read_word(image, header + 4)?;
    if count != read_word(image, header + 8)? || count > MAX_NODE_ID + 1 {
        return Err(invalid("invalid model offset count"));
    }
    if count == 0 {
        return Ok(Vec::new());
    }
    let bytes = image
        .get(at..)
        .and_then(|tail| tail.get(..count * 4))
        .ok_or_else(|| invalid("truncated model offset table"))?;
    bytes
        .chunks_exact(4)
        .map(|chunk| read_word(chunk, 0))
        .collect()
}

fn read_word(image: &[u8], offset: usize) -> Result<usize> {
    let bytes: [u8; 4] = image
        .get(offset..)
        .and_then(|tail| tail.get(..4))
        .and_then(|word| word.try_into().ok())
        .ok_or_else(|| invalid("truncated model header or offsets"))?;
    Ok(u32::from_le_bytes(bytes) as usize)
}

fn text_field(image: &[u8], offset: usize, width: usize) -> Result<&str> {
    image
        .get(offset..)
        .and_then(|tail| tail.get(..width))
        .and_then(|field| {
            field
                .iter()
                .position(|&byte| byte == 0)
                .map(|end| &field[..end])
        })
        .and_then(|text| std::str::from_utf8(text).ok())
        .ok_or_else(|| invalid("invalid model name"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_animation_ids_by_branch_instead_of_name_table_order() {
        let node = |offset, parent, name, name_index, id| Node {
            offset,
            parent,
            name,
            name_index,
            id,
        };
        let parent = [
            node(10, None, "base", 0, 0),
            node(20, Some(10), "Arm", 1, 5),
            node(30, Some(20), "Mesh", 2, 4),
        ];
        let child = [
            node(10, None, "child", 0, 0),
            node(20, Some(10), "arm", 2, 2),
            node(30, Some(20), "mesh", 3, 3),
            node(40, Some(10), "mesh", 1, 1),
            node(50, Some(40), "prop", 4, 4),
        ];
        let bindings = synchronize(&child, &parent, 10).unwrap();
        assert_eq!(
            bindings,
            HashMap::from([(0, 0), (1, 6), (2, 5), (3, 4), (4, 14)])
        );
    }
}
