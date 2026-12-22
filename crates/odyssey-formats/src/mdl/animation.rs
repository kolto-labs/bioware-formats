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

/// An orientation key storing the original Odyssey 11/11/10-bit word.
#[derive(Clone, Copy, Debug)]
pub struct PackedOrientationKey {
    pub time: f32,
    pub word: u32,
}

impl PackedOrientationKey {
    /// Quantize a unit XYZW quaternion using the non-negative W hemisphere.
    pub fn from_quaternion(time: f32, rotation: [f32; 4]) -> Result<Self> {
        validate_orientation(rotation)?;
        let [mut x, mut y, mut z, w] = rotation;
        if w < 0. {
            [x, y, z] = [-x, -y, -z];
        }
        let component =
            |value: f32, scale: f64| ((1. + f64::from(value.clamp(-1., 1.))) * scale) as u32;
        let word = component(x, 1023.) | (component(y, 1023.) << 11) | (component(z, 511.) << 22);
        Ok(Self { time, word })
    }
}

/// Decode Odyssey's packed orientation to XYZW. The scalar component is implicit.
pub fn decode_packed_orientation(word: u32) -> [f32; 4] {
    let x = (word & 0x7ff) as f32 / 1023. - 1.;
    let y = ((word >> 11) & 0x7ff) as f32 / 1023. - 1.;
    let z = (word >> 22) as f32 / 511. - 1.;
    let w = (1. - (x * x + y * y + z * z)).max(0.).sqrt();
    [x, y, z, w]
}

pub(super) fn validate_orientation(rotation: [f32; 4]) -> Result<()> {
    let square_length = rotation.iter().map(|value| value * value).sum::<f32>();
    if !square_length.is_finite() || (square_length - 1.).abs() > 0.001 {
        return Err(invalid("orientation keys must be unit quaternions"));
    }
    Ok(())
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

/// A scalar animation controller on an Odyssey light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightScalarProperty {
    Radius,
    ShadowRadius,
    VerticalDisplacement,
    Multiplier,
}

impl LightScalarProperty {
    fn controller_id(self) -> u32 {
        match self {
            Self::Radius => 88,
            Self::ShadowRadius => 96,
            Self::VerticalDisplacement => 100,
            Self::Multiplier => 140,
        }
    }
}

