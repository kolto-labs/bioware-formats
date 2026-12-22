//! Named static dummy groups and node attachment for Odyssey tiles.

use super::{
    array, floats, invalid, short, static_controller_size, word, write_static_controllers,
    TileMeshAppearance,
};
use std::{collections::HashMap, io::Result};

#[derive(Clone, Copy, Debug)]
pub struct TileGroup<'a> {
    pub name: &'a str,
    pub parent: &'a str,
    pub position: [f32; 3],
    /// Unit quaternion in XYZW order.
    pub orientation: [f32; 4],
}

/// A static Odyssey reference node that attaches another model at this transform.
#[derive(Clone, Copy, Debug)]
pub struct TileReference<'a> {
    pub node_name: &'a str,
    pub model: &'a str,
    pub reattachable: i32,
    pub position: [f32; 3],
    /// Unit quaternion in XYZW order.
    pub orientation: [f32; 4],
}

/// Local pose of a tile mesh. Vertex positions and mesh bounds stay in local space.
/// A collision mesh, when present, follows the render mesh entries.
#[derive(Clone, Copy, Debug)]
pub struct TileMeshTransform {
    pub mesh_index: usize,
    pub position: [f32; 3],
    /// Unit quaternion in XYZW order.
    pub orientation: [f32; 4],
    /// A uniform time-zero scale controller. Omit it to use unit scale.
    pub scale: Option<f32>,
}

impl TileMeshTransform {
    pub(super) fn controller_size(self) -> usize {
        static_controller_size(&[0.; 3])
            + static_controller_size(&[0.; 4])
            + self
                .scale
                .map_or(0, |value| static_controller_size(&[value]))
    }
}

pub(super) fn write_render_controllers(
    out: &mut [u8],
    node: usize,
    id: u16,
    offset: usize,
    pose: Option<TileMeshTransform>,
    appearance: Option<TileMeshAppearance>,
) {
    if let Some(pose) = pose {
        write_transform_header(out, node, id, &pose.position, &pose.orientation);
    }
    let alpha = appearance.and_then(|entry| entry.alpha);
    let scale = pose.and_then(|pose| pose.scale);
    let self_illumination = appearance.and_then(|entry| entry.self_illumination);
    let rows = pose
        .iter()
        .flat_map(|pose| {
            [
                (8, pose.position.as_slice()),
                (20, pose.orientation.as_slice()),
            ]
        })
        .chain(alpha.iter().map(|value| (132, std::slice::from_ref(value))))
        .chain(scale.iter().map(|value| (36, std::slice::from_ref(value))))
        .chain(self_illumination.iter().map(|rgb| (100, rgb.as_slice())));
    let count = 2 * usize::from(pose.is_some())
        + usize::from(alpha.is_some())
        + usize::from(scale.is_some())
        + usize::from(self_illumination.is_some());
    write_static_controllers(out, node, offset, count, rows);
}

#[derive(Clone, Copy, Debug)]
pub struct TileParent<'a> {
    pub node: &'a str,
    pub parent: &'a str,
}

/// Groups and optional attachments. Unlisted render and effect nodes are children of the root.
#[derive(Clone, Copy, Debug, Default)]
pub struct TileHierarchy<'a> {
    pub groups: &'a [TileGroup<'a>],
    pub attachments: &'a [TileParent<'a>],
}

pub(super) struct Layout {
    pub(super) parents: Vec<usize>,
    children: Vec<Vec<usize>>,
    pub(super) world: Vec<Transform>,
}

