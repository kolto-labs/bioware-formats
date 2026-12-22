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
