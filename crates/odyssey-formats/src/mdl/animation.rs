//! Animation records for the PC Odyssey root and mesh nodes.

use super::{array, floats, invalid, short, word, ModelBytes};
use std::collections::{HashMap, HashSet};
use std::io::Result;

const FILE_PREFIX: usize = 12;
const MAX_ANIMATIONS: usize = 1024;
const MAX_EVENTS: usize = 1024;
const MAX_KEYS: usize = 8192;

#[derive(Clone, Copy, Debug)]
pub struct Keyframe<const N: usize> {
    pub time: f32,
    pub value: [f32; N],
}

/// Transform keys for a model node.
#[derive(Clone, Copy, Debug)]
pub enum AnimationTrack<'a> {
    Position(&'a [Keyframe<3>]),
    /// XYZ key value followed by the two XYZ control handles in file order.
    PositionBezier(&'a [Keyframe<9>]),
    /// Linear unit quaternions in XYZW order.
    Orientation(&'a [Keyframe<4>]),
    Scale(&'a [Keyframe<1>]),
    /// The key value followed by the two control handles in file order.
    ScaleBezier(&'a [Keyframe<3>]),
}

#[derive(Clone, Copy, Debug)]
pub struct AnimationEvent<'a> {
    pub time: f32,
    pub name: &'a str,
}

/// One named clip targeting the same root and child names as the static encoder.
#[derive(Clone, Copy, Debug)]
pub struct Animation<'a> {
    pub name: &'a str,
    pub length: f32,
    pub transition_time: f32,
    pub events: &'a [AnimationEvent<'a>],
    pub root_tracks: &'a [AnimationTrack<'a>],
    pub mesh_tracks: &'a [AnimationTrack<'a>],
}

/// Transform tracks bound to a named render mesh in the tile.
#[derive(Clone, Copy, Debug)]
pub struct TileAnimationMesh<'a> {
    pub node_name: &'a str,
    pub tracks: &'a [AnimationTrack<'a>],
}

/// One clip for the tile root and any subset of its direct render meshes.
#[derive(Clone, Copy, Debug)]
pub struct TileAnimation<'a> {
    pub name: &'a str,
    pub length: f32,
    pub transition_time: f32,
    pub events: &'a [AnimationEvent<'a>],
    pub root_tracks: &'a [AnimationTrack<'a>],
    pub meshes: &'a [TileAnimationMesh<'a>],
}

pub(super) fn append<'a>(
    model: &mut ModelBytes,
    edition: super::Edition,
    root_name: &str,
    mesh_names: impl Iterator<Item = &'a str>,
    geometry_nodes: u32,
    animations: &[TileAnimation<'_>],
) -> Result<()> {
    if animations.is_empty() {
        return Ok(());
    }
    if animations.len() > MAX_ANIMATIONS {
        return Err(invalid("too many animations"));
    }
    let mesh_ids: HashMap<_, _> = mesh_names
        .enumerate()
        .map(|(index, name)| (name.to_ascii_lowercase(), (index + 1) as u16))
        .collect();
    let table = reserve(&mut model.mdl, 4 * animations.len())?;
    let mut names = HashSet::new();
    for (i, clip) in animations.iter().enumerate() {
        if !names.insert(clip.name.to_ascii_lowercase()) {
            return Err(invalid("duplicate animation name"));
        }
        let mut meshes = Vec::with_capacity(clip.meshes.len());
        let mut seen = HashSet::new();
        for mesh in clip.meshes {
            let id = *mesh_ids
                .get(&mesh.node_name.to_ascii_lowercase())
                .ok_or_else(|| invalid("animation target is not a tile render mesh"))?;
            if !seen.insert(id) {
                return Err(invalid("duplicate animation mesh target"));
            }
            if !mesh.tracks.is_empty() {
                meshes.push((id, mesh.tracks));
            }
        }
        meshes.sort_unstable_by_key(|(id, _)| *id);
        let offset = write_clip(
            &mut model.mdl,
            edition,
            root_name,
            geometry_nodes,
            clip,
            &meshes,
        )?;
        word(&mut model.mdl, table + 4 * i, relative(offset) as u32);
    }
    let size = relative(model.mdl.len());
    word(&mut model.mdl, 4, size as u32);
    array(
        &mut model.mdl,
        FILE_PREFIX + 88,
        relative(table),
        animations.len(),
    );
    Ok(())
}