impl Layout {
    /// IDs follow the name table. Render meshes come first after the root.
    pub(super) fn new(
        names: &[&str],
        render_count: usize,
        hierarchy: TileHierarchy<'_>,
        mesh_transforms: &[Option<TileMeshTransform>],
    ) -> Result<Self> {
        let first_group = names.len() - hierarchy.groups.len();
        let ids: HashMap<_, _> = names
            .iter()
            .enumerate()
            .map(|(id, name)| (name.to_ascii_lowercase(), id))
            .collect();
        let parent_id = |name: &str| match ids.get(&name.to_ascii_lowercase()) {
            Some(&id) if id <= render_count || id >= first_group => Ok(id),
            _ => Err(invalid(
                "tile parent is not the root, a render mesh, or a dummy group",
            )),
        };
        let mut parents = vec![0; names.len()];
        let mut attached = vec![false; first_group];
        for link in hierarchy.attachments {
            let id = *ids
                .get(&link.node.to_ascii_lowercase())
                .filter(|&&id| (1..first_group).contains(&id))
                .ok_or_else(|| invalid("tile attachment does not name a render or effect node"))?;
            if std::mem::replace(&mut attached[id], true) {
                return Err(invalid("duplicate tile attachment"));
            }
            parents[id] = parent_id(link.parent)?;
        }
        let mut local = vec![Transform::IDENTITY; names.len()];
        for transform in mesh_transforms.iter().flatten() {
            let mut pose = Transform::new(transform.position, transform.orientation)?;
            pose.scale = f64::from(transform.scale.unwrap_or(1.));
            if !pose.scale.is_finite() {
                return Err(invalid("tile mesh scale must be finite"));
            }
            local[1 + transform.mesh_index] = pose;
        }
        for (id, group) in (first_group..).zip(hierarchy.groups) {
            parents[id] = parent_id(group.parent)?;
            local[id] = Transform::new(group.position, group.orientation)?;
        }
        let mut children = vec![Vec::new(); names.len()];
        for (node, &parent) in parents.iter().enumerate().skip(1) {
            children[parent].push(node);
        }
        let mut world = vec![Transform::IDENTITY; names.len()];
        let mut stack = vec![0];
        let mut connected = 0;
        while let Some(id) = stack.pop() {
            connected += 1;
            for &child in &children[id] {
                world[child] = world[id].then(local[child]);
                stack.push(child);
            }
        }
        if connected != names.len() {
            return Err(invalid("tile hierarchy contains a parent cycle"));
        }
        Ok(Self {
            parents,
            children,
            world,
        })
    }

    pub(super) fn preorder(&self) -> Vec<usize> {
        let mut order = Vec::with_capacity(self.parents.len());
        let mut pending = vec![0];
        while let Some(id) = pending.pop() {
            order.push(id);
            pending.extend(self.children[id].iter().rev().copied());
        }
        order
    }

    pub(super) fn write_links(&self, out: &mut [u8], offsets: &[usize]) {
        // A tree with n nodes always has n - 1 child links. Reserve that space
        // after the root so flat models keep their existing byte layout.
        let mut links = offsets[0] + 80;
        for (id, &at) in offsets.iter().enumerate() {
            if id != 0 {
                word(out, at + 12, offsets[self.parents[id]] as u32);
            }
            let children = &self.children[id];
            if !children.is_empty() {
                array(out, at + 44, links, children.len());
                for &child in children {
                    word(out, links, offsets[child] as u32);
                    links += 4;
                }
            }
        }
    }
}

const NODE_HEADER: usize = 80;
const REFERENCE_PAYLOAD: usize = 36;

pub(super) fn group_size() -> usize {
    NODE_HEADER + static_controller_size(&[0.; 3]) + static_controller_size(&[0.; 4])
}

pub(super) fn reference_size() -> usize {
    group_size() + REFERENCE_PAYLOAD
}

pub(super) fn write_group(out: &mut [u8], at: usize, id: u16, group: &TileGroup<'_>) {
    short(out, at, 1);
    write_transform(
        out,
        at,
        id,
        at + NODE_HEADER,
        &group.position,
        &group.orientation,
    );
}

impl TileReference<'_> {
    pub(super) fn validate(&self) -> Result<()> {
        if !self.model.is_empty() && !super::resref(self.model) {
            return Err(invalid("invalid attached model ResRef"));
        }
        Transform::new(self.position, self.orientation)?;
        Ok(())
    }

    pub(super) fn write(&self, out: &mut [u8], at: usize, id: u16) {
        short(out, at, 0x11);
        let name_at = at + NODE_HEADER;
        out[name_at..name_at + self.model.len()].copy_from_slice(self.model.as_bytes());
        word(out, name_at + 32, self.reattachable as u32);
        write_transform(
            out,
            at,
            id,
            name_at + REFERENCE_PAYLOAD,
            &self.position,
            &self.orientation,
        );
    }
}

fn write_transform(
    out: &mut [u8],
    at: usize,
    id: u16,
    controllers: usize,
    position: &[f32; 3],
    orientation: &[f32; 4],
) {
    write_transform_header(out, at, id, position, orientation);
    write_static_controllers(
        out,
        at,
        controllers,
        2,
        [(8, position.as_slice()), (20, orientation.as_slice())].into_iter(),
    );
}

