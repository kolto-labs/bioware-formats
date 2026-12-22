use super::{
    array, floats, saber::LightsaberMesh, skin::PreparedSkin, word, AabbTileMesh,
    TileCollisionOptions, Vertex,
};

/// Deformation data for one render mesh in `encode_animated_tile_hierarchy_with_dangly`.
#[derive(Clone, Copy, Debug)]
pub struct DanglyMesh<'a> {
    pub mesh_index: usize,
    pub displacement: f32,
    pub tightness: f32,
    pub period: f32,
    /// One constraint per encoded vertex, including duplicated UV seam vertices.
    pub constraints: &'a [f32],
}

#[derive(Clone, Copy)]
pub(super) enum MeshExtension<'a> {
    None,
    Aabb(&'a AabbTileMesh<'a>, TileCollisionOptions),
    Dangly(DanglyMesh<'a>),
    Skin(&'a PreparedSkin),
    Lightsaber(LightsaberMesh<'a>),
}

impl MeshExtension<'_> {
    pub(super) fn flags(self) -> u16 {
        match self {
            Self::None => 0x21,
            Self::Aabb(..) => 0x221,
            Self::Dangly(_) => 0x121,
            Self::Skin(_) => 0x61,
            Self::Lightsaber(_) => 0x821,
        }
    }

    pub(super) fn size(self) -> usize {
        match self {
            Self::None => 0,
            Self::Aabb(aabb, _) => aabb.section_size(),
            Self::Dangly(mesh) => 28 + 16 * mesh.constraints.len(),
            Self::Skin(skin) => skin.size(),
            Self::Lightsaber(mesh) => mesh.size(),
        }
    }

    pub(super) fn write(
        self,
        out: &mut [u8],
        start: usize,
        vertices: &[Vertex],
        mdx_stride: usize,
    ) {
        match self {
            Self::None => {}
            Self::Aabb(aabb, _) => aabb.write(out, start),
            Self::Skin(skin) => skin.write(out, start, mdx_stride),
            Self::Lightsaber(mesh) => mesh.write(out, start),
            Self::Dangly(mesh) => {
                let constraints = start + 28;
                let rest = constraints + 4 * mesh.constraints.len();
                array(out, start, constraints, mesh.constraints.len());
                floats(
                    out,
                    start + 12,
                    &[mesh.displacement, mesh.tightness, mesh.period],
                );
                word(out, start + 24, rest as u32);
                floats(out, constraints, mesh.constraints);
                for (i, vertex) in vertices.iter().enumerate() {
                    floats(out, rest + 12 * i, &vertex.position);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_the_signed_pc_runtime_vertex_count() {
        use crate::mdl::{
            encode_animated_tile_hierarchy_with_dangly, Edition, StaticTileMesh, TileHierarchy,
        };

        let encode = |edition, n| {
            let vertex = |position| Vertex {
                position,
                normal: [0., 0., 1.],
                uv: [0., 0.],
            };
            let mut vertices = vec![vertex([0., 0., 0.]); n];
            vertices[1] = vertex([1., 0., 0.]);
            vertices[2] = vertex([0., 1., 0.]);
            let constraints = vec![0.; n];
            encode_animated_tile_hierarchy_with_dangly(
                edition,
                "cloth",
                &[StaticTileMesh {
                    node_name: "mesh",
                    texture: "cloth",
                    vertices: &vertices,
                    triangles: &[[0, 1, 2]],
                    lightmap: None,
                }],
                None,
                &[],
                &[],
                TileHierarchy::default(),
                &[],
                &[DanglyMesh {
                    mesh_index: 0,
                    displacement: 0.5,
                    tightness: 0.75,
                    period: 2.25,
                    constraints: &constraints,
                }],
            )
        };
        for edition in [Edition::K1, Edition::K2] {
            assert!(encode(edition, i16::MAX as usize).is_ok());
            let error = encode(edition, i16::MAX as usize + 1).err().unwrap();
            assert_eq!(
                error.to_string(),
                "PC dangly meshes support at most 32767 vertices"
            );
        }
    }

    #[test]
    fn writes_one_constraint_and_rest_position_for_each_seam_vertex() {
        let vertex = Vertex {
            position: [1., 2., 3.],
            normal: [0., 0., 1.],
            uv: [0., 0.],
        };
        let seam = Vertex {
            uv: [1., 0.],
            ..vertex
        };
        let extension = MeshExtension::Dangly(DanglyMesh {
            mesh_index: 0,
            displacement: 0.5,
            tightness: 0.75,
            period: 2.25,
            constraints: &[32., 32.],
        });
        let mut bytes = vec![0; extension.size()];
        extension.write(&mut bytes, 0, &[vertex, seam], 32);
        assert_eq!(extension.flags(), 0x121);
        assert_eq!(&bytes[..12], &[28, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(&bytes[24..28], &36u32.to_le_bytes());
        for value in bytes[28..36].chunks_exact(4) {
            assert_eq!(value, &32f32.to_le_bytes());
        }
        assert_eq!(&bytes[36..48], &bytes[48..60]);
        assert_eq!(&bytes[36..40], &1f32.to_le_bytes());
    }
}
