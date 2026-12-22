//! Recover the physical MDX placement of a source model without replacing rebuilt vertices.

use std::collections::HashMap;
use std::io::Result;
use std::ops::Range;

use super::wire::{model_scopes, names, read_word, walk_nodes, NODE_HEADER};
use super::{invalid, pc_model_geometry, word, ModelBytes, K1_MODEL_LAYOUT, MDL_PREAMBLE};

const TRIMESH: u16 = 0x20;
const MDX_LENGTH: usize = 176;

impl ModelBytes {
    /// Store rebuilt vertex rows at the source model's MDX offsets.
    ///
    /// The PC edition, named geometry tree, mesh node types, vertex counts,
    /// row strides and channel offsets must match. Source bytes outside the
    /// vertex rows are retained verbatim. The rebuilt MDL is changed only at
    /// the affected MDX pointers and length fields. This operation supports
    /// geometry MDX blocks and rejects mesh nodes in animation scopes.
    pub fn with_source_mdx_layout(mut self, source: &ModelBytes) -> Result<Self> {
        let target_image = checked_pair(&self)?;
        let source_image = checked_pair(source)?;
        if target_image[..8] != source_image[..8] {
            return Err(invalid("MDX layout requires the same PC edition"));
        }

        let mesh_header_size = if read_word(target_image, 0)? == K1_MODEL_LAYOUT[0] as usize {
            332
        } else {
            340
        };
        let mut paths = HashMap::new();
        let target = mesh_blocks(target_image, self.mdx.len(), mesh_header_size, &mut paths)?;
        let donor = mesh_blocks(source_image, source.mdx.len(), mesh_header_size, &mut paths)?;
        if target.len() != donor.len() || target.len() != paths.len() {
            return Err(invalid("MDX layout requires matching geometry node paths"));
        }

        let mut rewrites = Vec::new();
        for (path, (flags, block)) in target {
            let (donor_flags, donor_block) = &donor[&path];
            if flags != *donor_flags {
                return Err(invalid("MDX layout requires matching geometry node types"));
            }
            match (block, donor_block) {
                (Some(block), Some(donor_block)) if block.layout == donor_block.layout => {
                    rewrites.push((block.offset, block.rows, donor_block.rows.clone()));
                }
                (None, None) => {}
                _ => return Err(invalid("MDX layout requires matching mesh vertex channels")),
            }
        }

        let mut output = source.mdx.clone();
        for (at, target_rows, source_rows) in rewrites {
            word(&mut self.mdl, MDL_PREAMBLE + at, source_rows.start as u32);
            output[source_rows].copy_from_slice(&self.mdx[target_rows]);
        }
        word(&mut self.mdl, 8, output.len() as u32);
        word(
            &mut self.mdl,
            MDL_PREAMBLE + MDX_LENGTH,
            output.len() as u32,
        );
        self.mdx = output;
        Ok(self)
    }
}

fn checked_pair(pair: &ModelBytes) -> Result<&[u8]> {
    let image = pc_model_geometry(&pair.mdl)?;
    if read_word(&pair.mdl, 8)? != pair.mdx.len() || read_word(image, MDX_LENGTH)? != pair.mdx.len()
    {
        return Err(invalid("MDX length does not match its model header"));
    }
    Ok(image)
}

struct VertexBlock {
    offset: usize,
    rows: Range<usize>,
    layout: [usize; 14],
}

fn vertex_block(
    node: &[u8],
    node_offset: usize,
    header_size: usize,
    mdx_len: usize,
) -> Result<Option<VertexBlock>> {
    let mesh = node
        .get(NODE_HEADER..NODE_HEADER + header_size)
        .ok_or_else(|| invalid("truncated mesh header"))?;
    let stride = read_word(mesh, 252)?;
    let bitmap = read_word(mesh, 256)?;
    if stride == 0 && bitmap == 0 {
        return Ok(None);
    }
    let count = usize::from(u16::from_le_bytes([mesh[304], mesh[305]]));
    if stride == 0 || bitmap == 0 || count == 0 {
        return Err(invalid("incomplete mesh vertex layout"));
    }
    let start = read_word(mesh, header_size - 8)?;
    let end = stride
        .checked_mul(count)
        .and_then(|size| start.checked_add(size))
        .filter(|&end| end <= mdx_len)
        .ok_or_else(|| invalid("mesh vertex block exceeds its MDX"))?;
    let mut layout = [0; 14];
    layout[0] = count;
    for (slot, field) in layout[1..].iter_mut().zip((252..304).step_by(4)) {
        *slot = read_word(mesh, field)?;
    }

    Ok(Some(VertexBlock {
        offset: node_offset + NODE_HEADER + header_size - 8,
        rows: start..end,
        layout,
    }))
}