fn write_transform_header(
    out: &mut [u8],
    at: usize,
    id: u16,
    position: &[f32; 3],
    orientation: &[f32; 4],
) {
    short(out, at + 2, id);
    short(out, at + 4, id);
    floats(out, at + 16, position);
    let [x, y, z, w] = *orientation;
    floats(out, at + 28, &[w, x, y, z]);
}

#[derive(Clone, Copy)]
pub(super) struct Transform {
    pub(super) position: [f64; 3],
    pub(super) rotation: [f64; 4],
    pub(super) scale: f64,
}

impl Transform {
    const IDENTITY: Self = Self {
        position: [0.; 3],
        rotation: [0., 0., 0., 1.],
        scale: 1.,
    };

    fn new(position: [f32; 3], orientation: [f32; 4]) -> Result<Self> {
        let position = position.map(f64::from);
        let rotation = orientation.map(f64::from);
        let length = rotation.iter().map(|x| x * x).sum::<f64>();
        if position.iter().any(|v| !v.is_finite())
            || !length.is_finite()
            || (length - 1.).abs() > 0.001
        {
            return Err(invalid(
                "tile node requires a finite position and unit quaternion",
            ));
        }
        Ok(Self {
            position,
            rotation,
            scale: 1.,
        })
    }

    pub(super) fn point(self, point: [f64; 3]) -> [f64; 3] {
        let point = point.map(|coordinate| coordinate * self.scale);
        let [x, y, z, w] = self.rotation;
        let q = [x, y, z];
        let twice_cross = cross(q, point).map(|v| 2. * v);
        let second_cross = cross(q, twice_cross);
        std::array::from_fn(|i| point[i] + w * twice_cross[i] + second_cross[i] + self.position[i])
    }

    pub(super) fn inverse(self) -> Self {
        let [x, y, z, w] = self.rotation;
        let mut inverse = Self {
            position: [0.; 3],
            rotation: [-x, -y, -z, w],
            scale: 1. / self.scale,
        };
        inverse.position = inverse.point(self.position.map(|coordinate| -coordinate));
        inverse
    }

    pub(super) fn then(self, child: Self) -> Self {
        let [x, y, z, w] = self.rotation;
        let [a, b, c, d] = child.rotation;
        Self {
            position: self.point(child.position),
            scale: self.scale * child.scale,
            rotation: [
                w * a + x * d + y * c - z * b,
                w * b - x * c + y * d + z * a,
                w * c + x * b - y * a + z * d,
                w * d - x * a - y * b - z * c,
            ],
        }
    }
}