/// Timed light values. Bézier rows store the value followed by two handles.
#[derive(Clone, Copy, Debug)]
pub enum TileLightTrack<'a> {
    Color(&'a [Keyframe<3>]),
    ColorBezier(&'a [Keyframe<9>]),
    Scalar(LightScalarProperty, &'a [Keyframe<1>]),
    ScalarBezier(LightScalarProperty, &'a [Keyframe<3>]),
}

/// Particle controller values in native component order.
#[derive(Clone, Copy, Debug)]
pub enum EmitterCurve<'a> {
    Scalar(&'a [Keyframe<1>]),
    ScalarBezier(&'a [Keyframe<3>]),
    Color(&'a [Keyframe<3>]),
    ColorBezier(&'a [Keyframe<9>]),
}

/// A timed controller on a tile node.
#[derive(Clone, Copy, Debug)]
pub enum TileNodeTrack<'a> {
    Transform(AnimationTrack<'a>),
    PackedOrientation(&'a [PackedOrientationKey]),
    Light(TileLightTrack<'a>),
    /// Opacity of a render mesh.
    MeshAlpha(&'a [Keyframe<1>]),
    /// Opacity followed by its two scalar control handles in file order.
    MeshAlphaBezier(&'a [Keyframe<3>]),
    /// RGB self-illumination of a render mesh.
    MeshSelfIllumination(&'a [Keyframe<3>]),
    /// RGB self-illumination followed by its two RGB control handles in file order.
    MeshSelfIlluminationBezier(&'a [Keyframe<9>]),
    /// Non-negative particle births per second on an emitter node.
    EmitterBirthRate(&'a [Keyframe<1>]),
    Emitter {
        kind: u32,
        curve: EmitterCurve<'a>,
    },
}

impl TileNodeTrack<'_> {
    fn controller_id(self) -> u32 {
        match self {
            Self::Transform(AnimationTrack::Position(_) | AnimationTrack::PositionBezier(_)) => 8,
            Self::Transform(AnimationTrack::Orientation(_)) | Self::PackedOrientation(_) => 20,
            Self::Transform(AnimationTrack::Scale(_) | AnimationTrack::ScaleBezier(_)) => 36,
            Self::EmitterBirthRate(_) => 88,
            Self::Emitter { kind, .. } => kind,
            Self::MeshSelfIllumination(_) | Self::MeshSelfIlluminationBezier(_) => 100,
            Self::MeshAlpha(_) | Self::MeshAlphaBezier(_) => 132,
            Self::Light(TileLightTrack::Color(_) | TileLightTrack::ColorBezier(_)) => 76,
            Self::Light(
                TileLightTrack::Scalar(property, _) | TileLightTrack::ScalarBezier(property, _),
            ) => property.controller_id(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TileAnimationNode<'a> {
    pub node_name: &'a str,
    pub tracks: &'a [TileNodeTrack<'a>],
}

/// A clip targeting named nodes in the geometry hierarchy.
#[derive(Clone, Copy, Debug)]
pub struct TileHierarchyAnimation<'a> {
    pub name: &'a str,
    pub length: f32,
    pub transition_time: f32,
    pub events: &'a [AnimationEvent<'a>],
    pub nodes: &'a [TileAnimationNode<'a>],
}

pub(super) fn append<'a>(
    model: &mut ModelBytes,
    edition: super::Edition,
    root_name: &'a str,
    mesh_names: impl Iterator<Item = &'a str>,
    geometry_nodes: u32,
    animations: &[TileAnimation<'_>],
) -> Result<()> {
    if animations.is_empty() {
        return Ok(());
    }
    let names: Vec<_> = std::iter::once(root_name).chain(mesh_names).collect();
    let tracks: Vec<Vec<_>> = animations
        .iter()
        .map(|clip| {
            std::iter::once(clip.root_tracks)
                .chain(clip.meshes.iter().map(|mesh| mesh.tracks))
                .map(|tracks| {
                    tracks
                        .iter()
                        .copied()
                        .map(TileNodeTrack::Transform)
                        .collect::<Vec<_>>()
                })
                .collect()
        })
        .collect();
    let nodes: Vec<Vec<_>> = animations
        .iter()
        .zip(&tracks)
        .map(|(clip, tracks)| {
            std::iter::once(root_name)
                .chain(clip.meshes.iter().map(|mesh| mesh.node_name))
                .zip(tracks)
                .map(|(node_name, tracks)| TileAnimationNode { node_name, tracks })
                .collect()
        })
        .collect();
    let clips: Vec<_> = animations
        .iter()
        .zip(&nodes)
        .map(|(clip, nodes)| TileHierarchyAnimation {
            name: clip.name,
            length: clip.length,
            transition_time: clip.transition_time,
            events: clip.events,
            nodes,
        })
        .collect();
    append_hierarchy(
        model,
        edition,
        &names,
        &vec![0; names.len()],
        geometry_nodes,
        1..names.len(),
        0..0,
        0..0,
        &clips,
    )
}

struct ClipNode<'a> {
    tracks: &'a [TileNodeTrack<'a>],
    children: Vec<usize>,
    included: bool,
    specified: bool,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn append_hierarchy(
    model: &mut ModelBytes,
    edition: super::Edition,
    names: &[&str],
    parents: &[usize],
    geometry_nodes: u32,
    render_meshes: std::ops::Range<usize>,
    lights: std::ops::Range<usize>,
    emitters: std::ops::Range<usize>,
    animations: &[TileHierarchyAnimation<'_>],
) -> Result<()> {
    if animations.is_empty() {
        return Ok(());
    }
    if animations.len() > MAX_ANIMATIONS {
        return Err(invalid("too many animations"));
    }
    let ids: HashMap<_, _> = names
        .iter()
        .enumerate()
        .filter(|(_, name)| !name.is_empty())
        .map(|(id, name)| (name.to_ascii_lowercase(), id))
        .collect();
    let table = reserve(&mut model.mdl, 4 * animations.len())?;
    let mut clip_names = HashSet::new();
    for (i, clip) in animations.iter().enumerate() {
        if !clip_names.insert(clip.name.to_ascii_lowercase()) {
            return Err(invalid("duplicate animation name"));
        }
        let mut nodes: Vec<_> = names
            .iter()
            .map(|_| ClipNode {
                tracks: &[],
                children: Vec::new(),
                included: false,
                specified: false,
            })
            .collect();
        nodes[0].included = true;
        for target in clip.nodes {
            let id = *ids
                .get(&target.node_name.to_ascii_lowercase())
                .ok_or_else(|| invalid("animation target is not an animatable tile node"))?;
            if std::mem::replace(&mut nodes[id].specified, true) {
                return Err(invalid("duplicate animation node target"));
            }
            if !emitters.contains(&id)
                && target
                    .tracks
                    .iter()
                    .any(|track| matches!(track, TileNodeTrack::EmitterBirthRate(_)))
            {
                return Err(invalid("birth-rate keys require an emitter node"));
            }
            if !emitters.contains(&id)
                && target
                    .tracks
                    .iter()
                    .any(|track| matches!(track, TileNodeTrack::Emitter { .. }))
            {
                return Err(invalid("particle animation keys require an emitter node"));
            }
            if !render_meshes.contains(&id)
                && target.tracks.iter().any(|track| {
                    matches!(
                        track,
                        TileNodeTrack::MeshAlpha(_)
                            | TileNodeTrack::MeshAlphaBezier(_)
                            | TileNodeTrack::MeshSelfIllumination(_)
                            | TileNodeTrack::MeshSelfIlluminationBezier(_)
                    )
                })
            {
                return Err(invalid(
                    "mesh alpha and self-illumination keys require a render mesh",
                ));
            }
            if !lights.contains(&id)
                && target
                    .tracks
                    .iter()
                    .any(|track| matches!(track, TileNodeTrack::Light(_)))
            {
                return Err(invalid("light animation keys require a light node"));
            }
            if !target.tracks.is_empty() {
                nodes[id].tracks = target.tracks;
                let mut ancestor = id;
                while !nodes[ancestor].included {
                    nodes[ancestor].included = true;
                    ancestor = parents[ancestor];
                }
            }
        }
        for (id, &parent) in parents.iter().enumerate().skip(1) {
            if nodes[id].included {
                nodes[parent].children.push(id);
            }
        }
        let offset = write_clip(
            &mut model.mdl,
            edition,
            names[0],
            geometry_nodes,
            clip,
            &nodes,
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
    clip: &TileHierarchyAnimation<'_>,
    nodes: &[ClipNode<'_>],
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
    let mut pending = vec![(0, None)];
    while let Some((id, parent)) = pending.pop() {
        let node = if id == 0 { root } else { reserve(mdl, 80)? };
        if let Some((_, link)) = parent {
            word(mdl, link, relative(node) as u32);
        }
        let children = &nodes[id].children;
        let links = reserve(mdl, 4 * children.len())?;
        if !children.is_empty() {
            array(mdl, node + 44, relative(links), children.len());
        }
        write_node(
            mdl,
            node,
            id as u16,
            header,
            parent.map(|(offset, _)| offset),
            nodes[id].tracks,
            clip.length,
        )?;
        pending.extend(
            children
                .iter()
                .enumerate()
                .rev()
                .map(|(index, &child)| (child, Some((node, links + 4 * index)))),
        );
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
    tracks: &[TileNodeTrack<'_>],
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

    let mut ordered: Vec<_> = tracks
        .iter()
        .map(|&track| (track.controller_id(), track))
        .collect();
    ordered.sort_unstable_by_key(|(kind, _)| *kind);
    if ordered.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(invalid("duplicate animation track on one node"));
    }
    let table = reserve(mdl, 16 * tracks.len())?;
    let data = mdl.len();
    for (i, (_, track)) in ordered.into_iter().enumerate() {
        let at = table + 16 * i;
        match track {
            TileNodeTrack::Transform(AnimationTrack::Position(keys)) => {
                write_track(mdl, at, data, 8, keys, length, false)?
            }
            TileNodeTrack::Transform(AnimationTrack::PositionBezier(keys)) => {
                write_track(mdl, at, data, 8, keys, length, true)?
            }
            TileNodeTrack::Transform(AnimationTrack::Orientation(keys)) => {
                for key in keys {
                    validate_orientation(key.value)?;
                }
                write_track(mdl, at, data, 20, keys, length, false)?;
            }
            TileNodeTrack::PackedOrientation(keys) => {
                validate_times(keys.iter().map(|key| key.time), keys.len(), length)?;
                let data = reserve_track(mdl, at, data, 20, keys.len(), 1, 2)?;
                let values = data + 4 * keys.len();
                for (i, key) in keys.iter().enumerate() {
                    floats(mdl, data + 4 * i, &[key.time]);
                    word(mdl, values + 4 * i, key.word);
                }
            }
            TileNodeTrack::Transform(AnimationTrack::Scale(keys)) => {
                write_track(mdl, at, data, 36, keys, length, false)?
            }
            TileNodeTrack::Transform(AnimationTrack::ScaleBezier(keys)) => {
                write_track(mdl, at, data, 36, keys, length, true)?
            }
            TileNodeTrack::EmitterBirthRate(keys) => {
                if keys.iter().any(|key| key.value[0] < 0.) {
                    return Err(invalid("emitter birth-rate keys must be non-negative"));
                }
                write_track(mdl, at, data, 88, keys, length, false)?;
            }
            TileNodeTrack::Emitter { kind, curve } => {
                match (super::emitter_animation_columns(kind), curve) {
                    (Some(1), EmitterCurve::Scalar(keys)) => {
                        if kind == 88 && keys.iter().any(|key| key.value[0] < 0.) {
                            return Err(invalid("emitter birth-rate keys must be non-negative"));
                        }
                        write_track(mdl, at, data, kind, keys, length, false)?;
                    }
                    (Some(1), EmitterCurve::ScalarBezier(keys)) => {
                        if kind == 88 && keys.iter().any(|key| key.value[0] < 0.) {
                            return Err(invalid("emitter birth-rate keys must be non-negative"));
                        }
                        write_track(mdl, at, data, kind, keys, length, true)?;
                    }
                    (Some(3), EmitterCurve::Color(keys)) => {
                        write_track(mdl, at, data, kind, keys, length, false)?;
                    }
                    (Some(3), EmitterCurve::ColorBezier(keys)) => {
                        write_track(mdl, at, data, kind, keys, length, true)?;
                    }
                    _ => return Err(invalid("unsupported emitter controller or key width")),
                }
            }
            TileNodeTrack::MeshSelfIllumination(keys) => {
                write_track(mdl, at, data, 100, keys, length, false)?;
            }
            TileNodeTrack::MeshSelfIlluminationBezier(keys) => {
                write_track(mdl, at, data, 100, keys, length, true)?;
            }
            TileNodeTrack::MeshAlphaBezier(keys) => {
                write_track(mdl, at, data, 132, keys, length, true)?;
            }
            TileNodeTrack::MeshAlpha(keys) => {
                write_track(mdl, at, data, 132, keys, length, false)?;
            }
            TileNodeTrack::Light(light) => match light {
                TileLightTrack::Color(keys) => write_track(mdl, at, data, 76, keys, length, false)?,
                TileLightTrack::ColorBezier(keys) => {
                    write_track(mdl, at, data, 76, keys, length, true)?
                }
                TileLightTrack::Scalar(property, keys) => {
                    write_track(mdl, at, data, property.controller_id(), keys, length, false)?;
                }
                TileLightTrack::ScalarBezier(property, keys) => {
                    write_track(mdl, at, data, property.controller_id(), keys, length, true)?;
                }
            },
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
    validate_times(keys.iter().map(|key| key.time), keys.len(), length)?;
    if keys
        .iter()
        .any(|key| key.value.iter().any(|value| !value.is_finite()))
    {
        return Err(invalid("animation key values must be finite"));
    }
    let columns = if bezier {
        (N as u8 / 3) | 0x10
    } else {
        N as u8
    };
    let data = reserve_track(mdl, at, start, kind, keys.len(), N, columns)?;
    let values = data + 4 * keys.len();
    for (i, key) in keys.iter().enumerate() {
        floats(mdl, data + 4 * i, &[key.time]);
        floats(mdl, values + 4 * N * i, &key.value);
    }
    Ok(())
}

fn validate_times(times: impl Iterator<Item = f32>, count: usize, length: f32) -> Result<()> {
    if !(1..=MAX_KEYS).contains(&count) {
        return Err(invalid("animation track has an invalid number of keys"));
    }
    let mut previous = f32::NEG_INFINITY;
    for time in times {
        if !time.is_finite() || time < 0. || time > length || time <= previous {
            return Err(invalid(
                "animation keys must be finite and strictly ordered within the clip",
            ));
        }
        previous = time;
    }
    Ok(())
}

fn reserve_track(
    mdl: &mut Vec<u8>,
    at: usize,
    start: usize,
    kind: u32,
    count: usize,
    words_per_value: usize,
    columns: u8,
) -> Result<usize> {
    let key_index = (mdl.len() - start) / 4;
    let value_index = key_index + count;
    if value_index + words_per_value * count > u16::MAX as usize {
        return Err(invalid(
            "animation node exceeds its 16-bit controller data indexes",
        ));
    }
    let data = reserve(mdl, (words_per_value + 1) * count * 4)?;
    word(mdl, at, kind);
    short(mdl, at + 4, u16::MAX);
    short(mdl, at + 6, count as u16);
    short(mdl, at + 8, key_index as u16);
    short(mdl, at + 10, value_index as u16);
    mdl[at + 12] = columns;
    Ok(data)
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
            let mut donor = pair.mdl.clone();
            let static_root = FILE_PREFIX + read(52);
            let static_children = FILE_PREFIX + read(static_root + 44);
            donor[static_children..static_children + 12].rotate_left(4);
            donor[children..children + 8].rotate_left(4);
            let restored = pair.with_source_node_numbering(&donor).unwrap();
            assert_eq!(restored.mdl, donor);
            assert_eq!(restored.mdx, base.mdx);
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
    fn keeps_unkeyed_ancestors_and_writes_birth_rate_on_emitter() {
        use crate::mdl::{
            encode_animated_tile_hierarchy, StaticTileEmitter, TileGroup, TileHierarchy, TileParent,
        };
        let emitters = [StaticTileEmitter {
            node_name: "smoke",
            ..Default::default()
        }];
        let groups = [TileGroup {
            name: "pivot",
            parent: "room",
            position: [1., 2., 3.],
            orientation: [0., 0., 0., 1.],
        }];
        let hierarchy = TileHierarchy {
            groups: &groups,
            attachments: &[TileParent {
                node: "smoke",
                parent: "pivot",
            }],
        };
        let tracks = [TileNodeTrack::EmitterBirthRate(&[
            Keyframe {
                time: 0.,
                value: [4.],
            },
            Keyframe {
                time: 1.,
                value: [0.],
            },
        ])];
        let clip = TileHierarchyAnimation {
            name: "pulse",
            length: 1.,
            transition_time: 0.,
            events: &[],
            nodes: &[TileAnimationNode {
                node_name: "smoke",
                tracks: &tracks,
            }],
        };
        for edition in [Edition::K1, Edition::K2] {
            let pair = encode_animated_tile_hierarchy(
                edition,
                "room",
                &[],
                None,
                &[],
                &emitters,
                hierarchy,
                &[clip],
            )
            .unwrap();
            let u = |at: usize| {
                u32::from_le_bytes(pair.mdl[12 + at..16 + at].try_into().unwrap()) as usize
            };
            let root = u(u(u(88)) + 40);
            let pivot = u(u(root + 44));
            let smoke = u(u(pivot + 44));
            assert_eq!(u(pivot + 12), root);
            assert_eq!(u(smoke + 12), pivot);
            assert_eq!(u(pivot + 60), 0);
            assert_eq!(u(smoke + 60), 1);
            assert_eq!(u(u(smoke + 56)), 88);
        }
        let invalid = [TileAnimationNode {
            node_name: "pivot",
            tracks: &tracks,
        }];
        assert!(encode_animated_tile_hierarchy(
            Edition::K1,
            "room",
            &[],
            None,
            &[],
            &emitters,
            hierarchy,
            &[TileHierarchyAnimation {
                nodes: &invalid,
                ..clip
            }],
        )
        .is_err());
    }

    #[test]
    fn packed_orientation_uses_one_word_with_marker_two_in_both_editions() {
        use crate::mdl::{encode_animated_tile_hierarchy, StaticTileMesh, TileHierarchy};

        let identity = PackedOrientationKey::from_quaternion(0., [0., 0., 0., 1.]).unwrap();
        assert_eq!(identity.word, 1023 | (1023 << 11) | (511 << 22));
        let q = [0., 0., 0.6, -0.8];
        let turn = PackedOrientationKey::from_quaternion(1., q).unwrap();
        assert_eq!(
            turn.word,
            PackedOrientationKey::from_quaternion(1., q.map(|v| -v))
                .unwrap()
                .word
        );
        let [x, y, z, w] = decode_packed_orientation(turn.word);
        assert_eq!([x, y], [0.; 2]);
        assert!((z + 0.6).abs() < 0.002 && (w - 0.8).abs() < 0.002);

        let mesh = StaticTileMesh {
            node_name: "floor",
            texture: "stone",
            vertices: &VERTICES,
            triangles: &FACES,
            lightmap: None,
        };
        let packed = [identity, turn];
        let scales = [Keyframe {
            time: 0.,
            value: [1.],
        }];
        let tracks = [
            TileNodeTrack::PackedOrientation(&packed),
            TileNodeTrack::Transform(AnimationTrack::Scale(&scales)),
        ];
        let clip = TileHierarchyAnimation {
            name: "turn",
            length: 1.,
            transition_time: 0.,
            events: &[],
            nodes: &[TileAnimationNode {
                node_name: "floor",
                tracks: &tracks,
            }],
        };
        for edition in [Edition::K1, Edition::K2] {
            let pair = encode_animated_tile_hierarchy(
                edition,
                "room",
                &[mesh],
                None,
                &[],
                &[],
                TileHierarchy::default(),
                &[clip],
            )
            .unwrap();
            let data = &pair.mdl[FILE_PREFIX..];
            let read = |at| u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
            let h = |at| u16::from_le_bytes(data[at..at + 2].try_into().unwrap()) as usize;
            let root = read(read(read(88)) + 40);
            let child = read(read(root + 44));
            let controllers = read(child + 56);
            let values = read(child + 68);
            assert_eq!(read(controllers), 20);
            assert_eq!(data[controllers + 12], 2);
            assert_eq!(h(controllers + 10), 2);
            assert_eq!(read(values + 8), identity.word as usize);
            assert_eq!(read(values + 12), turn.word as usize);
            assert_eq!(h(controllers + 16 + 8), 4);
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
