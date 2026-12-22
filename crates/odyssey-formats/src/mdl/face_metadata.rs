//! Preserve the native planes and neighbor table of unchanged PC Odyssey mesh geometry.

use std::collections::HashMap;
use std::io::Result;

use super::wire::{geometry_paths, read_word, NODE_HEADER};
use super::{invalid, pc_model_geometry, ModelBytes, K1_MODEL_LAYOUT, MDL_PREAMBLE};

const FACE_SIZE: usize = 32;
const PLANE_END: usize = 16;
const NEIGHBORS: std::ops::Range<usize> = 20..26;

impl ModelBytes {
    /// Retain source face planes and neighbor indices for unchanged mesh geometry.
    ///
    /// Both models need the same PC edition and named geometry paths. Matching
    /// meshes must have identical inline positions and ordered face vertex
    /// indices. Rebuilt surface IDs and all other fields are left intact.
    pub fn with_source_face_metadata(mut self, source_mdl: &[u8]) -> Result<Self> {
        let target = pc_model_geometry(&self.mdl)?;
        let source = pc_model_geometry(source_mdl)?;
        if target[..8] != source[..8] {
            return Err(invalid("face metadata requires the same PC edition"));
        }
        let mesh_header_size = if read_word(target, 0)? == K1_MODEL_LAYOUT[0] as usize {
            332
        } else {
            340
        };
        let mut paths = HashMap::new();
        let target_nodes = geometry_paths(target, &mut paths)?;
        let source_nodes = geometry_paths(source, &mut paths)?;
        if target_nodes.len() != paths.len() || source_nodes.len() != paths.len() {
            return Err(invalid("face metadata requires matching geometry paths"));
        }

        let mut writes = Vec::new();
        for (path, (target_offset, flags)) in target_nodes {
            let (source_offset, source_flags) = source_nodes[&path];
            if flags != source_flags {
                return Err(invalid(
                    "face metadata requires matching geometry node types",
                ));
            }
            if flags & 0x20 != 0 {
                let rebuilt = mesh(target, target_offset, mesh_header_size)?;
                let donor = mesh(source, source_offset, mesh_header_size)?;
                verify_faces(&rebuilt, &donor)?;
                if !donor.faces.is_empty() {
                    writes.push((rebuilt.face_offset, donor.faces));
                }
            }
        }
        writes.sort_unstable_by_key(|(offset, _)| *offset);
        if writes
            .windows(2)
            .any(|pair| pair[0].0 + pair[0].1.len() > pair[1].0)
        {
            return Err(invalid("overlapping rebuilt mesh face arrays"));
        }
        let output = &mut self.mdl[MDL_PREAMBLE..];
        for (offset, faces) in writes {
            let records = &mut output[offset..offset + faces.len()];
            for (record, donor) in records
                .chunks_exact_mut(FACE_SIZE)
                .zip(faces.chunks_exact(FACE_SIZE))
            {
                record[..PLANE_END].copy_from_slice(&donor[..PLANE_END]);
                record[NEIGHBORS].copy_from_slice(&donor[NEIGHBORS]);
            }
        }
        Ok(self)
    }
}

struct MeshFaces<'a> {
    face_offset: usize,
    faces: &'a [u8],
    positions: &'a [u8],
}

fn mesh(image: &[u8], node_offset: usize, header_size: usize) -> Result<MeshFaces<'_>> {
    let start = node_offset + NODE_HEADER;
    let header = image
        .get(start..start + header_size)
        .ok_or_else(|| invalid("truncated mesh header"))?;
    let face_offset = read_word(header, 8)?;
    let count = read_word(header, 12)?;
    let position_count = usize::from(u16::from_le_bytes([header[304], header[305]]));
    let position_offset = read_word(header, header_size - 4)?;
    if count > 32768 || count != read_word(header, 16)? {
        return Err(invalid("invalid mesh face count"));
    }
    let span = |offset, size| {
        if offset < start + header_size {
            return Err(invalid("mesh geometry overlaps its header"));
        }
        image
            .get(offset..)
            .and_then(|tail| tail.get(..size))
            .ok_or_else(|| invalid("mesh geometry is out of range"))
    };
    if count == 0 && position_count == 0 {
        return Ok(MeshFaces {
            face_offset: 0,
            faces: &[],
            positions: &[],
        });
    }
    let faces = span(face_offset, count * FACE_SIZE)?;
    let positions = span(position_offset, position_count * 12)?;
    if face_offset < position_offset + positions.len()
        && position_offset < face_offset + faces.len()
    {
        return Err(invalid("mesh face and position arrays overlap"));
    }
    Ok(MeshFaces {
        face_offset,
        faces,
        positions,
    })
}