fn write_clip(
    mdl: &mut Vec<u8>,
    edition: super::Edition,
    root_name: &str,
    geometry_nodes: u32,
    clip: &TileAnimation<'_>,
    meshes: &[(u16, &[AnimationTrack<'_>])],
) -> Result<usize> {
    if !clip.length.is_finite()
        || clip.length < 0.
        || !clip.transition_time.is_finite()
        || clip.transition_time < 0.
    {
        return Err(invalid(
            "animation length and transition must be finite and non-negative",
        ));
    }
    if clip.events.len() > MAX_EVENTS {
        return Err(invalid("too many animation events"));
    }
    let header = reserve(mdl, 136)?;
    let events = reserve(mdl, clip.events.len() * 36)?;
    let mut last_event = 0.;
    for (i, event) in clip.events.iter().enumerate() {
        if !event.time.is_finite() || event.time < last_event || event.time > clip.length {
            return Err(invalid("animation events must be ordered within the clip"));
        }
        last_event = event.time;
        let at = events + 36 * i;
        floats(mdl, at, &[event.time]);
        write_name(mdl, at + 4, event.name)?;
    }

    let root = reserve(mdl, 80)?;
    let links = reserve(mdl, 4 * meshes.len())?;
    write_node(mdl, root, 0, header, None, clip.root_tracks, clip.length)?;
    for (index, &(id, tracks)) in meshes.iter().enumerate() {
        let mesh = reserve(mdl, 80)?;
        write_node(mdl, mesh, id, header, Some(root), tracks, clip.length)?;
        word(mdl, links + index * 4, relative(mesh) as u32);
    }
    if !meshes.is_empty() {
        array(mdl, root + 44, relative(links), meshes.len());
    }

    let pointers = match edition {
        super::Edition::K1 => [4273392, 4451552],
        super::Edition::K2 => [4284816, 4522928],
    };
    word(mdl, header, pointers[0]);
    word(mdl, header + 4, pointers[1]);
    write_name(mdl, header + 8, clip.name)?;
    word(mdl, header + 40, relative(root) as u32);
    word(mdl, header + 44, geometry_nodes); // The count includes unkeyed geometry.
    mdl[header + 76] = 5; // Animation geometry.
    floats(mdl, header + 80, &[clip.length, clip.transition_time]);
    write_name(mdl, header + 88, root_name)?;
    array(mdl, header + 120, relative(events), clip.events.len());
    Ok(header)
}

fn write_node(
    mdl: &mut Vec<u8>,
    node: usize,
    id: u16,
    header: usize,
    parent: Option<usize>,
    tracks: &[AnimationTrack<'_>],
    length: f32,
) -> Result<()> {
    short(mdl, node, 1); // Dummy node, bound by model node ID.
    short(mdl, node + 2, id);
    short(mdl, node + 4, id);
    word(mdl, node + 8, relative(header) as u32);
    if let Some(parent) = parent {
        word(mdl, node + 12, relative(parent) as u32);
    }
    floats(mdl, node + 28, &[1.]);

    let mut ordered = [None, None, None];
    for track in tracks {
        let kind = match track {
            AnimationTrack::Position(_) | AnimationTrack::PositionBezier(_) => 0,
            AnimationTrack::Orientation(_) => 1,
            AnimationTrack::Scale(_) | AnimationTrack::ScaleBezier(_) => 2,
        };
        if ordered[kind].replace(*track).is_some() {
            return Err(invalid("duplicate animation track on one node"));
        }
    }
    let table = reserve(mdl, 16 * tracks.len())?;
    let data = mdl.len();
    for (i, track) in ordered.into_iter().flatten().enumerate() {
        let at = table + 16 * i;
        match track {
            AnimationTrack::Position(keys) => write_track(mdl, at, data, 8, keys, length, false)?,
            AnimationTrack::PositionBezier(keys) => {
                write_track(mdl, at, data, 8, keys, length, true)?
            }
            AnimationTrack::Orientation(keys) => {
                if keys.iter().any(|key| {
                    (key.value.iter().map(|value| value * value).sum::<f32>() - 1.).abs() > 0.001
                }) {
                    return Err(invalid("orientation keys must be unit quaternions"));
                }
                write_track(mdl, at, data, 20, keys, length, false)?;
            }
            AnimationTrack::Scale(keys) => write_track(mdl, at, data, 36, keys, length, false)?,
            AnimationTrack::ScaleBezier(keys) => {
                write_track(mdl, at, data, 36, keys, length, true)?
            }
        }
    }
    array(mdl, node + 56, relative(table), tracks.len());
    let floats_count = (mdl.len() - data) / 4;
    array(mdl, node + 68, relative(data), floats_count);
    Ok(())
}

fn write_track<const N: usize>(
    mdl: &mut Vec<u8>,
    at: usize,
    start: usize,
    kind: u32,
    keys: &[Keyframe<N>],
    length: f32,
    bezier: bool,
) -> Result<()> {
    if keys.is_empty() || keys.len() > MAX_KEYS {
        return Err(invalid("animation track has an invalid number of keys"));
    }
    if keys.iter().any(|key| {
        !key.time.is_finite()
            || key.time < 0.
            || key.time > length
            || key.value.iter().any(|value| !value.is_finite())
    }) || keys.windows(2).any(|pair| pair[0].time >= pair[1].time)
    {
        return Err(invalid(
            "animation keys must be finite and strictly ordered within the clip",
        ));
    }

    let key_index = (mdl.len() - start) / 4;
    let value_index = key_index + keys.len();
    let end = value_index + N * keys.len();
    if end > u16::MAX as usize {
        return Err(invalid(
            "animation node exceeds its 16-bit controller data indexes",
        ));
    }
    let data = reserve(mdl, (N + 1) * keys.len() * 4)?;
    let values = data + 4 * keys.len();
    for (i, key) in keys.iter().enumerate() {
        floats(mdl, data + 4 * i, &[key.time]);
        floats(mdl, values + 4 * N * i, &key.value);
    }
    word(mdl, at, kind);
    short(mdl, at + 4, u16::MAX);
    short(mdl, at + 6, keys.len() as u16);
    short(mdl, at + 8, key_index as u16);
    short(mdl, at + 10, value_index as u16);
    mdl[at + 12] = if bezier {
        (N as u8 / 3) | 0x10
    } else {
        N as u8
    };
    Ok(())
}

fn write_name(mdl: &mut [u8], at: usize, name: &str) -> Result<()> {
    if !(1..32).contains(&name.len()) || !name.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(invalid(
            "animation names must be 1 to 31 printable non-space ASCII bytes",
        ));
    }
    mdl[at..at + name.len()].copy_from_slice(name.as_bytes());
    Ok(())
}

fn relative(offset: usize) -> usize {
    offset - FILE_PREFIX
}

fn reserve(mdl: &mut Vec<u8>, count: usize) -> Result<usize> {
    let at = mdl.len();
    let end = at
        .checked_add(count)
        .filter(|&end| relative(end) <= u32::MAX as usize)
        .ok_or_else(|| invalid("animated MDL exceeds the 32-bit geometry size"))?;
    mdl.resize(end, 0);
    Ok(at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdl::{encode_animated_mesh, encode_static_mesh, Edition, Vertex};

    const VERTICES: [Vertex; 3] = [
        Vertex {
            position: [0., 0., 0.],
            normal: [0., 0., 1.],
            uv: [0., 0.],
        },
        Vertex {
            position: [2., 0., 0.],
            normal: [0., 0., 1.],
            uv: [1., 0.],
        },
        Vertex {
            position: [0., 2., 0.],
            normal: [0., 0., 1.],
            uv: [0., 1.],
        },
    ];
    const FACES: [[u16; 3]; 1] = [[0, 1, 2]];

    #[test]
    fn root_only_animation_preserves_static_geometry_and_mdx() {
        let clip = Animation {
            name: "raise",
            length: 1.,
            transition_time: 0.125,
            events: &[AnimationEvent {
                time: 0.5,
                name: "spark",
            }],
            root_tracks: &[AnimationTrack::Position(&[
                Keyframe {
                    time: 0.,
                    value: [0.; 3],
                },
                Keyframe {
                    time: 1.,
                    value: [0., 0., 1.],
                },
            ])],
            mesh_tracks: &[],
        };

        for edition in [Edition::K1, Edition::K2] {
            let base = encode_static_mesh(edition, "floor", "stone", &VERTICES, &FACES).unwrap();
            let empty =
                encode_animated_mesh(edition, "floor", "stone", &VERTICES, &FACES, None, &[])
                    .unwrap();
            let animated =
                encode_animated_mesh(edition, "floor", "stone", &VERTICES, &FACES, None, &[clip])
                    .unwrap();

            assert_eq!(empty.mdl, base.mdl);
            assert_eq!(empty.mdx, base.mdx);
            assert_eq!(animated.mdx, base.mdx);
            assert_eq!(&animated.mdl[12..100], &base.mdl[12..100]);
            assert_eq!(&animated.mdl[112..base.mdl.len()], &base.mdl[112..]);
            let read =
                |at| u32::from_le_bytes(animated.mdl[at..at + 4].try_into().unwrap()) as usize;
            assert_eq!(read(4) + FILE_PREFIX, animated.mdl.len());
            assert_eq!(read(104), 1);
            let table = FILE_PREFIX + read(100);
            let header = FILE_PREFIX + read(table);
            let root = FILE_PREFIX + read(header + 40);
            assert_eq!(read(header + 44), 2);
            assert_eq!(read(root + 48), 0);
            assert_eq!(read(root + 60), 1);
        }
    }

    #[test]
    fn animated_tile_uses_geometry_ids_and_preserves_unkeyed_meshes() {
        use crate::mdl::{encode_animated_tile, encode_static_tile, StaticTileMesh};

        let meshes = ["front", "middle", "back"].map(|name| StaticTileMesh {
            node_name: name,
            texture: "stone",
            vertices: &VERTICES,
            triangles: &FACES,
            lightmap: None,
        });
        let front = [AnimationTrack::Scale(&[Keyframe {
            time: 0.,
            value: [0.5],
        }])];
        let back = [AnimationTrack::Position(&[Keyframe {
            time: 1.,
            value: [1., 2., 3.],
        }])];
        let targets = [
            TileAnimationMesh {
                node_name: "back",
                tracks: &back,
            },
            TileAnimationMesh {
                node_name: "Front",
                tracks: &front,
            },
        ];
        let clip = TileAnimation {
            name: "move",
            length: 1.,
            transition_time: 0.,
            events: &[],
            root_tracks: &[],
            meshes: &targets,
        };
        for edition in [Edition::K1, Edition::K2] {
            let base = encode_static_tile(edition, "floor", &meshes).unwrap();
            let pair =
                encode_animated_tile(edition, "floor", &meshes, None, &[], &[], &[clip]).unwrap();
            assert_eq!(pair.mdx, base.mdx);
            assert_eq!(&pair.mdl[112..base.mdl.len()], &base.mdl[112..]);
            let read = |at| u32::from_le_bytes(pair.mdl[at..at + 4].try_into().unwrap()) as usize;
            let header = FILE_PREFIX + read(FILE_PREFIX + read(100));
            let root = FILE_PREFIX + read(header + 40);
            let children = FILE_PREFIX + read(root + 44);
            assert_eq!(read(header + 44), 4);
            assert_eq!(read(root + 48), 2);
            for (index, id, controller) in [(0, 1, 36), (1, 3, 8)] {
                let child = FILE_PREFIX + read(children + index * 4);
                let id_at = u16::from_le_bytes(pair.mdl[child + 4..child + 6].try_into().unwrap());
                assert_eq!(id_at, id);
                assert_eq!(read(child + 12), root - FILE_PREFIX);
                assert_eq!(read(FILE_PREFIX + read(child + 56)), controller);
            }
        }
        for targets in [
            [targets[0], targets[0]],
            [
                targets[0],
                TileAnimationMesh {
                    node_name: "other",
                    tracks: &front,
                },
            ],
        ] {
            assert!(encode_animated_tile(
                Edition::K1,
                "floor",
                &meshes,
                None,
                &[],
                &[],
                &[TileAnimation {
                    meshes: &targets,
                    ..clip
                }]
            )
            .is_err());
        }
    }

    #[test]
    fn rejects_duplicate_tracks_unordered_keys_and_invalid_rotation() {
        let keys = [Keyframe {
            time: 0.5,
            value: [0.; 3],
        }];
        let position = AnimationTrack::Position(&keys);
        let unordered = AnimationTrack::Position(&[
            Keyframe {
                time: 0.5,
                value: [0.; 3],
            },
            Keyframe {
                time: 0.5,
                value: [2.; 3],
            },
        ]);
        let rotation = AnimationTrack::Orientation(&[Keyframe {
            time: 0.5,
            value: [1., 1., 0., 0.],
        }]);
        for (tracks, message) in [
            (&[position, position][..], "duplicate animation track"),
            (&[unordered][..], "strictly ordered"),
            (&[rotation][..], "unit quaternions"),
        ] {
            let clip = Animation {
                name: "raise",
                length: 1.,
                transition_time: 0.,
                events: &[],
                root_tracks: tracks,
                mesh_tracks: &[],
            };
            let result = encode_animated_mesh(
                Edition::K2,
                "floor",
                "stone",
                &VERTICES,
                &FACES,
                None,
                &[clip],
            );
            assert!(matches!(result, Err(err) if err.to_string().contains(message)));
        }
    }
}
