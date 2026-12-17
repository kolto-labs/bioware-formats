//! Author Odyssey area and object walkmeshes (BWM V1.0).
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Error, ErrorKind, Result};

/// Material row and its walkability in the target surfacemat.2da.
#[derive(Clone, Copy, Debug)]
pub struct Surface {
    pub row: u32,
    pub walkable: bool,
}

impl Surface {
    /// Standard KotOR I/II surface material classification.
    pub fn standard(row: u32) -> Self {
        Self {
            row,
            walkable: matches!(row, 1 | 3..=6 | 9..=14 | 18 | 30),
        }
    }
}

/// Edge i runs from vertices[i] to vertices[(i+1)%3]. A transition
/// identifies the adjacent room in the target layout.
#[derive(Clone, Copy, Debug)]
pub struct Triangle {
    pub vertices: [u32; 3],
    pub surface: Surface,
    pub transitions: [Option<u32>; 3],
}

const NONE: u32 = u32::MAX;
const HEADER_SIZE: usize = 136;

fn invalid(reason: &str) -> Error {
    Error::new(ErrorKind::InvalidInput, reason)
}

fn words(out: &mut Vec<u8>, values: impl IntoIterator<Item = u32>) {
    for value in values {
        out.extend(value.to_le_bytes());
    }
}

fn section(cursor: &mut u32, count: usize, stride: u32) -> Result<u32> {
    let start = *cursor;
    *cursor = u32::try_from(count)
        .ok()
        .and_then(|n| n.checked_mul(stride))
        .and_then(|size| start.checked_add(size))
        .ok_or_else(|| invalid("walkmesh exceeds 32-bit offsets"))?;
    Ok(start)
}

fn plane(points: [[f32; 3]; 3]) -> Result<[f32; 4]> {
    let [a, b, c] = points.map(|v| v.map(f64::from));
    let u: [f64; 3] = std::array::from_fn(|i| b[i] - a[i]);
    let v: [f64; 3] = std::array::from_fn(|i| c[i] - a[i]);
    let cross = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let length = cross.iter().map(|n| n * n).sum::<f64>().sqrt();
    if length == 0.0 {
        return Err(invalid("degenerate walkmesh triangle"));
    }
    let n = cross.map(|x| x / length);
    let d = -(a[0] * n[0] + a[1] * n[1] + a[2] * n[2]) as f32;
    if !d.is_finite() {
        return Err(invalid("unrepresentable plane coefficient"));
    }
    Ok([n[0] as f32, n[1] as f32, n[2] as f32, d])
}

/// One door or placeable collision face, in model-local coordinates.
#[derive(Clone, Copy, Debug)]
pub struct ObjectTriangle {
    pub vertices: [u32; 3],
    pub material: u32,
}

/// The hook positions and model position stored in a type 0 walkmesh.
#[derive(Clone, Copy, Debug, Default)]
pub struct ObjectPlacement {
    pub relative_hooks: [[f32; 3]; 2],
    pub absolute_hooks: [[f32; 3]; 2],
    pub position: [f32; 3],
}

fn geometry_sections(vertices: usize, faces: usize, size: &mut u32) -> Result<[u32; 7]> {
    let verts = section(size, vertices, 12)?;
    let indices = section(size, faces, 12)?;
    let materials = section(size, faces, 4)?;
    let normals = section(size, faces, 12)?;
    let distances = section(size, faces, 4)?;
    Ok([
        vertices as u32,
        verts,
        faces as u32,
        indices,
        materials,
        normals,
        distances,
    ])
}

fn write_geometry(
    out: &mut Vec<u8>,
    vertices: &[[f32; 3]],
    faces: impl Iterator<Item = ([u32; 3], u32)> + Clone,
    planes: &[[f32; 4]],
) {
    for v in vertices {
        words(out, v.map(f32::to_bits));
    }
    for (indices, _) in faces.clone() {
        words(out, indices);
    }
    words(out, faces.map(|(_, material)| material));
    for p in planes {
        words(out, p[..3].iter().map(|x| x.to_bits()));
    }
    words(out, planes.iter().map(|p| p[3].to_bits()));
}