fn cross([a, b, c]: [f64; 3], [x, y, z]: [f64; 3]) -> [f64; 3] {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdl::{encode_static_tile_hierarchy, Edition, StaticTileMesh, Vertex};

    #[test]
    fn render_meshes_parent_other_nodes_without_allowing_cycles() {
        let names = ["room", "floor", "shelf", "lamp", "pivot"];
        let groups = [TileGroup {
            name: "pivot",
            parent: "floor",
            position: [1., 2., 3.],
            orientation: [0., 0., 0., 1.],
        }];
        let shelf = TileParent {
            node: "shelf",
            parent: "FLOOR",
        };
        let lamp = TileParent {
            node: "lamp",
            parent: "shelf",
        };
        let attach = |attachments| TileHierarchy {
            groups: &groups,
            attachments,
        };
        let attachments = [shelf, lamp];
        let layout = Layout::new(&names, 2, attach(&attachments), &[]).unwrap();
        assert_eq!(layout.parents, [0, 0, 1, 2, 1]);
        assert_eq!(layout.preorder(), [0, 1, 2, 3, 4]);
        assert_eq!(layout.world[4].position, [1., 2., 3.]);

        let floor = TileParent {
            node: "floor",
            parent: "shelf",
        };
        let cycle = [shelf, floor];
        assert!(Layout::new(&names, 2, attach(&cycle), &[]).is_err());
        let floor = TileParent {
            node: "floor",
            parent: "lamp",
        };
        let invalid_parent = [floor];
        assert!(Layout::new(&names, 2, attach(&invalid_parent), &[]).is_err());
    }

    #[test]
    fn reference_nodes_use_native_payload_and_link_to_groups() {
        use crate::mdl::encode_animated_tile_hierarchy_with_references;

        let group = TileGroup {
            name: "pivot",
            parent: "room",
            position: [0.; 3],
            orientation: [0., 0., 0., 1.],
        };
        let attachment = TileParent {
            node: "attachment",
            parent: "pivot",
        };
        let hierarchy = TileHierarchy {
            groups: &[group],
            attachments: &[attachment],
        };
        let reference = TileReference {
            node_name: "attachment",
            model: "Accessory",
            reattachable: 1,
            position: [1., 2., 3.],
            orientation: [0., 1., 0., 0.],
        };
        for edition in [Edition::K1, Edition::K2] {
            let model = encode_animated_tile_hierarchy_with_references(
                edition,
                "room",
                &[],
                None,
                &[],
                &[],
                hierarchy,
                &[],
                &[],
                &[],
                &[reference],
            )
            .unwrap();
            let geom = &model.mdl[12..];
            let read_word =
                |offset| u32::from_le_bytes(geom[offset..offset + 4].try_into().unwrap()) as usize;
            let root = read_word(40);
            let group = read_word(read_word(root + 44));
            let node = read_word(read_word(group + 44));
            assert_eq!(read_word(root + 48), 1);
            assert_eq!(read_word(group + 48), 1);
            assert_eq!(read_word(node + 12), group);
            assert_eq!(&geom[node..node + 2], &0x11u16.to_le_bytes());
            assert_eq!(&geom[node + 80..node + 90], b"Accessory\0");
            assert_eq!(read_word(node + 112), 1);
            assert_eq!(read_word(node + 56), node + 116);
            assert!(model.mdx.is_empty());
        }
    }

    #[test]
    fn nested_parents_keep_local_mesh_bytes_and_transform_model_bounds() {
        let vertices = [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]].map(|position| Vertex {
            position,
            normal: [0., 0., 1.],
            uv: [0.; 2],
        });
        let meshes = [StaticTileMesh {
            node_name: "floor",
            texture: "stone",
            vertices: &vertices,
            triangles: &[[0, 1, 2]],
            lightmap: None,
        }];
        let groups = [
            TileGroup {
                name: "inner",
                parent: "outer",
                position: [2., 0., 1.],
                orientation: [0., 0., 0., 1.],
            },
            TileGroup {
                name: "outer",
                parent: "room",
                position: [10., 3., 0.],
                orientation: [0., 0., 1., 0.],
            },
        ];
        let attachments = [TileParent {
            node: "floor",
            parent: "inner",
        }];
        for edition in [Edition::K1, Edition::K2] {
            let pair = encode_static_tile_hierarchy(
                edition,
                "room",
                &meshes,
                None,
                &[],
                &[],
                TileHierarchy {
                    groups: &groups,
                    attachments: &attachments,
                },
            )
            .unwrap();
            let flat = crate::mdl::encode_static_tile(edition, "room", &meshes).unwrap();
            assert_eq!(pair.mdx, flat.mdx);
            let mdl = &pair.mdl[12..];
            let read = |at| u32::from_le_bytes(mdl[at..at + 4].try_into().unwrap()) as usize;
            let float = |at| f32::from_le_bytes(mdl[at..at + 4].try_into().unwrap());
            let root = read(40);
            let child = |at| {
                assert_eq!(read(at + 48), 1);
                let child = read(read(at + 44));
                assert_eq!(read(child + 12), at);
                child
            };
            let outer = child(root);
            let inner = child(outer);
            let mesh = child(inner);
            assert_eq!(mdl[outer + 4], 3);
            assert_eq!(mdl[inner + 4], 2);
            assert_eq!(mdl[mesh + 4], 1);
            assert_eq!([float(104), float(108), float(112)], [6., 1., 1.]);
            assert_eq!([float(116), float(120), float(124)], [8., 3., 1.]);
        }

        let cycle = [
            groups[0],
            TileGroup {
                parent: "inner",
                ..groups[1]
            },
        ];
        assert!(encode_static_tile_hierarchy(
            Edition::K1,
            "room",
            &meshes,
            None,
            &[],
            &[],
            TileHierarchy {
                groups: &cycle,
                attachments: &attachments
            },
        )
        .is_err());
    }
}

#[cfg(test)]
mod appearance_tests {
    use crate::mdl::{
        encode_animated_tile_hierarchy_with_mesh_appearance, Edition, StaticTileMesh,
        TileHierarchy, TileMeshAppearance, TileMeshProperties, TileMeshTransform, Vertex,
    };

