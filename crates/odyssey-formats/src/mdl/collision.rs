//! Collision geometry and the explicit bounding volume tree stored in a tile MDL.

use super::{floats, invalid, word, Result, Vertex};

const NODE_SIZE: usize = 40;

/// A non-rendering mesh with one surface ID per triangle.
/// Tree entry zero is the root. Child and face indices are zero-based.
#[derive(Clone, Copy, Debug)]
pub struct AabbTileMesh<'a> {
    pub node_name: &'a str,
    pub vertices: &'a [Vertex],
    pub triangles: &'a [[u16; 3]],
    pub surfaces: &'a [u32],
    pub tree: &'a [AabbEntry],
}

#[derive(Clone, Copy, Debug)]
pub struct AabbEntry {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub kind: AabbKind,
    pub plane: i32,
}

#[derive(Clone, Copy, Debug)]
pub enum AabbKind {
    Branch { left: usize, right: usize },
    Face(usize),
}

impl AabbTileMesh<'_> {
    pub(super) fn validate(&self) -> Result<()> {
        if self.surfaces.len() != self.triangles.len()
            || self.tree.len() != self.triangles.len() * 2 - 1
        {
            return Err(invalid(
                "expected one surface and one AABB leaf per collision face",
            ));
        }
        let mut visited = vec![false; self.tree.len()];
        let mut faces = vec![false; self.triangles.len()];
        let mut stack = vec![0];
        while let Some(index) = stack.pop() {
            let node = self
                .tree
                .get(index)
                .ok_or_else(|| invalid("AABB child index out of range"))?;
            if std::mem::replace(&mut visited[index], true) {
                return Err(invalid("AABB tree contains a repeated node"));
            }
            if (0..3).any(|axis| {
                !node.min[axis].is_finite()
                    || !node.max[axis].is_finite()
                    || node.min[axis] > node.max[axis]
            }) {
                return Err(invalid("AABB node needs finite, ordered bounds"));
            }
            let contains = |p: [f32; 3]| {
                (0..3).all(|axis| node.min[axis] <= p[axis] && p[axis] <= node.max[axis])
            };
            match node.kind {
                AabbKind::Branch { left, right } => {
                    for child in [left, right] {
                        let bounds = self
                            .tree
                            .get(child)
                            .ok_or_else(|| invalid("AABB child index out of range"))?;
                        if !contains(bounds.min) || !contains(bounds.max) {
                            return Err(invalid("AABB child bounds escape their parent"));
                        }
                        stack.push(child);
                    }
                }
                AabbKind::Face(face) => {
                    let triangle = self
                        .triangles
                        .get(face)
                        .ok_or_else(|| invalid("AABB face index out of range"))?;
                    if std::mem::replace(&mut faces[face], true) {
                        return Err(invalid("AABB tree repeats a collision face"));
                    }
                    for &vertex in triangle {
                        let vertex = self
                            .vertices
                            .get(usize::from(vertex))
                            .ok_or_else(|| invalid("collision vertex index out of range"))?;
                        if !contains(vertex.position)
                            && !contains_rounded_leaf(node, vertex.position)
                        {
                            return Err(invalid("collision face escapes its AABB leaf"));
                        }
                    }
                }
            }
        }
        if !visited.iter().all(|&seen| seen) || !faces.iter().all(|&seen| seen) {
            return Err(invalid(
                "AABB tree must cover every node and collision face",
            ));
        }
        Ok(())
    }

    pub(super) fn section_size(&self) -> usize {
        4 + self.tree.len() * NODE_SIZE
    }

    pub(super) fn write(&self, output: &mut [u8], pointer: usize) {
        let start = pointer + 4;
        let offset = |index| start + index * NODE_SIZE;
        word(output, pointer, start as u32);
        for (index, node) in self.tree.iter().enumerate() {
            let row = offset(index);
            floats(output, row, &node.min);
            floats(output, row + 12, &node.max);
            match node.kind {
                AabbKind::Branch { left, right } => {
                    word(output, row + 24, offset(left) as u32);
                    word(output, row + 28, offset(right) as u32);
                    word(output, row + 32, u32::MAX);
                }
                AabbKind::Face(face) => word(output, row + 32, face as u32),
            }
            word(output, row + 36, node.plane as u32);
        }
    }
}