/// Encode a type 0 door or placeable walkmesh (DWK or PWK).
///
/// The object format keeps input face order and uses no area navigation tables.
/// An empty collision mesh is valid and can still carry use hooks.
pub fn encode_object(
    vertices: &[[f32; 3]],
    triangles: &[ObjectTriangle],
    placement: ObjectPlacement,
) -> Result<Vec<u8>> {
    let vectors = placement
        .relative_hooks
        .into_iter()
        .chain(placement.absolute_hooks)
        .chain([placement.position]);
    if vertices
        .iter()
        .flatten()
        .copied()
        .chain(vectors.clone().flatten())
        .any(|value| !value.is_finite())
    {
        return Err(invalid("nonfinite coordinate"));
    }
    let mut size = HEADER_SIZE as u32;
    let sections = geometry_sections(vertices.len(), triangles.len(), &mut size)?;
    let mut planes = Vec::with_capacity(triangles.len());
    for face in triangles {
        let [a, b, c] = face.vertices.map(|index| vertices.get(index as usize));
        let (Some(a), Some(b), Some(c)) = (a, b, c) else {
            return Err(invalid("object walkmesh vertex index out of range"));
        };
        planes.push(plane([*a, *b, *c])?);
    }
    let mut out = Vec::with_capacity(size as usize);
    out.extend(b"BWM V1.0");
    words(&mut out, [0]);
    words(&mut out, vectors.flatten().map(f32::to_bits));
    words(&mut out, sections);
    words(&mut out, [0; 9]);
    write_geometry(
        &mut out,
        vertices,
        triangles.iter().map(|face| (face.vertices, face.material)),
        &planes,
    );
    Ok(out)
}

type Node = [u32; 11];

fn tree(
    nodes: &mut Vec<Node>,
    ids: &mut [usize],
    faces: &[&Triangle],
    vertices: &[[f32; 3]],
) -> u32 {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for &id in ids.iter() {
        for idx in faces[id].vertices {
            for axis in 0..3 {
                let coord = vertices[idx as usize][axis];
                min[axis] = min[axis].min(coord);
                max[axis] = max[axis].max(coord);
            }
        }
    }
    let index = nodes.len();
    let mut node = [NONE; 11];
    node[..3].copy_from_slice(&min.map(f32::to_bits));
    node[3..6].copy_from_slice(&max.map(f32::to_bits));
    node[7] = 4;
    node[8] = 0;
    nodes.push(node);
    if ids.len() == 1 {
        nodes[index][6] = ids[0] as u32;
    } else {
        let axis = (0..3)
            .max_by(|&a, &b| {
                let extent = |i: usize| f64::from(max[i]) - f64::from(min[i]);
                extent(a).total_cmp(&extent(b))
            })
            .unwrap();
        let middle = ids.len() / 2;
        ids.select_nth_unstable_by(middle, |&a, &b| {
            let centroid_sum = |id: usize| {
                faces[id]
                    .vertices
                    .iter()
                    .map(|&i| f64::from(vertices[i as usize][axis]))
                    .sum::<f64>()
            };
            centroid_sum(a).total_cmp(&centroid_sum(b)).then(a.cmp(&b))
        });
        let (left, right) = ids.split_at_mut(middle);
        nodes[index][8] = axis as u32 + 1;
        nodes[index][9] = tree(nodes, left, faces, vertices);
        nodes[index][10] = tree(nodes, right, faces, vertices);
    }
    index as u32
}

