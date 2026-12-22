use std::collections::HashSet;
use std::io::Result;

use super::invalid;

pub(super) const MODEL_HEADER: usize = 196;
pub(super) const NODE_HEADER: usize = 80;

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
