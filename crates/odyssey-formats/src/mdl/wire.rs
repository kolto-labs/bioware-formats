use std::collections::{HashMap, HashSet};
use std::io::Result;

use super::invalid;

pub(super) const MODEL_HEADER: usize = 196;
pub(super) const NODE_HEADER: usize = 80;
pub(super) const MAX_NODE_ID: usize = i16::MAX as usize;

pub(super) fn walk_nodes(
    image: &[u8],
    root: usize,
    limit: usize,
    mut visit: impl FnMut(usize, Option<usize>, &[u8]) -> Result<()>,
) -> Result<usize> {
    let mut pending = vec![(root, None)];
    let mut visited = HashSet::from([root]);
    while let Some((offset, parent)) = pending.pop() {
        let bytes = image
            .get(offset..)
            .filter(|bytes| offset >= MODEL_HEADER && bytes.len() >= NODE_HEADER)
            .ok_or_else(|| invalid("invalid model node offset"))?;
        let flags = u16::from_le_bytes([bytes[0], bytes[1]]);
        if flags & 1 == 0 || parent.is_some_and(|parent| read_word(bytes, 12).ok() != Some(parent))
        {
            return Err(invalid("invalid model node header or parent"));
        }
        visit(offset, parent, bytes)?;
        for child in offsets(image, offset + 44, limit)?.rev() {
            if visited.len() >= limit || !visited.insert(child) {
                return Err(invalid("model node graph is not a tree"));
            }
            pending.push((child, Some(offset)));
        }
    }
    Ok(visited.len())
}

pub(super) fn offsets(
    image: &[u8],
    header: usize,
    limit: usize,
) -> Result<impl DoubleEndedIterator<Item = usize> + '_> {
    let at = read_word(image, header)?;
    let count = read_word(image, header + 4)?;
    if count != read_word(image, header + 8)? || count > limit {
        return Err(invalid("invalid model offset count"));
    }
    let bytes = if count == 0 {
        &[]
    } else {
        image
            .get(at..)
            .and_then(|tail| tail.get(..count * 4))
            .ok_or_else(|| invalid("truncated model offset table"))?
    };
    Ok(bytes
        .chunks_exact(4)
        .map(|word| u32::from_le_bytes(word.try_into().unwrap()) as usize))
}

pub(super) fn read_word(image: &[u8], offset: usize) -> Result<usize> {
    let bytes: [u8; 4] = image
        .get(offset..)
        .and_then(|tail| tail.get(..4))
        .and_then(|word| word.try_into().ok())
        .ok_or_else(|| invalid("truncated model header or offsets"))?;
    Ok(u32::from_le_bytes(bytes) as usize)
}

pub(super) fn names(image: &[u8]) -> Result<Vec<&str>> {
    offsets(image, 184, MAX_NODE_ID + 1)?
        .map(|offset| text_field(image, offset, image.len().saturating_sub(offset)))
        .collect()
}

pub(super) fn text_field(image: &[u8], offset: usize, width: usize) -> Result<&str> {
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

/// The base geometry first, followed by the model's animation clips.
pub(super) fn model_scopes(image: &[u8]) -> Result<Vec<(&str, usize)>> {
    std::iter::once(0)
        .chain(offsets(image, 88, MAX_NODE_ID + 1)?)
        .enumerate()
        .map(|(index, header)| {
            let scope = image
                .get(header..)
                .filter(|_| index == 0 || header >= MODEL_HEADER)
                .ok_or_else(|| invalid("invalid animation header offset"))?;
            Ok((text_field(scope, 8, 32)?, read_word(scope, 40)?))
        })
        .collect()
}

pub(super) type NodePath<'a> = (Option<usize>, &'a str);

pub(super) fn geometry_paths<'a>(
    image: &'a [u8],
    paths: &mut HashMap<NodePath<'a>, usize>,
) -> Result<HashMap<usize, (usize, u16)>> {
    let names = names(image)?;
    let mut offsets = HashMap::new();
    let mut nodes = HashMap::new();
    walk_nodes(
        image,
        read_word(image, 40)?,
        names.len(),
        |offset, parent, bytes| {
            let flags = u16::from_le_bytes([bytes[0], bytes[1]]);
            let index = usize::from(u16::from_le_bytes([bytes[4], bytes[5]]));
            let name = *names
                .get(index)
                .ok_or_else(|| invalid("invalid geometry node name index"))?;
            let parent = parent.map(|parent| offsets[&parent]);
            let next_id = paths.len();
            let path = *paths.entry((parent, name)).or_insert(next_id);
            offsets.insert(offset, path);
            if nodes.insert(path, (offset, flags)).is_some() {
                return Err(invalid("duplicate geometry node path"));
            }
            Ok(())
        },
    )?;
    Ok(nodes)
}
