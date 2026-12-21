use super::{floats, invalid, word, Result, StaticTileMesh, Vertex};

/// Native vertex count across both sides of one PC Odyssey blade node.
pub const LIGHTSABER_VERTEX_COUNT: usize = 176;

const HEADER_SIZE: usize = 20;

/// Dedicated blade render data attached to one base mesh.
#[derive(Clone, Copy, Debug)]
pub struct LightsaberMesh<'a> {
    pub mesh_index: usize,
    /// Dedicated positions, normals and UVs in MDL storage order.
    pub vertices: &'a [Vertex],
    /// Native inverted mesh sequence counters (`inv_count` in MDLOps ASCII).
    pub sequence_counters: [u32; 2],
}

impl LightsaberMesh<'_> {
    pub(super) fn validate(self, mesh: &StaticTileMesh<'_>) -> Result<()> {
        if self.vertices.len() != LIGHTSABER_VERTEX_COUNT
            || mesh.vertices.len() != LIGHTSABER_VERTEX_COUNT
            || mesh.lightmap.is_some()
            || !self.vertices.iter().all(|v| {
                v.position
                    .iter()
                    .chain(&v.normal)
                    .chain(&v.uv)
                    .all(|value| value.is_finite())
            })
        {
            return Err(invalid(
                "Lightsaber meshes require 176 base vertices and 176 finite blade vertices without lightmaps",
            ));
        }
        Ok(())
    }

    pub(super) fn size(self) -> usize {
        HEADER_SIZE + 32 * self.vertices.len()
    }

    pub(super) fn write(self, out: &mut [u8], start: usize) {
        let positions = start + HEADER_SIZE;
        let normals = positions + 12 * self.vertices.len();
        let uvs = normals + 12 * self.vertices.len();
        word(out, start, positions as u32);
        word(out, start + 4, uvs as u32);
        word(out, start + 8, normals as u32);
        word(out, start + 12, self.sequence_counters[0]);
        word(out, start + 16, self.sequence_counters[1]);
        for (i, vertex) in self.vertices.iter().enumerate() {
            floats(out, positions + i * 12, &vertex.position);
            floats(out, normals + i * 12, &vertex.normal);
            floats(out, uvs + i * 8, &vertex.uv);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdl::{
        encode_animated_tile_hierarchy_with_lightsabers, Edition, ModelClassification,
        TileHierarchy, MDL_PREAMBLE,
    };

    #[test]
    fn writes_dedicated_blade_arrays_without_mdx_rows() {
        let vertex = |position| Vertex {
            position,
            normal: [0., 0., 1.],
            uv: [0., 0.],
        };
        let mut base = vec![vertex([0., 0., 0.]); LIGHTSABER_VERTEX_COUNT];
        base[1] = vertex([1., 0., 0.]);
        base[2] = vertex([0., 1., 0.]);
        let mut blade = base.clone();
        blade[0] = Vertex {
            position: [4., 5., 6.],
            normal: [-0.0, 1., 0.],
            uv: [0.25, 0.75],
        };
        let meshes = [StaticTileMesh {
            node_name: "blade",
            texture: "blade_tex",
            vertices: &base,
            triangles: &[[0, 1, 2]],
            lightmap: None,
        }];
        for (edition, mesh_header) in [(Edition::K1, 332), (Edition::K2, 340)] {
            let encode = |vertices| {
                encode_animated_tile_hierarchy_with_lightsabers(
                    edition,
                    "fixture",
                    &meshes,
                    None,
                    &[],
                    &[],
                    TileHierarchy::default(),
                    &[],
                    &[],
                    &[],
                    &[LightsaberMesh {
                        mesh_index: 0,
                        vertices,
                        sequence_counters: [97, 94],
                    }],
                    &[],
                )
            };
            let pair = encode(&blade)
                .unwrap()
                .with_tile_settings(super::super::TileSettings::default())
                .unwrap();
            assert!(pair.mdx.is_empty());
            let g = &pair.mdl[MDL_PREAMBLE..];
            let word = |i| u32::from_le_bytes(g[i..i + 4].try_into().unwrap());
            let root = word(40) as usize;
            let node = word(word(root + 44) as usize) as usize;
            assert_eq!(g[80], ModelClassification::Lightsaber as u8);
            assert_eq!(&g[node..node + 2], &0x0821u16.to_le_bytes());
            assert_eq!(word(node + 80 + 252), 0);
            let start = node + 80 + mesh_header;
            assert_eq!(word(start + 12), 97);
            assert_eq!(word(start + 16), 94);
            assert_eq!(word(word(start) as usize), 4.0f32.to_bits());
            assert_eq!(word(word(start + 4) as usize), 0.25f32.to_bits());
            assert_eq!(word(word(start + 8) as usize), (-0.0f32).to_bits());
            assert!(encode(&blade[..175]).is_err());
        }
    }
}