/// Encode consistently wound, indexed triangles. Shared edges must use the
/// same vertex indices. Coordinates are room-local. The position is stored
/// in the BWM header. Walkable triangles are serialized first in input order.
pub fn encode_area(
    vertices: &[[f32; 3]],
    triangles: &[Triangle],
    position: [f32; 3],
) -> Result<Vec<u8>> {
    if triangles.is_empty() {
        return Err(invalid("area needs at least one triangle"));
    }
    let mut size = HEADER_SIZE as u32;
    let sections = geometry_sections(vertices.len(), triangles.len(), &mut size)?;
    let node_count = triangles.len() * 2 - 1; // bounded by the section checks above
    let bounds = section(&mut size, node_count, 44)?;
    if vertices
        .iter()
        .flatten()
        .chain(position.iter())
        .any(|v| !v.is_finite())
    {
        return Err(invalid("nonfinite coordinate"));
    }
    let walkable = triangles.iter().filter(|f| f.surface.walkable);
    let count = walkable.clone().count();
    let adj_offset = section(&mut size, count, 12)?;
    let faces: Vec<_> = walkable
        .chain(triangles.iter().filter(|f| !f.surface.walkable))
        .collect();
    let mut planes = Vec::with_capacity(faces.len());
    let mut shared = BTreeMap::new();
    let mut mates = vec![[NONE; 3]; faces.len()];
    let mut distinct = BTreeSet::new();
    let mut material_flags = BTreeMap::new();
    let mut incident = vec![Vec::new(); vertices.len()];
    for (id, face) in faces.iter().enumerate() {
        if material_flags
            .insert(face.surface.row, face.surface.walkable)
            .is_some_and(|old| old != face.surface.walkable)
        {
            return Err(invalid("conflicting walkability for material row"));
        }
        if face.vertices.iter().any(|&v| v as usize >= vertices.len()) {
            return Err(invalid("vertex index out of range"));
        }
        let mut key = face.vertices;
        key.sort_unstable();
        if !distinct.insert(key) {
            return Err(invalid("duplicate triangle"));
        }
        planes.push(plane(face.vertices.map(|v| vertices[v as usize]))?);
        for e in 0..3 {
            let a = face.vertices[e];
            let b = face.vertices[(e + 1) % 3];
            incident[a as usize].push(id);
            let edge = (id * 3 + e) as u32;
            if let Some(&(previous, forward)) = shared.get(&(a.min(b), a.max(b))) {
                let other = previous as usize;
                if forward == (a < b) || mates[other / 3][other % 3] != NONE {
                    return Err(invalid("nonmanifold or inconsistently wound edge"));
                }
                mates[id][e] = previous;
                mates[other / 3][other % 3] = edge;
            } else {
                shared.insert((a.min(b), a.max(b)), (edge, a < b));
            }
        }
    }
    // All incident faces must form one fan around each indexed vertex.
    for (v, fan) in incident.iter().enumerate().filter(|(_, f)| f.len() > 1) {
        let mut seen = BTreeSet::new();
        let mut stack = vec![fan[0]];
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            let tri = faces[id].vertices;
            let corner = tri.iter().position(|&i| i as usize == v).unwrap();
            for edge in [corner, (corner + 2) % 3] {
                let mate = mates[id][edge];
                if mate != NONE {
                    stack.push(mate as usize / 3);
                }
            }
        }
        if seen.len() != fan.len() {
            return Err(invalid("nonmanifold vertex"));
        }
    }
    let mut adjacency = Vec::with_capacity(count);
    let mut by_start = BTreeMap::new();
    for (id, face) in faces.iter().enumerate() {
        let mut row = [NONE; 3];
        for (e, slot) in row.iter_mut().enumerate() {
            let mate = mates[id][e];
            let walk_boundary = id < count && (mate == NONE || mate as usize / 3 >= count);
            if let Some(room) = face.transitions[e] {
                if !walk_boundary || room == NONE {
                    return Err(invalid("invalid boundary transition"));
                }
            }
            if walk_boundary {
                if by_start.insert(face.vertices[e], (id, e)).is_some() {
                    return Err(invalid("branching walkable perimeter"));
                }
            } else {
                *slot = mate;
            }
        }
        if id < count {
            adjacency.push(row);
        }
    }
    let mut edges = Vec::new();
    let mut ends = Vec::new();
    while let Some((&start, _)) = by_start.first_key_value() {
        let mut vertex = start;
        loop {
            let (id, e) = by_start
                .remove(&vertex)
                .ok_or_else(|| invalid("open walkable perimeter"))?;
            edges.push([
                (id * 3 + e) as u32,
                faces[id].transitions[e].unwrap_or(NONE),
            ]);
            vertex = faces[id].vertices[(e + 1) % 3];
            if vertex == start {
                break;
            }
        }
        ends.push(edges.len() as u32);
    }
    let edge_offset = section(&mut size, edges.len(), 8)?;
    let perimeter_offset = section(&mut size, ends.len(), 4)?;
    let mut nodes = Vec::with_capacity(node_count);
    tree(
        &mut nodes,
        &mut (0..faces.len()).collect::<Vec<_>>(),
        &faces,
        vertices,
    );
    let mut out = Vec::with_capacity(size as usize);
    out.extend(b"BWM V1.0");
    words(&mut out, [1]);
    words(&mut out, [0; 12]);
    words(&mut out, position.map(f32::to_bits));
    words(&mut out, sections);
    words(
        &mut out,
        [
            node_count as u32,
            bounds,
            0,
            count as u32,
            adj_offset,
            edges.len() as u32,
            edge_offset,
            ends.len() as u32,
            perimeter_offset,
        ],
    );
    write_geometry(
        &mut out,
        vertices,
        faces.iter().map(|face| (face.vertices, face.surface.row)),
        &planes,
    );
    words(&mut out, nodes.into_iter().flatten());
    words(&mut out, adjacency.into_iter().flatten());
    words(&mut out, edges.into_iter().flatten());
    words(&mut out, ends);
    Ok(out)
}