fn contains_rounded_leaf(node: &AabbEntry, point: [f32; 3]) -> bool {
    (0..3).all(|axis| {
        let coordinate = point[axis];
        let (bound, direction) = if coordinate < node.min[axis] {
            (node.min[axis], -1.0)
        } else if coordinate > node.max[axis] {
            (node.max[axis], 1.0)
        } else {
            return coordinate.is_finite();
        };
        // Original PC tiles can store leaf bounds rounded to four decimals.
        // Round the half-step boundary to the same float precision as the vertex.
        let center = (f64::from(bound) * 10_000.0).round() / 10_000.0;
        let edge = (center + direction * 0.00005) as f32;
        center as f32 == bound && (coordinate - edge) * direction as f32 <= 0.0
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdl::{
        encode_animated_tile_hierarchy_with_collision_options, encode_static_tile_with_aabb,
        Edition, TileCollisionOptions, TileHierarchy, TileMeshAppearance, TileMeshProperties,
        TileMeshTransform, MDL_PREAMBLE,
    };

    #[test]
    fn collision_channels_and_pose_are_opt_in_in_both_editions() {
        let positions = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
        let uvs = [[-0.0_f32, 0.25], [0.75, -0.5], [1.5, 1.]];
        for edition in [Edition::K1, Edition::K2] {
            let vertices = std::array::from_fn::<_, 3, _>(|index| Vertex {
                position: positions[index],
                normal: [0., 0., 1.],
                uv: uvs[index],
            });
            let mesh = AabbTileMesh {
                node_name: "collision",
                vertices: &vertices,
                triangles: &[[0, 1, 2]],
                surfaces: &[4],
                tree: &[AabbEntry {
                    min: [0.; 3],
                    max: [1., 1., 0.],
                    kind: AabbKind::Face(0),
                    plane: 0,
                }],
            };
            let encode = |collision, options| {
                encode_animated_tile_hierarchy_with_collision_options(
                    edition,
                    "sample",
                    &[],
                    Some(collision),
                    &[],
                    &[],
                    TileHierarchy::default(),
                    &[],
                    &[],
                    &[],
                    &[],
                    &[],
                    TileMeshProperties::default(),
                    &[],
                    options,
                )
            };
            let original = encode_static_tile_with_aabb(edition, "sample", &[], &mesh).unwrap();
            let default = encode(&mesh, TileCollisionOptions::default()).unwrap();
            assert_eq!(default.mdl, original.mdl);
            assert_eq!(default.mdx, original.mdx);
            assert_eq!(default.mdx.len(), 4 * 24);

            let with_uv = encode(&mesh, TileCollisionOptions::with_uv1()).unwrap();
            let word_at = |offset| {
                u32::from_le_bytes(with_uv.mdl[offset..offset + 4].try_into().unwrap()) as usize
            };
            let root = MDL_PREAMBLE + word_at(MDL_PREAMBLE + 40);
            let child_table = MDL_PREAMBLE + word_at(root + 44);
            let header = MDL_PREAMBLE + word_at(child_table) + 80;
            assert_eq!(word_at(header + 252), 32);
            assert_eq!(word_at(header + 256), 0x23);
            assert_eq!(word_at(header + 272), 24);
            assert_eq!(with_uv.mdx.len(), 4 * 32);
            for (row, uv) in with_uv.mdx.chunks_exact(32).zip(uvs) {
                assert_eq!(&row[24..32], &uv.map(f32::to_le_bytes).concat());
            }

            let transform = TileMeshTransform {
                mesh_index: 0,
                position: [1.5, -2.25, 0.125],
                orientation: [0., 0., 0., 1.],
                scale: Some(1.),
            };
            let appearance = TileMeshAppearance {
                mesh_index: 0,
                alpha: Some(0.5),
                self_illumination: Some([0.125, 0.5, 0.875]),
            };
            let posed = encode_animated_tile_hierarchy_with_collision_options(
                edition,
                "sample",
                &[],
                Some(&mesh),
                &[],
                &[],
                TileHierarchy::default(),
                &[],
                &[],
                &[],
                &[],
                &[],
                TileMeshProperties {
                    transforms: &[transform],
                    ..Default::default()
                },
                &[appearance],
                TileCollisionOptions::with_uv1(),
            )
            .unwrap();
            assert_eq!(posed.mdx, with_uv.mdx);
            let node = header - 80;
            let word_at = |offset| {
                u32::from_le_bytes(posed.mdl[offset..offset + 4].try_into().unwrap()) as usize
            };
            let position_bits = transform.position.map(f32::to_le_bytes).concat();
            assert_eq!(&posed.mdl[node + 16..node + 28], position_bits);
            assert_eq!(word_at(node + 60), 5);
            let records = MDL_PREAMBLE + word_at(node + 56);
            assert_eq!(
                [0, 1, 2, 3, 4].map(|i| word_at(records + i * 16)),
                [8, 20, 132, 36, 100]
            );
            let data = MDL_PREAMBLE + word_at(node + 68);
            assert_eq!(&posed.mdl[data + 4..data + 16], position_bits);

            let rendered = encode(
                &mesh,
                TileCollisionOptions {
                    uv1: true,
                    render: true,
                },
            )
            .unwrap();
            assert_eq!(rendered.mdx, with_uv.mdx);
            let changed: Vec<_> = with_uv
                .mdl
                .iter()
                .zip(&rendered.mdl)
                .enumerate()
                .filter_map(|(offset, (old, new))| (old != new).then_some((offset, *old, *new)))
                .collect();
            assert_eq!(changed, [(header + 313, 0, 1)]);

            let mut invalid_vertices = vertices;
            invalid_vertices[0].uv[0] = f32::NAN;
            let invalid = AabbTileMesh {
                vertices: &invalid_vertices,
                ..mesh
            };
            assert!(encode(&invalid, TileCollisionOptions::with_uv1()).is_err());
        }
    }
}