    fn u32_at(data: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap())
    }

    fn u16_at(data: &[u8], offset: usize) -> u16 {
        u16::from_le_bytes(data[offset..offset + 2].try_into().unwrap())
    }

    #[test]
    fn static_render_appearance_writes_time_zero_rows_in_both_editions() {
        let vertices = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]].map(|position| Vertex {
            position,
            normal: [0., 0., 1.],
            uv: [position[0], position[1]],
        });
        let mesh = StaticTileMesh {
            node_name: "panel",
            texture: "stone",
            vertices: &vertices,
            triangles: &[[0, 1, 2]],
            lightmap: None,
        };
        let properties = TileMeshProperties {
            transforms: &[TileMeshTransform {
                mesh_index: 0,
                position: [2., 3., 4.],
                orientation: [0., 0., 0., 1.],
                scale: Some(2.),
            }],
            ..TileMeshProperties::default()
        };
        let appearance = TileMeshAppearance {
            mesh_index: 0,
            alpha: Some(0.625),
            self_illumination: Some([0.25, 0.5, 0.75]),
        };
        for edition in [Edition::K1, Edition::K2] {
            let encode = |appearance: &[TileMeshAppearance]| {
                encode_animated_tile_hierarchy_with_mesh_appearance(
                    edition,
                    "room",
                    &[mesh],
                    None,
                    &[],
                    &[],
                    TileHierarchy::default(),
                    &[],
                    &[],
                    &[],
                    &[],
                    &[],
                    properties,
                    appearance,
                )
            };
            let mut pair = encode(&[appearance]).unwrap();
            let original = encode(&[]).unwrap();
            assert_eq!(pair.mdx, original.mdx);
            let geometry = &pair.mdl[12..];
            let root = u32_at(geometry, 40) as usize;
            let children = u32_at(geometry, root + 44) as usize;
            let node = u32_at(geometry, children) as usize;
            let controllers = u32_at(geometry, node + 56) as usize;
            let data = u32_at(geometry, node + 68) as usize;
            assert_eq!(u32_at(geometry, node + 60), 5);
            for (index, (kind, values)) in [
                (8, &[2., 3., 4.][..]),
                (20, &[0., 0., 0., 1.][..]),
                (132, &[0.625][..]),
                (36, &[2.][..]),
                (100, &[0.25, 0.5, 0.75][..]),
            ]
            .into_iter()
            .enumerate()
            {
                let row = controllers + 16 * index;
                assert_eq!(u32_at(geometry, row), kind);
                assert_eq!(u16_at(geometry, row + 4), u16::MAX);
                assert_eq!(u16_at(geometry, row + 6), 1);
                assert_eq!(
                    u32_at(geometry, data + 4 * usize::from(u16_at(geometry, row + 8))),
                    0
                );
                assert_eq!(usize::from(geometry[row + 12]), values.len());
                let start = data + 4 * usize::from(u16_at(geometry, row + 10));
                for (column, value) in values.iter().enumerate() {
                    assert_eq!(f32::from_bits(u32_at(geometry, start + 4 * column)), *value);
                }
            }
            assert!(encode(&[appearance, appearance]).is_err());
            assert!(encode(&[TileMeshAppearance {
                mesh_index: 1,
                ..appearance
            }])
            .is_err());
            assert!(encode(&[TileMeshAppearance {
                alpha: Some(f32::NAN),
                ..appearance
            }])
            .is_err());
            let rotation = [-8.6888e-8_f32, -0., -0., 1.];
            let row = controllers + 16;
            let offset = 12 + data + 4 * usize::from(u16_at(geometry, row + 10));
            let mut expected = pair.mdl.clone();
            assert!(pair
                .set_mesh_orientation_controllers(&[("panel", rotation), ("missing", rotation)])
                .is_err());
            assert_eq!(pair.mdl, expected);
            for (field, value) in expected[offset..offset + 16]
                .chunks_exact_mut(4)
                .zip(rotation)
            {
                field.copy_from_slice(&value.to_le_bytes());
            }
            pair.set_mesh_orientation_controllers(&[("PANEL", rotation)])
                .unwrap();
            assert_eq!(pair.mdl, expected);
            assert_eq!(pair.mdx, original.mdx);
        }
    }
}