/// Translate the baked coordinates of a binary Odyssey area walkmesh.
///
/// Updates vertices, face-plane distances and AABB corners without rebuilding
/// the mesh. Header metadata, normals, topology, transitions and trailing
/// bytes are retained. To turn a module room into a reusable kit component,
/// pass the negative of the room's LYT position.
pub fn translate_area(bytes: &[u8], delta: [f32; 3]) -> Result<Vec<u8>> {
    if bytes.len() < HEADER_SIZE || &bytes[..12] != b"BWM V1.0\x01\x00\x00\x00" {
        return Err(invalid("expected a BWM V1.0 area walkmesh"));
    }
    if delta.iter().any(|x| !x.is_finite()) {
        return Err(invalid("nonfinite walkmesh translation"));
    }

    let header =
        |offset| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
    let range = |count: usize, offset: usize, stride: usize| {
        if count == 0 {
            return Ok(0..0);
        }
        let end = count
            .checked_mul(stride)
            .and_then(|size| offset.checked_add(size))
            .filter(|end| *end <= bytes.len())
            .ok_or_else(|| invalid("truncated walkmesh section"))?;
        if offset < HEADER_SIZE {
            return Err(invalid("walkmesh section overlaps the header"));
        }
        Ok(offset..end)
    };

    let face_count = header(80);
    let vertices = range(header(72), header(76), 12)?;
    let indices = range(face_count, header(84), 12)?;
    let materials = range(face_count, header(88), 4)?;
    let normals = range(face_count, header(92), 12)?;
    let distances = range(face_count, header(96), 4)?;
    let bounds = range(header(100), header(104), 44)?;
    let adjacency = range(header(112), header(116), 12)?;
    let edges = range(header(120), header(124), 8)?;
    let perimeters = range(header(128), header(132), 4)?;
    let mut sections = [
        &vertices,
        &indices,
        &materials,
        &normals,
        &distances,
        &bounds,
        &adjacency,
        &edges,
        &perimeters,
    ];
    sections.sort_unstable_by_key(|section| section.start);
    if sections.windows(2).any(|pair| pair[0].end > pair[1].start) {
        return Err(invalid("walkmesh sections overlap"));
    }

    let mut output = bytes.to_vec();
    if delta == [0.0; 3] {
        return Ok(output);
    }
    let component = |offset| {
        f64::from(f32::from_le_bytes(
            bytes[offset..offset + 4].try_into().unwrap(),
        ))
    };
    let mut replace = |offset, value: f64| {
        let value = value as f32;
        if !value.is_finite() {
            return Err(invalid("nonfinite translated walkmesh coordinate or plane"));
        }
        output[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        Ok(())
    };
    for start in vertices
        .step_by(12)
        .chain(bounds.step_by(44).flat_map(|node| [node, node + 12]))
    {
        for (axis, shift) in delta.into_iter().enumerate() {
            if shift != 0.0 {
                let offset = start + axis * 4;
                replace(offset, component(offset) + f64::from(shift))?;
            }
        }
    }

    for (start, distance) in normals.step_by(12).zip(distances.step_by(4)) {
        let shift: f64 = delta
            .into_iter()
            .enumerate()
            .map(|(axis, shift)| component(start + axis * 4) * f64::from(shift))
            .sum();
        if shift != 0.0 {
            replace(distance, component(distance) - shift)?;
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object_walkmesh_writes_hooks_vertical_planes_and_no_area_tables() {
        let placement = ObjectPlacement {
            relative_hooks: [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]],
            absolute_hooks: [[7.0, 8.0, 9.0], [10.0, 11.0, 12.0]],
            position: [13.0, 14.0, 15.0],
        };
        let vertices = [[2.0, 0.0, 0.0], [2.0, 1.0, 0.0], [2.0, 0.0, 1.0]];
        let triangle = ObjectTriangle {
            vertices: [0, 1, 2],
            material: 7,
        };
        let bytes = encode_object(&vertices, &[triangle], placement).unwrap();
        assert_eq!(&bytes[..12], b"BWM V1.0\0\0\0\0");
        let word = |offset| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
        assert_eq!(
            (12..72)
                .step_by(4)
                .map(&word)
                .map(f32::from_bits)
                .collect::<Vec<_>>(),
            (1..=15).map(|v| v as f32).collect::<Vec<_>>()
        );
        assert_eq!(
            (72..100).step_by(4).map(&word).collect::<Vec<_>>(),
            [3, 136, 1, 172, 184, 188, 200]
        );
        assert_eq!(&bytes[100..136], &[0; 36]);
        assert_eq!(word(184), 7);
        assert_eq!(f32::from_bits(word(188)), 1.0);
        assert_eq!(f32::from_bits(word(200)), -2.0);
        assert_eq!(bytes.len(), 204);
        assert_eq!(
            encode_object(&[], &[], placement).unwrap().len(),
            HEADER_SIZE
        );
        assert!(encode_object(&vertices[..2], &[triangle], placement).is_err());
        assert!(encode_object(&[[2.0, 0.0, 0.0]; 3], &[triangle], placement).is_err());
    }

    #[test]
    fn translation_preserves_topology_and_moves_the_collision_surfaces() {
        let vertices = [[0.0, 0.0, 0.0], [2.0, 0.0, 2.0], [0.0, 2.0, 2.0]];
        let faces = [Triangle {
            vertices: [0, 1, 2],
            surface: Surface::standard(1),
            transitions: [Some(7), None, None],
        }];
        let mut original = encode_area(&vertices, &faces, [8.0, 9.0, 10.0]).unwrap();
        original.extend_from_slice(b"opaque tail");
        let delta = [11.0, -7.0, 5.0];
        let translated = translate_area(&original, delta).unwrap();
        let word = |bytes: &[u8], offset| {
            u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
        };
        let offset = |header| word(&original, header) as usize;
        let point = |bytes: &[u8], offset| -> [f32; 3] {
            std::array::from_fn(|axis| f32::from_bits(word(bytes, offset + axis * 4)))
        };

        for (index, source) in vertices.iter().enumerate() {
            let expected = std::array::from_fn(|axis| source[axis] + delta[axis]);
            assert_eq!(point(&translated, offset(76) + index * 12), expected);
        }
        let bounds = offset(104);
        assert_eq!(point(&translated, bounds), [11.0, -7.0, 5.0]);
        assert_eq!(point(&translated, bounds + 12), [13.0, -5.0, 7.0]);

        let normal = point(&translated, offset(92));
        let distance = f32::from_bits(word(&translated, offset(96)));
        let dot = (0..3).map(|axis| normal[axis] * delta[axis]).sum::<f32>();
        assert!((distance + dot).abs() < 0.000_001);
        assert_eq!(&translated[..HEADER_SIZE], &original[..HEADER_SIZE]);
        assert_eq!(
            &translated[offset(84)..offset(96)],
            &original[offset(84)..offset(96)]
        );
        assert_eq!(&translated[bounds + 24..], &original[bounds + 24..]);
        assert_eq!(translate_area(&original, [0.0; 3]).unwrap(), original);

        let vertices_offset = original[76..80].to_vec();
        original[96..100].copy_from_slice(&vertices_offset);
        assert!(translate_area(&original, delta).is_err());
    }
}