type NodePath<'a> = (Option<usize>, &'a str);

fn mesh_blocks<'a>(
    image: &'a [u8],
    mdx_len: usize,
    header_size: usize,
    paths: &mut HashMap<NodePath<'a>, usize>,
) -> Result<HashMap<usize, (u16, Option<VertexBlock>)>> {
    let names = names(image)?;
    let scopes = model_scopes(image)?;
    for &(_, root) in &scopes[1..] {
        walk_nodes(image, root, names.len(), |_, _, bytes| {
            if u16::from_le_bytes([bytes[0], bytes[1]]) & TRIMESH != 0 {
                return Err(invalid("MDX layout does not support animation mesh nodes"));
            }
            Ok(())
        })?;
    }

    let mut offsets = HashMap::new();
    let mut nodes = HashMap::new();
    walk_nodes(image, scopes[0].1, names.len(), |offset, parent, bytes| {
        let flags = u16::from_le_bytes([bytes[0], bytes[1]]);
        let index = usize::from(u16::from_le_bytes([bytes[4], bytes[5]]));
        let name = *names
            .get(index)
            .ok_or_else(|| invalid("invalid MDX node name index"))?;
        let parent = parent.map(|parent| offsets[&parent]);
        let next_id = paths.len();
        let path = *paths.entry((parent, name)).or_insert(next_id);
        offsets.insert(offset, path);
        let block = if flags & TRIMESH != 0 {
            vertex_block(bytes, offset, header_size, mdx_len)?
        } else {
            None
        };
        if nodes.insert(path, (flags, block)).is_some() {
            return Err(invalid("duplicate MDX node path"));
        }
        Ok(())
    })?;
    let mut ranges: Vec<_> = nodes
        .values()
        .filter_map(|(_, block)| block.as_ref())
        .collect();
    ranges.sort_unstable_by_key(|block| block.rows.start);
    if ranges
        .windows(2)
        .any(|pair| pair[0].rows.end > pair[1].rows.start)
    {
        return Err(invalid("overlapping MDX vertex blocks"));
    }
    Ok(nodes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdl::{encode_static_mesh, Edition, Vertex};

    fn sample(edition: Edition, normal: [f32; 3]) -> ModelBytes {
        let vertices = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]].map(|position| Vertex {
            position,
            normal,
            uv: [0.; 2],
        });
        encode_static_mesh(edition, "room", "stone", &vertices, &[[0, 1, 2]]).unwrap()
    }

    fn pointer(pair: &ModelBytes, edition: Edition) -> usize {
        let image = checked_pair(pair).unwrap();
        let size = if edition == Edition::K1 { 332 } else { 340 };
        let nodes = mesh_blocks(image, pair.mdx.len(), size, &mut HashMap::new()).unwrap();
        MDL_PREAMBLE
            + nodes
                .values()
                .find_map(|(_, block)| block.as_ref().map(|block| block.offset))
                .unwrap()
    }

    #[test]
    fn preserves_source_mdx_gaps_with_edited_vertices_in_both_editions() {
        for edition in [Edition::K1, Edition::K2] {
            let mut donor = sample(edition, [0., 0., 1.]);
            let pointer = pointer(&donor, edition);
            let donor_prefix = [1, 4, 7, 0, 3, 0, 2, 5];
            donor.mdx.splice(..0, donor_prefix);
            donor.mdx.extend([0x80, 0x45]);
            word(&mut donor.mdl, pointer, donor_prefix.len() as u32);
            word(&mut donor.mdl, 8, donor.mdx.len() as u32);
            word(
                &mut donor.mdl,
                MDL_PREAMBLE + MDX_LENGTH,
                donor.mdx.len() as u32,
            );

            let target = sample(edition, [0., 1., 0.]);
            let rebuilt_vertices = target.mdx[..96].to_vec();
            let placed = target.with_source_mdx_layout(&donor).unwrap();
            assert_eq!(read_word(&placed.mdl, pointer).unwrap(), donor_prefix.len());
            assert_eq!(placed.mdx[..8], donor_prefix);
            assert_eq!(placed.mdx[8..104], rebuilt_vertices);
            assert_eq!(placed.mdx[104..], donor.mdx[104..]);

            let mut bad = donor;
            word(&mut bad.mdl, pointer, u32::MAX);
            assert!(sample(edition, [0., 0., 1.])
                .with_source_mdx_layout(&bad)
                .is_err());
        }
    }
}