fn verify_faces(target: &MeshFaces<'_>, source: &MeshFaces<'_>) -> Result<()> {
    if target.positions != source.positions || target.faces.len() != source.faces.len() {
        return Err(invalid(
            "face metadata requires unchanged mesh positions and face counts",
        ));
    }
    let count = source.faces.len() / FACE_SIZE;
    for (index, (target, donor)) in target
        .faces
        .chunks_exact(FACE_SIZE)
        .zip(source.faces.chunks_exact(FACE_SIZE))
        .enumerate()
    {
        if target[26..32] != donor[26..32] {
            return Err(invalid(
                "face metadata requires unchanged ordered face indices",
            ));
        }
        if donor[..PLANE_END]
            .chunks_exact(4)
            .any(|value| !f32::from_le_bytes(value.try_into().unwrap()).is_finite())
            || donor[NEIGHBORS].chunks_exact(2).any(|value| {
                let neighbor = u16::from_le_bytes(value.try_into().unwrap());
                neighbor != u16::MAX
                    && (usize::from(neighbor) == index || usize::from(neighbor) >= count)
            })
        {
            return Err(invalid("invalid source face plane or neighbor index"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdl::{
        encode_animated_tile_hierarchy_with_source_geometry, encode_static_mesh, floats, word,
        Edition, StaticTileMesh, TileCollisionOptions, TileHierarchy, TileMeshProperties, Vertex,
    };

    #[test]
    fn only_source_geometry_preserves_degenerate_render_faces() {
        for edition in [Edition::K1, Edition::K2] {
            let vertices = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]].map(|position| Vertex {
                position,
                normal: [0., 0., 1.],
                uv: [0.; 2],
            });
            let triangles = [[0, 1, 2]];
            let mut donor =
                encode_static_mesh(edition, "room", "stone", &vertices, &triangles).unwrap();
            let geometry = pc_model_geometry(&donor.mdl).unwrap();
            let node = geometry_paths(geometry, &mut HashMap::new())
                .unwrap()
                .into_values()
                .find_map(|(offset, flags)| (flags & 0x20 != 0).then_some(offset))
                .unwrap();
            let header_size = edition.mesh_header_size();
            let mesh_header = node + NODE_HEADER;
            let positions =
                MDL_PREAMBLE + read_word(geometry, mesh_header + header_size - 4).unwrap();
            let face = MDL_PREAMBLE + read_word(geometry, mesh_header + 8).unwrap();
            let mut degenerate = vertices;
            degenerate[2].position = [2., 0., 0.];
            degenerate
                .iter_mut()
                .for_each(|vertex| vertex.normal = [0.; 3]);
            for (index, vertex) in degenerate.iter().enumerate() {
                floats(&mut donor.mdl, positions + 12 * index, &vertex.position);
                floats(&mut donor.mdx, 32 * index, &vertex.position);
                floats(&mut donor.mdx, 32 * index + 12, &vertex.normal);
            }
            let stored_plane = [1., 0., 0., -0.];
            floats(&mut donor.mdl, face, &stored_plane);

            assert!(encode_static_mesh(edition, "room", "stone", &degenerate, &triangles).is_err());
            let with_unit_normals = degenerate.map(|mut vertex| {
                vertex.normal = [0., 0., 1.];
                vertex
            });
            assert_eq!(
                encode_static_mesh(edition, "room", "stone", &with_unit_normals, &triangles)
                    .err()
                    .unwrap()
                    .to_string(),
                "zero-area triangle"
            );
            let build = |vertices| {
                encode_animated_tile_hierarchy_with_source_geometry(
                    edition,
                    "room",
                    &[StaticTileMesh {
                        node_name: "mesh",
                        texture: "stone",
                        vertices,
                        triangles: &triangles,
                        lightmap: None,
                    }],
                    None,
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
                    TileCollisionOptions::default(),
                    Some(&donor),
                )
            };
            let rebuilt = build(&degenerate).unwrap();
            assert_eq!(
                &rebuilt.mdl[face..face + PLANE_END],
                &donor.mdl[face..face + PLANE_END]
            );
            assert_eq!(rebuilt.mdx, donor.mdx);

            let mut moved = degenerate;
            moved[2].position[0] = 3.;
            assert!(build(&moved).is_err());
            let mut changed_normal = degenerate;
            changed_normal[2].normal = [0., 0., 1.];
            assert!(build(&changed_normal).is_err());
        }
    }

    #[test]
    fn only_source_geometry_preserves_an_empty_render_mesh() {
        let vertices = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]].map(|position| Vertex {
            position,
            normal: [0., 0., 1.],
            uv: [0.; 2],
        });
        for edition in [Edition::K1, Edition::K2] {
            let mut donor =
                encode_static_mesh(edition, "room", "stone", &vertices, &[[0, 1, 2]]).unwrap();
            let model = pc_model_geometry(&donor.mdl).unwrap();
            let node = geometry_paths(model, &mut HashMap::new())
                .unwrap()
                .into_values()
                .find_map(|(offset, flags)| (flags == 0x21).then_some(offset))
                .unwrap();
            donor.mdx.clear();
            word(&mut donor.mdl, 8, 0);
            word(&mut donor.mdl, MDL_PREAMBLE + 176, 0);
            let at = MDL_PREAMBLE + node + NODE_HEADER;
            let mesh_size = edition.mesh_header_size();
            let mesh = &mut donor.mdl[at..at + mesh_size];
            mesh[8..20].fill(0);
            mesh[252..308].fill(0);
            mesh[mesh_size - 8..].fill(0);
            word(mesh, 252, u32::MAX);
            mesh[260..304].fill(0xff);

            let build = |source| {
                encode_animated_tile_hierarchy_with_source_geometry(
                    edition,
                    "room",
                    &[StaticTileMesh {
                        node_name: "mesh",
                        texture: "stone",
                        vertices: &[],
                        triangles: &[],
                        lightmap: None,
                    }],
                    None,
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
                    TileCollisionOptions::default(),
                    source,
                )
            };
            assert!(build(None).is_err());
            assert!(build(Some(&donor)).unwrap().mdx.is_empty());
            let mut malformed = ModelBytes {
                mdl: donor.mdl.clone(),
                mdx: Vec::new(),
            };
            word(&mut malformed.mdl, at + 256, 0x23);
            assert!(build(Some(&malformed)).is_err());
        }
    }

    #[test]
    fn keeps_source_plane_and_neighbors_without_replacing_materials() {
        let vertices =
            [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [1., 1., 0.]].map(|position| Vertex {
                position,
                normal: [0., 0., 1.],
                uv: [0.; 2],
            });
        for (edition, header) in [(Edition::K1, 332), (Edition::K2, 340)] {
            let encode = |vertices: &[Vertex]| {
                encode_static_mesh(edition, "room", "stone", vertices, &[[0, 1, 2], [2, 1, 3]])
                    .unwrap()
            };
            let mut donor = encode(&vertices);
            let geo = pc_model_geometry(&donor.mdl).unwrap();
            let faces = geometry_paths(geo, &mut HashMap::new())
                .unwrap()
                .into_values()
                .find_map(|(offset, flags)| (flags & 0x20 != 0).then_some(offset))
                .unwrap();
            let at = MDL_PREAMBLE + mesh(geo, faces, header).unwrap().face_offset;
            // Source compilers can retain a different plane rounding or a deliberate seam.
            donor.mdl[at + 12..at + 16].copy_from_slice(&(-0.0_f32).to_le_bytes());
            donor.mdl[at + 22..at + 24].copy_from_slice(&u16::MAX.to_le_bytes());
            let mut rebuilt = encode(&vertices);
            word(&mut rebuilt.mdl, at + 16, 42);
            let placed = rebuilt.with_source_face_metadata(&donor.mdl).unwrap();
            assert_eq!(
                &placed.mdl[at..at + PLANE_END],
                &donor.mdl[at..at + PLANE_END]
            );
            assert_eq!(&placed.mdl[at + 20..at + 26], &donor.mdl[at + 20..at + 26]);
            assert_eq!(read_word(&placed.mdl, at + 16).unwrap(), 42);
            assert_eq!(placed.mdx, donor.mdx);
            let mut moved = vertices;
            moved[0].position[2] = 0.125;
            assert!(encode(&moved)
                .with_source_face_metadata(&donor.mdl)
                .is_err());
            donor.mdl[at + 22..at + 24].copy_from_slice(&123_u16.to_le_bytes());
            assert!(encode(&vertices)
                .with_source_face_metadata(&donor.mdl)
                .is_err());
        }
    }
}
