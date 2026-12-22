//! Author PC Odyssey tile models with renderable triangle meshes.
//! Each vertex has one unit normal and one texture coordinate. Split vertices
//! at UV seams or hard edges. Static room meshes can carry a lightmap and
//! separate per-vertex lightmap coordinates.

use std::collections::HashMap;
use std::io::{Error, ErrorKind, Result};

mod animation;
mod collision;
mod controller_metadata;
mod dangly;
mod emitter;
mod face_metadata;
mod hierarchy;
mod light;
mod material;
mod mdx_layout;
mod node_order;
mod saber;
mod skin;
mod supermodel;
mod wire;

pub use animation::{
    decode_packed_orientation, Animation, AnimationEvent, AnimationTrack, EmitterCurve, Keyframe,
    LightScalarProperty, PackedOrientationKey, TileAnimation, TileAnimationMesh, TileAnimationNode,
    TileHierarchyAnimation, TileLightTrack, TileNodeTrack,
};
pub use collision::{AabbEntry, AabbKind, AabbTileMesh};
pub use dangly::DanglyMesh;
use dangly::MeshExtension;
pub use emitter::{emitter_animation_columns, StaticEmitterController, StaticTileEmitter};
pub use hierarchy::{TileGroup, TileHierarchy, TileMeshTransform, TileParent, TileReference};
pub use light::{StaticTileLight, TileFlare};
pub use material::{
    replace_pc_model_material, set_pc_model_bounds, set_pc_model_mesh_header_appearances,
    set_pc_model_mesh_inverted_counters, set_pc_model_mesh_statistics, set_pc_model_uv_animations,
    MaterialSlot, MeshHeaderAppearance, MeshStatistics, MeshUvAnimation, ModelBounds,
};
pub use saber::{LightsaberMesh, LIGHTSABER_VERTEX_COUNT};
pub use skin::{SkinInfluence, SkinMesh};

const K1_MODEL_LAYOUT: [u32; 2] = [4_273_776, 4_216_096];
const K2_MODEL_LAYOUT: [u32; 2] = [4_285_200, 4_216_320];
const MDL_PREAMBLE: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edition {
    K1,
    K2,
}

impl Edition {
    fn mesh_header_size(self) -> usize {
        match self {
            Self::K1 => 332,
            Self::K2 => 340,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

/// A lightmap resref and its per-vertex texture coordinates in mesh order.
#[derive(Clone, Copy, Debug)]
pub struct Lightmap<'a> {
    pub texture: &'a str,
    pub coordinates: &'a [[f32; 2]],
}

/// Paired resources to install under the same resref.
pub struct ModelBytes {
    pub mdl: Vec<u8>,
    pub mdx: Vec<u8>,
}

/// The model classification byte used by PC Odyssey.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModelClassification {
    Other = 0,
    Effect = 1,
    #[default]
    Tile = 2,
    Character = 4,
    Door = 8,
    Lightsaber = 16,
    Placeable = 32,
    Flyer = 64,
}

impl ModelClassification {
    const KNOWN: [Self; 8] = [
        Self::Other,
        Self::Effect,
        Self::Tile,
        Self::Character,
        Self::Door,
        Self::Lightsaber,
        Self::Placeable,
        Self::Flyer,
    ];

    pub fn from_byte(byte: u8) -> Option<Self> {
        Self::KNOWN.into_iter().find(|kind| *kind as u8 == byte)
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::KNOWN
            .into_iter()
            .find(|kind| kind.as_str().eq_ignore_ascii_case(name))
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Other => "other",
            Self::Effect => "effect",
            Self::Tile => "tile",
            Self::Character => "character",
            Self::Door => "door",
            Self::Lightsaber => "lightsaber",
            Self::Placeable => "placeable",
            Self::Flyer => "flyer",
        }
    }

    /// ASCII compilation default when the second classification byte is unspecified.
    pub fn default_subclass(self) -> u8 {
        if self == Self::Placeable {
            4
        } else {
            0
        }
    }
}

/// Model-level settings shared by static and animated PC Odyssey tiles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileSettings {
    pub affected_by_fog: bool,
    pub animation_scale: f32,
}

impl Default for TileSettings {
    fn default() -> Self {
        Self {
            affected_by_fog: true,
            animation_scale: 1.0,
        }
    }
}

impl TileSettings {
    fn write(self, header: &mut [u8]) {
        ModelHeaderEdit {
            affected_by_fog: Some(self.affected_by_fog),
            animation_scale: Some(self.animation_scale),
        }
        .write(header);
    }
}

/// Model header values to replace. Absent values keep their original bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModelHeaderEdit {
    pub affected_by_fog: Option<bool>,
    pub animation_scale: Option<f32>,
}

impl ModelHeaderEdit {
    fn write(self, header: &mut [u8]) {
        if let Some(affected_by_fog) = self.affected_by_fog {
            header[83] = u8::from(affected_by_fog);
        }
        if let Some(animation_scale) = self.animation_scale {
            floats(header, 132, &[animation_scale]);
        }
    }
}

/// Edit the selected fields of an existing PC Odyssey binary MDL in place.
/// The model may contain any node kinds. Validation precedes all writes.
pub fn edit_pc_model_header(mdl: &mut [u8], edit: ModelHeaderEdit) -> Result<()> {
    if edit.animation_scale.is_some_and(|value| !value.is_finite()) {
        return Err(invalid("model animation scale must be finite"));
    }
    pc_model_geometry(mdl)?;
    edit.write(&mut mdl[MDL_PREAMBLE..]);
    Ok(())
}

fn pc_model_geometry(mdl: &[u8]) -> Result<&[u8]> {
    let header = mdl
        .get(..MDL_PREAMBLE + 136)
        .ok_or_else(|| invalid("incomplete PC binary MDL model header"))?;
    let word_at = |offset| u32::from_le_bytes(header[offset..offset + 4].try_into().unwrap());
    let layout = [word_at(MDL_PREAMBLE), word_at(MDL_PREAMBLE + 4)];
    if word_at(0) != 0
        || word_at(4) as usize != mdl.len() - MDL_PREAMBLE
        || !matches!(layout, K1_MODEL_LAYOUT | K2_MODEL_LAYOUT)
        || header[MDL_PREAMBLE + 76] != 2
    {
        return Err(invalid("expected a complete PC Odyssey binary model"));
    }
    Ok(&mdl[MDL_PREAMBLE..])
}

impl ModelBytes {
    /// Set the classification metadata without changing model geometry or animations.
    pub fn with_classification(mut self, class: ModelClassification, subclass: u8) -> Result<Self> {
        pc_model_geometry(&self.mdl)?;
        self.mdl[MDL_PREAMBLE + 80] = class as u8;
        self.mdl[MDL_PREAMBLE + 81] = subclass;
        Ok(self)
    }

    /// Set shared PC Odyssey model header fields without changing geometry or animations.
    pub fn with_tile_settings(mut self, settings: TileSettings) -> Result<Self> {
        if !settings.animation_scale.is_finite() {
            return Err(invalid("tile animation scale must be finite"));
        }
        let header = pc_model_geometry(&self.mdl)?;
        if ModelClassification::from_byte(header[80]).is_none() {
            return Err(invalid("unknown PC Odyssey model classification"));
        }
        settings.write(&mut self.mdl[MDL_PREAMBLE..]);
        Ok(self)
    }
}

fn invalid(message: &'static str) -> Error {
    Error::new(ErrorKind::InvalidInput, message)
}

fn resref(value: &str) -> bool {
    (1..=16).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn word(out: &mut [u8], at: usize, value: u32) {
    out[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn short(out: &mut [u8], at: usize, value: u16) {
    out[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn array(out: &mut [u8], at: usize, offset: usize, count: usize) {
    word(out, at, offset as u32);
    word(out, at + 4, count as u32);
    word(out, at + 8, count as u32);
}

fn floats(out: &mut [u8], at: usize, values: &[f32]) {
    for (i, value) in values.iter().enumerate() {
        word(out, at + 4 * i, value.to_bits());
    }
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

fn finite(value: f64) -> Result<f32> {
    let value = value as f32;
    if value.is_finite() {
        Ok(value)
    } else {
        Err(invalid("geometry exceeds float range"))
    }
}

/// Encode one textured mesh with counterclockwise triangles and identity node
/// transforms. Names are 1–16 ASCII letters, digits or underscores. The model
/// root takes the resref and the child is named `mesh` (or `geometry` when
/// the root is named `mesh`). Face adjacency uses signed 16-bit indices.
///
/// ```
/// use odyssey_formats::mdl::{encode_static_mesh, Edition, Vertex};
///
/// let vertices = [[0., 0.], [2., 0.], [0., 2.]].map(|[x, y]| Vertex {
///     position: [x, y, 0.],
///     normal: [0., 0., 1.],
///     uv: [x / 2., y / 2.],
/// });
/// let model = encode_static_mesh(Edition::K2, "floor", "stone", &vertices, &[[0, 1, 2]])?;
/// assert_eq!(model.mdx.len(), 4 * 32); // Three vertices and a guard record.
/// # Ok::<(), std::io::Error>(())
/// ```
pub fn encode_static_mesh(
    edition: Edition,
    name: &str,
    texture: &str,
    vertices: &[Vertex],
    triangles: &[[u16; 3]],
) -> Result<ModelBytes> {
    encode_mesh(edition, name, texture, vertices, triangles, None)
}

/// Encode a static mesh with a diffuse texture and a separate lightmap.
pub fn encode_static_mesh_with_lightmap(
    edition: Edition,
    name: &str,
    texture: &str,
    vertices: &[Vertex],
    triangles: &[[u16; 3]],
    lightmap: Lightmap<'_>,
) -> Result<ModelBytes> {
    encode_mesh(edition, name, texture, vertices, triangles, Some(lightmap))
}

/// Encode the same PC tile geometry with named clips for its root and mesh.
/// Static geometry and the MDX vertex buffer retain the static encoder's layout.
/// Rotation keys use XYZW quaternions, and times are in seconds.
pub fn encode_animated_mesh(
    edition: Edition,
    name: &str,
    texture: &str,
    vertices: &[Vertex],
    triangles: &[[u16; 3]],
    lightmap: Option<Lightmap<'_>>,
    animations: &[Animation<'_>],
) -> Result<ModelBytes> {
    let mut model = encode_mesh(edition, name, texture, vertices, triangles, lightmap)?;
    let mesh_name = if name.eq_ignore_ascii_case("mesh") {
        "geometry"
    } else {
        "mesh"
    };
    let mesh_tracks: Vec<_> = animations
        .iter()
        .map(|clip| {
            [TileAnimationMesh {
                node_name: mesh_name,
                tracks: clip.mesh_tracks,
            }]
        })
        .collect();
    let clips: Vec<_> = animations
        .iter()
        .zip(&mesh_tracks)
        .map(|(clip, meshes)| TileAnimation {
            name: clip.name,
            length: clip.length,
            transition_time: clip.transition_time,
            events: clip.events,
            root_tracks: clip.root_tracks,
            meshes,
        })
        .collect();
    animation::append(
        &mut model,
        edition,
        name,
        [mesh_name].into_iter(),
        2,
        &clips,
    )?;
    Ok(model)
}

/// Encode a flat tile with animation on its root and named render meshes.
pub fn encode_animated_tile(
    edition: Edition,
    name: &str,
    meshes: &[StaticTileMesh<'_>],
    collision: Option<&AabbTileMesh<'_>>,
    lights: &[StaticTileLight<'_>],
    emitters: &[StaticTileEmitter<'_>],
    animations: &[TileAnimation<'_>],
) -> Result<ModelBytes> {
    let mut model =
        encode_static_tile_with_emitters(edition, name, meshes, collision, lights, emitters)?;
    let geometry_nodes =
        (1 + meshes.len() + usize::from(collision.is_some()) + lights.len() + emitters.len())
            as u32;
    animation::append(
        &mut model,
        edition,
        name,
        meshes.iter().map(|mesh| mesh.node_name),
        geometry_nodes,
        animations,
    )?;
    Ok(model)
}

/// A named trimesh directly below the tile's root node.
#[derive(Clone, Copy, Debug)]
pub struct StaticTileMesh<'a> {
    pub node_name: &'a str,
    pub texture: &'a str,
    pub vertices: &'a [Vertex],
    pub triangles: &'a [[u16; 3]],
    pub lightmap: Option<Lightmap<'a>>,
}

fn encode_mesh(
    edition: Edition,
    name: &str,
    texture: &str,
    vertices: &[Vertex],
    triangles: &[[u16; 3]],
    lightmap: Option<Lightmap<'_>>,
) -> Result<ModelBytes> {
    let node_name = if name.eq_ignore_ascii_case("mesh") {
        "geometry"
    } else {
        "mesh"
    };
    encode_static_tile(
        edition,
        name,
        &[StaticTileMesh {
            node_name,
            texture,
            vertices,
            triangles,
            lightmap,
        }],
    )
}

/// Encode a tile with a dummy root and one or more direct trimesh children.
/// Each child keeps its name, material, and local vertex and index arrays.
/// Supply vertices in the root's coordinate space.
pub fn encode_static_tile(
    edition: Edition,
    name: &str,
    meshes: &[StaticTileMesh<'_>],
) -> Result<ModelBytes> {
    encode_static_tile_with_lights(edition, name, meshes, None, &[])
}

/// Encode a tile with one non-rendering AABB mesh after its visible meshes.
/// Supply collision vertices in root coordinates; their UVs are ignored.
pub fn encode_static_tile_with_aabb(
    edition: Edition,
    name: &str,
    meshes: &[StaticTileMesh<'_>],
    collision: &AabbTileMesh<'_>,
) -> Result<ModelBytes> {
    encode_static_tile_with_lights(edition, name, meshes, Some(collision), &[])
}

/// Encode a static tile with render meshes, an optional AABB mesh, and static lights.
/// Children are emitted in that order. A light-only tile has no MDX vertex data.
pub fn encode_static_tile_with_lights(
    edition: Edition,
    name: &str,
    meshes: &[StaticTileMesh<'_>],
    collision: Option<&AabbTileMesh<'_>>,
    lights: &[StaticTileLight<'_>],
) -> Result<ModelBytes> {
    encode_static_tile_with_emitters(edition, name, meshes, collision, lights, &[])
}

/// Encode a static tile with visible meshes, optional AABB collision, lights, and emitters.
/// Children are written in that order. Only mesh nodes contribute MDX vertex data.
pub fn encode_static_tile_with_emitters(
    edition: Edition,
    name: &str,
    meshes: &[StaticTileMesh<'_>],
    collision: Option<&AabbTileMesh<'_>>,
    lights: &[StaticTileLight<'_>],
    emitters: &[StaticTileEmitter<'_>],
) -> Result<ModelBytes> {
    encode_static_tile_hierarchy(
        edition,
        name,
        meshes,
        collision,
        lights,
        emitters,
        TileHierarchy::default(),
    )
}

/// Encode a tile whose mesh, light and emitter leaves can be parented to dummy groups.
/// Collision stays at the root. Mesh vertices and light/emitter controllers are local
/// to the enclosing group.
pub fn encode_static_tile_hierarchy(
    edition: Edition,
    name: &str,
    meshes: &[StaticTileMesh<'_>],
    collision: Option<&AabbTileMesh<'_>>,
    lights: &[StaticTileLight<'_>],
    emitters: &[StaticTileEmitter<'_>],
    hierarchy: TileHierarchy<'_>,
) -> Result<ModelBytes> {
    encode_tile_hierarchy(
        edition,
        name,
        meshes,
        collision,
        lights,
        emitters,
        hierarchy,
        &[],
        &[],
        &[],
        &[],
        TileMeshProperties::default(),
        &[],
        TileCollisionOptions::default(),
        false,
    )
    .map(|(model, _, _)| model)
}

/// Append clips to the tile's node hierarchy without baking the static transforms.
/// The AABB node stays static. Other nodes can receive transform tracks, and
/// emitter nodes accept particle tracks, meshes accept material tracks, and lights
/// accept color and scalar lighting tracks.
#[allow(clippy::too_many_arguments)]
pub fn encode_animated_tile_hierarchy(
    edition: Edition,
    name: &str,
    meshes: &[StaticTileMesh<'_>],
    collision: Option<&AabbTileMesh<'_>>,
    lights: &[StaticTileLight<'_>],
    emitters: &[StaticTileEmitter<'_>],
    hierarchy: TileHierarchy<'_>,
    animations: &[TileHierarchyAnimation<'_>],
) -> Result<ModelBytes> {
    encode_animated_tile_hierarchy_with_dangly(
        edition,
        name,
        meshes,
        collision,
        lights,
        emitters,
        hierarchy,
        animations,
        &[],
    )
}

/// Encode supported PC Odyssey geometry and clips with optional dangly meshes.
/// Each deformation entry selects a distinct render mesh by its index in `meshes`.
///
/// # Errors
///
/// Returns invalid input for an invalid model, duplicate or out-of-range mesh
/// index, non-finite deformation values, or a constraint count that differs
/// from the encoded vertex count. Dangly meshes may have at most 32,767
/// vertices because the PC runtime reads that count as a signed short.
#[allow(clippy::too_many_arguments)]
pub fn encode_animated_tile_hierarchy_with_dangly(
    edition: Edition,
    name: &str,
    meshes: &[StaticTileMesh<'_>],
    collision: Option<&AabbTileMesh<'_>>,
    lights: &[StaticTileLight<'_>],
    emitters: &[StaticTileEmitter<'_>],
    hierarchy: TileHierarchy<'_>,
    animations: &[TileHierarchyAnimation<'_>],
    dangly: &[DanglyMesh<'_>],
) -> Result<ModelBytes> {
    encode_animated_tile_hierarchy_with_skin(
        edition,
        name,
        meshes,
        collision,
        lights,
        emitters,
        hierarchy,
        animations,
        dangly,
        &[],
    )
}

/// Encode PC Odyssey meshes, including skin weights and hierarchy-derived inverse bind poses.
#[allow(clippy::too_many_arguments)]
pub fn encode_animated_tile_hierarchy_with_skin(
    edition: Edition,
    name: &str,
    meshes: &[StaticTileMesh<'_>],
    collision: Option<&AabbTileMesh<'_>>,
    lights: &[StaticTileLight<'_>],
    emitters: &[StaticTileEmitter<'_>],
    hierarchy: TileHierarchy<'_>,
    animations: &[TileHierarchyAnimation<'_>],
    dangly: &[DanglyMesh<'_>],
    skins: &[SkinMesh<'_>],
) -> Result<ModelBytes> {
    encode_animated_tile_hierarchy_with_references(
        edition,
        name,
        meshes,
        collision,
        lights,
        emitters,
        hierarchy,
        animations,
        dangly,
        skins,
        &[],
    )
}

/// Encode PC Odyssey tile models with references attached to the root or dummy groups.
#[allow(clippy::too_many_arguments)]
pub fn encode_animated_tile_hierarchy_with_references(
    edition: Edition,
    name: &str,
    meshes: &[StaticTileMesh<'_>],
    collision: Option<&AabbTileMesh<'_>>,
    lights: &[StaticTileLight<'_>],
    emitters: &[StaticTileEmitter<'_>],
    hierarchy: TileHierarchy<'_>,
    animations: &[TileHierarchyAnimation<'_>],
    dangly: &[DanglyMesh<'_>],
    skins: &[SkinMesh<'_>],
    references: &[TileReference<'_>],
) -> Result<ModelBytes> {
    encode_animated_tile_hierarchy_with_lightsabers(
        edition,
        name,
        meshes,
        collision,
        lights,
        emitters,
        hierarchy,
        animations,
        dangly,
        skins,
        &[],
        references,
    )
}

/// Encode PC Odyssey geometry with dedicated Lightsaber render arrays and optional clips.
///
/// Each Lightsaber extension supplies 176 vertices in native storage order. The
/// corresponding base mesh supplies its own positions and faces. The blade
/// nodes store their render arrays in MDL, so they do not allocate MDX rows.
#[allow(clippy::too_many_arguments)]
pub fn encode_animated_tile_hierarchy_with_lightsabers(
    edition: Edition,
    name: &str,
    meshes: &[StaticTileMesh<'_>],
    collision: Option<&AabbTileMesh<'_>>,
    lights: &[StaticTileLight<'_>],
    emitters: &[StaticTileEmitter<'_>],
    hierarchy: TileHierarchy<'_>,
    animations: &[TileHierarchyAnimation<'_>],
    dangly: &[DanglyMesh<'_>],
    skins: &[SkinMesh<'_>],
    lightsabers: &[LightsaberMesh<'_>],
    references: &[TileReference<'_>],
) -> Result<ModelBytes> {
    encode_animated_tile_hierarchy_with_mesh_properties(
        edition,
        name,
        meshes,
        collision,
        lights,
        emitters,
        hierarchy,
        animations,
        dangly,
        skins,
        lightsabers,
        references,
        TileMeshProperties::default(),
    )
}

/// Optional mesh poses and render face materials. Empty slices use the default pose and face material 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct TileMeshProperties<'a> {
    pub transforms: &'a [TileMeshTransform],
    pub face_materials: &'a [TileFaceMaterials<'a>],
}

/// Materials in triangle order for one render mesh.
#[derive(Clone, Copy, Debug)]
pub struct TileFaceMaterials<'a> {
    pub mesh_index: usize,
    pub materials: &'a [u32],
}

/// Optional time-zero alpha and self-illumination controllers for a tile mesh.
/// The collision mesh index, when present, follows the render meshes.
#[derive(Clone, Copy, Debug)]
pub struct TileMeshAppearance {
    pub mesh_index: usize,
    pub alpha: Option<f32>,
    pub self_illumination: Option<[f32; 3]>,
}

impl TileMeshAppearance {
    fn controller_size(self) -> usize {
        self.alpha
            .map_or(0, |alpha| static_controller_size(&[alpha]))
            + self
                .self_illumination
                .map_or(0, |rgb| static_controller_size(&rgb))
    }
}

/// Encode local transforms and per-face materials alongside the existing tile node types.
#[allow(clippy::too_many_arguments)]
pub fn encode_animated_tile_hierarchy_with_mesh_properties(
    edition: Edition,
    name: &str,
    meshes: &[StaticTileMesh<'_>],
    collision: Option<&AabbTileMesh<'_>>,
    lights: &[StaticTileLight<'_>],
    emitters: &[StaticTileEmitter<'_>],
    hierarchy: TileHierarchy<'_>,
    animations: &[TileHierarchyAnimation<'_>],
    dangly: &[DanglyMesh<'_>],
    skins: &[SkinMesh<'_>],
    lightsabers: &[LightsaberMesh<'_>],
    references: &[TileReference<'_>],
    properties: TileMeshProperties<'_>,
) -> Result<ModelBytes> {
    encode_animated_tile_hierarchy_with_mesh_appearance(
        edition,
        name,
        meshes,
        collision,
        lights,
        emitters,
        hierarchy,
        animations,
        dangly,
        skins,
        lightsabers,
        references,
        properties,
        &[],
    )
}

/// Encode optional static render appearance together with pose, materials and animation.
#[allow(clippy::too_many_arguments)]
pub fn encode_animated_tile_hierarchy_with_mesh_appearance(
    edition: Edition,
    name: &str,
    meshes: &[StaticTileMesh<'_>],
    collision: Option<&AabbTileMesh<'_>>,
    lights: &[StaticTileLight<'_>],
    emitters: &[StaticTileEmitter<'_>],
    hierarchy: TileHierarchy<'_>,
    animations: &[TileHierarchyAnimation<'_>],
    dangly: &[DanglyMesh<'_>],
    skins: &[SkinMesh<'_>],
    lightsabers: &[LightsaberMesh<'_>],
    references: &[TileReference<'_>],
    properties: TileMeshProperties<'_>,
    appearance: &[TileMeshAppearance],
) -> Result<ModelBytes> {
    encode_animated_tile_hierarchy_with_collision_options(
        edition,
        name,
        meshes,
        collision,
        lights,
        emitters,
        hierarchy,
        animations,
        dangly,
        skins,
        lightsabers,
        references,
        properties,
        appearance,
        TileCollisionOptions::default(),
    )
}

/// Optional stored vertex and header data for an AABB mesh.
#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub struct TileCollisionOptions {
    pub uv1: bool,
    /// Native mesh render flag, clear for newly authored collision meshes.
    pub render: bool,
}

impl TileCollisionOptions {
    /// Retain the first UV channel from every collision vertex.
    pub const fn with_uv1() -> Self {
        Self {
            uv1: true,
            render: false,
        }
    }
}

/// Encode a tile while retaining explicitly supplied collision mesh data.
#[allow(clippy::too_many_arguments)]
pub fn encode_animated_tile_hierarchy_with_collision_options(
    edition: Edition,
    name: &str,
    meshes: &[StaticTileMesh<'_>],
    collision: Option<&AabbTileMesh<'_>>,
    lights: &[StaticTileLight<'_>],
    emitters: &[StaticTileEmitter<'_>],
    hierarchy: TileHierarchy<'_>,
    animations: &[TileHierarchyAnimation<'_>],
    dangly: &[DanglyMesh<'_>],
    skins: &[SkinMesh<'_>],
    lightsabers: &[LightsaberMesh<'_>],
    references: &[TileReference<'_>],
    properties: TileMeshProperties<'_>,
    appearance: &[TileMeshAppearance],
    collision_options: TileCollisionOptions,
) -> Result<ModelBytes> {
    encode_animated_tile_hierarchy_with_source_geometry(
        edition,
        name,
        meshes,
        collision,
        lights,
        emitters,
        hierarchy,
        animations,
        dangly,
        skins,
        lightsabers,
        references,
        properties,
        appearance,
        collision_options,
        None,
    )
}

/// Encode a tile with optional verification against unchanged native geometry.
///
/// When a source pair is supplied, ordinary render meshes may retain zero-area
/// faces and their unused zero normals, or an empty render mesh. The source
/// must match all vertex rows and ordered face indices. The result uses its face metadata and MDX layout.
/// Without a source pair, ordinary authoring validation applies.
#[allow(clippy::too_many_arguments)]
pub fn encode_animated_tile_hierarchy_with_source_geometry(
    edition: Edition,
    name: &str,
    meshes: &[StaticTileMesh<'_>],
    collision: Option<&AabbTileMesh<'_>>,
    lights: &[StaticTileLight<'_>],
    emitters: &[StaticTileEmitter<'_>],
    hierarchy: TileHierarchy<'_>,
    animations: &[TileHierarchyAnimation<'_>],
    dangly: &[DanglyMesh<'_>],
    skins: &[SkinMesh<'_>],
    lightsabers: &[LightsaberMesh<'_>],
    references: &[TileReference<'_>],
    properties: TileMeshProperties<'_>,
    appearance: &[TileMeshAppearance],
    collision_options: TileCollisionOptions,
    source: Option<&ModelBytes>,
) -> Result<ModelBytes> {
    let (mut model, mut names, layout) = encode_tile_hierarchy(
        edition,
        name,
        meshes,
        collision,
        lights,
        emitters,
        hierarchy,
        dangly,
        skins,
        lightsabers,
        references,
        properties,
        appearance,
        collision_options,
        source.is_some(),
    )?;
    if !lightsabers.is_empty() {
        model.mdl[MDL_PREAMBLE + 80] = ModelClassification::Lightsaber as u8;
    }
    if collision.is_some() {
        names[1 + meshes.len()] = "";
    }
    let light_start = 1 + meshes.len() + usize::from(collision.is_some());
    let emitter_start = light_start + lights.len();
    animation::append_hierarchy(
        &mut model,
        edition,
        &names,
        &layout.parents,
        names.len() as u32,
        1..1 + meshes.len(),
        light_start..emitter_start,
        emitter_start..emitter_start + emitters.len(),
        animations,
    )?;
    if let Some(source) = source {
        model = model.with_source_mdx_layout(source)?;
        if model.mdx != source.mdx {
            return Err(invalid("source geometry requires unchanged vertex rows"));
        }
        model = model.with_source_face_metadata(&source.mdl)?;
    }
    Ok(model)
}

#[allow(clippy::too_many_arguments)]
fn encode_tile_hierarchy<'a>(
    edition: Edition,
    name: &'a str,
    meshes: &[StaticTileMesh<'a>],
    collision: Option<&AabbTileMesh<'a>>,
    lights: &[StaticTileLight<'a>],
    emitters: &[StaticTileEmitter<'a>],
    hierarchy: TileHierarchy<'a>,
    dangly: &[DanglyMesh<'_>],
    skins: &[SkinMesh<'_>],
    lightsabers: &[LightsaberMesh<'_>],
    references: &[TileReference<'a>],
    properties: TileMeshProperties<'_>,
    appearance: &[TileMeshAppearance],
    collision_options: TileCollisionOptions,
    has_geometry_donor: bool,
) -> Result<(ModelBytes, Vec<&'a str>, hierarchy::Layout)> {
    if collision.is_none() && (collision_options.uv1 || collision_options.render) {
        return Err(invalid("collision mesh options require an AABB mesh"));
    }
    let render_count = meshes.len();
    let mut poses = vec![None; render_count + usize::from(collision.is_some())];
    for &transform in properties.transforms {
        let slot = poses
            .get_mut(transform.mesh_index)
            .ok_or_else(|| invalid("transform index outside tile meshes"))?;
        if slot.replace(transform).is_some() {
            return Err(invalid("duplicate tile mesh transform"));
        }
    }
    let mut appearance_by_mesh = vec![None; poses.len()];
    for &entry in appearance {
        let slot = appearance_by_mesh
            .get_mut(entry.mesh_index)
            .ok_or_else(|| invalid("appearance index outside tile meshes"))?;
        if !entry
            .alpha
            .iter()
            .chain(entry.self_illumination.iter().flatten())
            .all(|v| v.is_finite())
        {
            return Err(invalid("static mesh appearance must be finite"));
        }
        if slot.replace(entry).is_some() {
            return Err(invalid("duplicate static mesh appearance"));
        }
    }
    let mut materials_by_mesh = vec![None; poses.len()];
    for &face_materials in properties.face_materials {
        let mesh = meshes
            .get(face_materials.mesh_index)
            .ok_or_else(|| invalid("face material index outside render meshes"))?;
        if face_materials.materials.len() != mesh.triangles.len() {
            return Err(invalid("expected one material per render triangle"));
        }
        if materials_by_mesh[face_materials.mesh_index]
            .replace(face_materials.materials)
            .is_some()
        {
            return Err(invalid("duplicate face material table"));
        }
    }
    let mut prepared = Vec::with_capacity(skins.len());
    let mut extensions = vec![MeshExtension::None; meshes.len()];
    for &deform in dangly {
        let mesh = meshes
            .get(deform.mesh_index)
            .ok_or_else(|| invalid("dangly mesh index outside render meshes"))?;
        if mesh.vertices.len() > i16::MAX as usize {
            return Err(invalid("PC dangly meshes support at most 32767 vertices"));
        }
        let slot = &mut extensions[deform.mesh_index];
        if !matches!(slot, MeshExtension::None)
            || deform.constraints.len() != mesh.vertices.len()
            || !deform
                .constraints
                .iter()
                .chain(&[deform.displacement, deform.tightness, deform.period])
                .all(|value| value.is_finite())
        {
            return Err(invalid(
                "expected one finite dangly constraint per vertex and distinct mesh indices",
            ));
        }
        *slot = MeshExtension::Dangly(deform);
    }
    for &lightsaber in lightsabers {
        let mesh = meshes
            .get(lightsaber.mesh_index)
            .ok_or_else(|| invalid("Lightsaber index outside render meshes"))?;
        let slot = &mut extensions[lightsaber.mesh_index];
        if !matches!(slot, MeshExtension::None) {
            return Err(invalid(
                "Lightsaber and other mesh extensions cannot share a mesh",
            ));
        }
        lightsaber.validate(mesh)?;
        *slot = MeshExtension::Lightsaber(lightsaber);
    }
    if let Some(aabb) = collision {
        extensions.push(MeshExtension::Aabb(aabb, collision_options));
    }
    let collision_mesh = collision.map(|mesh| StaticTileMesh {
        node_name: mesh.node_name,
        texture: "NULL",
        vertices: mesh.vertices,
        triangles: mesh.triangles,
        lightmap: None,
    });
    let meshes = meshes.iter().chain(collision_mesh.iter());
    let mesh_count = render_count + usize::from(collision.is_some());
    let node_count =
        mesh_count + lights.len() + emitters.len() + references.len() + hierarchy.groups.len();
    if !resref(name) || node_count == 0 || node_count > u16::MAX as usize {
        return Err(invalid(
            "expected a valid tile name and one or more child nodes",
        ));
    }
    let mut names = std::collections::HashSet::from([name.to_ascii_lowercase()]);
    let (model_ptr, mesh_ptr) = match edition {
        Edition::K1 => (K1_MODEL_LAYOUT, [4216656, 4216672]),
        Edition::K2 => (K2_MODEL_LAYOUT, [4216880, 4216896]),
    };
    let mesh_size = edition.mesh_header_size();
    for (index, mesh) in meshes.clone().enumerate() {
        if !resref(mesh.node_name) || !names.insert(mesh.node_name.to_ascii_lowercase()) {
            return Err(invalid("tile node names must be valid and distinct"));
        }
        let aabb = collision.filter(|_| index == render_count);
        let allow_empty = has_geometry_donor
            && matches!(extensions[index], MeshExtension::None)
            && mesh.vertices.is_empty()
            && mesh.triangles.is_empty()
            && mesh.lightmap.is_none();
        validate_mesh(mesh, aabb.is_some(), allow_empty)?;
        if let Some(aabb) = aabb {
            aabb.validate()?;
        }
    }
    for light in lights {
        if !resref(light.node_name) || !names.insert(light.node_name.to_ascii_lowercase()) {
            return Err(invalid("tile node names must be valid and distinct"));
        }
        light.validate()?;
    }
    for emitter in emitters {
        if !resref(emitter.node_name) || !names.insert(emitter.node_name.to_ascii_lowercase()) {
            return Err(invalid("tile node names must be valid and distinct"));
        }
        emitter.validate()?;
    }
    for reference in references {
        if !resref(reference.node_name) || !names.insert(reference.node_name.to_ascii_lowercase()) {
            return Err(invalid("tile node names must be valid and distinct"));
        }
        reference.validate()?;
    }
    for group in hierarchy.groups {
        if !resref(group.name) || !names.insert(group.name.to_ascii_lowercase()) {
            return Err(invalid("tile node names must be valid and distinct"));
        }
    }
    if collision.is_some_and(|aabb| {
        hierarchy.attachments.iter().any(|link| {
            link.node.eq_ignore_ascii_case(aabb.node_name)
                && !link.parent.eq_ignore_ascii_case(name)
        })
    }) {
        return Err(invalid("tile AABB collision must stay below the root"));
    }
    let ordered_names: Vec<_> = std::iter::once(name)
        .chain(meshes.clone().map(|mesh| mesh.node_name))
        .chain(lights.iter().map(|light| light.node_name))
        .chain(emitters.iter().map(|emitter| emitter.node_name))
        .chain(references.iter().map(|reference| reference.node_name))
        .chain(hierarchy.groups.iter().map(|group| group.name))
        .collect();
    let layout = hierarchy::Layout::new(&ordered_names, render_count, hierarchy, &poses)?;
    if !skins.is_empty() {
        let order = layout.preorder();
        for &skin in skins {
            let slot = extensions
                .get(skin.mesh_index)
                .filter(|_| skin.mesh_index < render_count)
                .ok_or_else(|| invalid("skin index outside render meshes"))?;
            if !matches!(slot, MeshExtension::None) {
                return Err(invalid(
                    "skin and other mesh extensions cannot share a mesh",
                ));
            }
            let vertices = meshes
                .clone()
                .nth(skin.mesh_index)
                .ok_or_else(|| invalid("skin index outside render meshes"))?
                .vertices
                .len();
            prepared.push(skin::PreparedSkin::new(
                skin,
                vertices,
                &order,
                &ordered_names,
                &layout,
            )?);
        }
        for (skin, prepared) in skins.iter().zip(&prepared) {
            let slot = &mut extensions[skin.mesh_index];
            if !matches!(slot, MeshExtension::None) {
                return Err(invalid("duplicate skin mesh index"));
            }
            *slot = MeshExtension::Skin(prepared);
        }
    }

    let names_end = 196 + 4 * (node_count + 1);
    let root = names_end
        + ordered_names
            .iter()
            .map(|name| name.len() + 1)
            .sum::<usize>();
    let first_child = root + 80 + 4 * node_count;

    let mut mdl_size = first_child;
    let mut mdx_size = 0usize;
    for (index, mesh) in meshes.clone().enumerate() {
        let aabb = collision.filter(|_| index == render_count);
        mdl_size = mdl_size
            .checked_add(
                mesh_block_size(mesh_size, mesh)
                    + extensions[index].size()
                    + poses[index].map_or(0, TileMeshTransform::controller_size)
                    + appearance_by_mesh[index].map_or(0, TileMeshAppearance::controller_size),
            )
            .ok_or_else(|| invalid("MDL size exceeds format limits"))?;
        let skin_bytes = if matches!(extensions[index], MeshExtension::Skin(_)) {
            skin::MDX_BYTES
        } else {
            0
        };
        if !mesh.vertices.is_empty() && !matches!(extensions[index], MeshExtension::Lightsaber(_)) {
            mdx_size = mdx_size
                .checked_add(
                    (mesh.vertices.len() + 1)
                        * (mesh_stride(mesh.lightmap, aabb.is_none() || collision_options.uv1)
                            + skin_bytes),
                )
                .ok_or_else(|| invalid("MDX size exceeds format limits"))?;
        }
    }
    for light in lights {
        mdl_size = mdl_size
            .checked_add(light.block_size())
            .ok_or_else(|| invalid("MDL size exceeds format limits"))?;
    }
    for emitter in emitters {
        mdl_size = mdl_size
            .checked_add(emitter.block_size())
            .ok_or_else(|| invalid("MDL size exceeds format limits"))?;
    }
    mdl_size = mdl_size
        .checked_add(references.len() * hierarchy::reference_size())
        .and_then(|size| size.checked_add(hierarchy.groups.len() * hierarchy::group_size()))
        .ok_or_else(|| invalid("MDL size exceeds format limits"))?;
    let mdl_len = u32::try_from(mdl_size).map_err(|_| invalid("MDL size exceeds format limits"))?;
    let mdx_len = u32::try_from(mdx_size).map_err(|_| invalid("MDX size exceeds format limits"))?;
    let file_size = mdl_size
        .checked_add(MDL_PREAMBLE)
        .ok_or_else(|| invalid("MDL size exceeds format limits"))?;
    let mut mdl = vec![0; file_size];
    let mut mdx = Vec::with_capacity(mdx_size);
    word(&mut mdl, 4, mdl_len);
    word(&mut mdl, 8, mdx_len);
    let out = &mut mdl[MDL_PREAMBLE..];

    word(out, 0, model_ptr[0]);
    word(out, 4, model_ptr[1]);
    out[8..8 + name.len()].copy_from_slice(name.as_bytes());
    word(out, 40, root as u32);
    word(out, 44, (node_count + 1) as u32);
    out[76] = 2; // geometry model
    out[80] = ModelClassification::Tile as u8;
    array(out, 88, root, 0);
    TileSettings::default().write(out);
    out[136..140].copy_from_slice(b"NULL");
    word(out, 168, root as u32);
    word(out, 176, mdx_len);
    array(out, 184, 196, node_count + 1);
    let mut name_offset = names_end;
    for (i, node_name) in ordered_names.iter().enumerate() {
        word(out, 196 + 4 * i, name_offset as u32);
        out[name_offset..name_offset + node_name.len()].copy_from_slice(node_name.as_bytes());
        name_offset += node_name.len() + 1;
    }

    short(out, root, 1);
    floats(out, root + 28, &[1.]);
    let mut offsets = Vec::with_capacity(node_count + 1);
    offsets.push(root);
    let mut child = first_child;
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for (index, input) in meshes.clone().enumerate() {
        offsets.push(child);
        let extension = extensions[index];
        short(out, child, extension.flags());
        short(out, child + 2, (index + 1) as u16);
        short(out, child + 4, (index + 1) as u16);
        floats(out, child + 28, &[1.]);
        let (mesh_min, mesh_max) = encode_mesh_block(
            out,
            &mut mdx,
            child + 80,
            mesh_ptr,
            mesh_size,
            input,
            (
                extension,
                materials_by_mesh[index],
                has_geometry_donor && matches!(extension, MeshExtension::None),
            ),
        )?;
        for axis in 0..3 {
            min[axis] = min[axis].min(mesh_min[axis]);
            max[axis] = max[axis].max(mesh_max[axis]);
        }
        let mesh_end = child + mesh_block_size(mesh_size, input) + extension.size();
        let pose = poses[index];
        let appearance = appearance_by_mesh[index];
        hierarchy::write_render_controllers(
            out,
            child,
            (index + 1) as u16,
            mesh_end,
            pose,
            appearance,
        );
        child = mesh_end
            + pose.map_or(0, TileMeshTransform::controller_size)
            + appearance.map_or(0, TileMeshAppearance::controller_size);
    }
    for (i, light) in lights.iter().enumerate() {
        let index = mesh_count + i;
        offsets.push(child);
        short(out, child, 0x03);
        short(out, child + 2, (index + 1) as u16);
        short(out, child + 4, (index + 1) as u16);
        floats(out, child + 28, &[1.]);
        light.write(out, child);
        child += light.block_size();
    }
    for (i, emitter) in emitters.iter().enumerate() {
        let index = mesh_count + lights.len() + i;
        offsets.push(child);
        short(out, child, 0x05);
        short(out, child + 2, (index + 1) as u16);
        short(out, child + 4, (index + 1) as u16);
        floats(out, child + 28, &[1.]);
        emitter.write(out, child);
        child += emitter.block_size();
    }
    let reference_start = mesh_count + lights.len() + emitters.len() + 1;
    for (index, reference) in references.iter().enumerate() {
        offsets.push(child);
        reference.write(out, child, (reference_start + index) as u16);
        child += hierarchy::reference_size();
    }
    for (index, group) in hierarchy.groups.iter().enumerate() {
        offsets.push(child);
        hierarchy::write_group(
            out,
            child,
            (reference_start + references.len() + index) as u16,
            group,
        );
        child += hierarchy::group_size();
    }
    layout.write_links(out, &offsets);
    let has_node_transforms = !hierarchy.groups.is_empty() || !properties.transforms.is_empty();
    if has_node_transforms && mesh_count != 0 {
        min = [f32::INFINITY; 3];
        max = [f32::NEG_INFINITY; 3];
        for (id, mesh) in meshes.clone().enumerate() {
            for vertex in mesh.vertices {
                for (axis, value) in layout.world[id + 1]
                    .point(vertex.position.map(f64::from))
                    .into_iter()
                    .enumerate()
                {
                    let value = finite(value)?;
                    min[axis] = min[axis].min(value);
                    max[axis] = max[axis].max(value);
                }
            }
        }
    }
    if meshes.clone().all(|mesh| mesh.vertices.is_empty()) {
        min = [0.; 3];
        max = [0.; 3];
    }
    let center = std::array::from_fn(|i| (f64::from(min[i]) + f64::from(max[i])) * 0.5);
    let radius = if !has_node_transforms {
        meshes.clone().try_fold(0.0_f32, |radius, mesh| {
            mesh_radius(mesh.vertices, center).map(|value| radius.max(value))
        })?
    } else {
        finite(
            meshes
                .enumerate()
                .flat_map(|(id, mesh)| {
                    let world = layout.world[id + 1];
                    mesh.vertices
                        .iter()
                        .map(move |v| distance(world.point(v.position.map(f64::from)), center))
                })
                .fold(0., f64::max),
        )?
    };
    floats(out, 104, &min);
    floats(out, 116, &max);
    floats(out, 128, &[radius]);
    Ok((ModelBytes { mdl, mdx }, ordered_names, layout))
}

fn static_controller_size(values: &[f32]) -> usize {
    16 + (values.len() + 1) * 4
}

fn write_static_controllers<'a>(
    out: &mut [u8],
    node: usize,
    controllers: usize,
    count: usize,
    rows: impl Iterator<Item = (u32, &'a [f32])>,
) {
    if count == 0 {
        return;
    }
    let data = controllers + count * 16;
    let mut word_index = 0;
    for (index, (kind, values)) in rows.enumerate() {
        let row = controllers + index * 16;
        word(out, row, kind);
        short(out, row + 4, u16::MAX);
        short(out, row + 6, 1);
        short(out, row + 8, word_index as u16);
        short(out, row + 10, (word_index + 1) as u16);
        out[row + 12] = values.len() as u8;
        floats(out, data + (word_index + 1) * 4, values);
        word_index += values.len() + 1;
    }
    array(out, node + 56, controllers, count);
    array(out, node + 68, data, word_index);
}

fn mesh_block_size(header: usize, mesh: &StaticTileMesh<'_>) -> usize {
    if mesh.vertices.is_empty() && mesh.triangles.is_empty() {
        return 80 + header;
    }
    80 + header + mesh.triangles.len() * 38 + mesh.vertices.len() * 12 + 12
}

fn mesh_stride(lightmap: Option<Lightmap<'_>>, uv1: bool) -> usize {
    if !uv1 {
        24
    } else if lightmap.is_some() {
        40
    } else {
        32
    }
}

fn mesh_radius(vertices: &[Vertex], center: [f64; 3]) -> Result<f32> {
    finite(
        vertices
            .iter()
            .map(|v| distance(v.position.map(f64::from), center))
            .fold(0., f64::max),
    )
}

fn validate_mesh(mesh: &StaticTileMesh<'_>, collision: bool, allow_empty: bool) -> Result<()> {
    let StaticTileMesh {
        texture,
        vertices,
        triangles,
        lightmap,
        ..
    } = *mesh;
    if !collision && (!resref(texture) || texture.eq_ignore_ascii_case("null")) {
        return Err(invalid("expected a valid diffuse texture resref"));
    }
    if !allow_empty
        && (!(3..=u16::MAX as usize).contains(&vertices.len())
            || !(1..=32768).contains(&triangles.len()))
    {
        return Err(invalid("vertex or triangle count outside mesh limits"));
    }
    if lightmap.is_some_and(|map| {
        !resref(map.texture)
            || map.texture.eq_ignore_ascii_case("null")
            || map.coordinates.len() != vertices.len()
            || !map
                .coordinates
                .iter()
                .flatten()
                .all(|value| value.is_finite())
    }) {
        return Err(invalid(
            "lightmap requires a valid resref and finite UVs for every vertex",
        ));
    }
    Ok(())
}

fn encode_mesh_block(
    out: &mut [u8],
    mdx: &mut Vec<u8>,
    mesh: usize,
    mesh_ptr: [u32; 2],
    mesh_size: usize,
    input: &StaticTileMesh<'_>,
    (extension, materials, has_geometry_donor): (MeshExtension<'_>, Option<&[u32]>, bool),
) -> Result<([f32; 3], [f32; 3])> {
    let (collision, uv1, render) = match extension {
        MeshExtension::Aabb(aabb, options) => (Some(aabb), options.uv1, options.render),
        _ => (None, true, true),
    };
    let StaticTileMesh {
        texture,
        vertices,
        triangles,
        lightmap,
        ..
    } = *input;
    let lightsaber = matches!(extension, MeshExtension::Lightsaber(_));
    let base_stride = mesh_stride(lightmap, uv1);
    let stride = base_stride
        + if matches!(extension, MeshExtension::Skin(_)) {
            skin::MDX_BYTES
        } else {
            0
        };
    if vertices.is_empty() {
        let header = &mut out[mesh..mesh + mesh_size];
        word(header, 0, mesh_ptr[0]);
        word(header, 4, mesh_ptr[1]);
        floats(header, 60, &[1.; 6]);
        header[88..88 + texture.len()].copy_from_slice(texture.as_bytes());
        word(header, 212, u32::MAX);
        word(header, 216, u32::MAX);
        header[224] = 3;
        word(header, 252, u32::MAX);
        for offset in (260..304).step_by(4) {
            word(header, offset, u32::MAX);
        }
        header[313] = u8::from(render);
        return Ok(([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]));
    }
    let mdx_start = mdx.len();
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut center = [0.0; 3];
    for (index, v) in vertices.iter().enumerate() {
        if !v
            .position
            .iter()
            .chain(&v.normal)
            .chain(v.uv.iter().filter(|_| uv1))
            .all(|x| x.is_finite())
            || ((distance(v.normal.map(f64::from), [0.; 3]) - 1.).abs() > 0.001
                && !(has_geometry_donor && v.normal == [0.; 3]))
        {
            return Err(invalid("expected finite position and UV, and unit normal"));
        }
        for i in 0..3 {
            min[i] = min[i].min(v.position[i]);
            max[i] = max[i].max(v.position[i]);
            center[i] += f64::from(v.position[i]);
        }
        if lightsaber {
            continue;
        }
        for x in v
            .position
            .iter()
            .chain(&v.normal)
            .chain(v.uv.iter().filter(|_| uv1))
        {
            mdx.extend(x.to_le_bytes());
        }
        if let Some(map) = lightmap {
            for value in map.coordinates[index] {
                mdx.extend(value.to_le_bytes());
            }
        }
        if let MeshExtension::Skin(skin) = extension {
            skin.append_mdx(mdx, index);
        }
    }
    if !lightsaber {
        let guard = mdx.len();
        mdx.resize(guard + stride, 0);
        floats(mdx, guard, &[1e7; 3]); // guard vertex
        if matches!(extension, MeshExtension::Skin(_)) {
            floats(mdx, guard + base_stride, &[1.]);
        }
    }
    let center = center.map(|x| x / vertices.len() as f64);
    let mesh_end = mesh + mesh_size;
    let faces = mesh_end + extension.size();
    let index_pointer = faces + triangles.len() * 32;
    let positions = index_pointer + 4;
    let index_count = positions + vertices.len() * 12;
    let indices = index_count + 8;
    let header = &mut out[mesh..mesh_end];
    word(header, 0, mesh_ptr[0]);
    word(header, 4, mesh_ptr[1]);
    array(header, 8, faces, triangles.len());
    floats(header, 20, &min);
    floats(header, 32, &max);
    floats(header, 44, &[mesh_radius(vertices, center)?]);
    floats(header, 48, &center.map(|x| x as f32));
    floats(header, 60, &[1.; 6]); // diffuse and ambient colors
    header[88..88 + texture.len()].copy_from_slice(texture.as_bytes());
    array(header, 176, index_count, 1);
    array(header, 188, index_pointer, 1);
    array(header, 200, index_count + 4, 1);
    word(header, 212, u32::MAX);
    word(header, 216, u32::MAX);
    header[224] = 3;
    word(header, 252, stride as u32);
    word(header, 256, 0x23); // XYZ, normal, UV1
    word(header, 264, 12);
    word(header, 268, u32::MAX);
    word(header, 272, 24);
    for at in (276..304).step_by(4) {
        word(header, at, u32::MAX);
    }
    short(header, 304, vertices.len() as u16);
    short(header, 306, 1);
    if let Some(map) = lightmap {
        header[120..120 + map.texture.len()].copy_from_slice(map.texture.as_bytes());
        word(header, 256, 0x27); // XYZ, normal, UV1, UV2
        word(header, 276, 32);
        short(header, 306, 2);
        header[308] = 1;
    }
    header[313] = u8::from(render);
    if !uv1 {
        word(header, 256, 0x21); // XYZ and normal only
        word(header, 272, u32::MAX);
        short(header, 306, 0);
    }
    if lightsaber {
        word(header, 252, 0);
        word(header, 256, 0);
        for offset in (260..304).step_by(4) {
            word(header, offset, u32::MAX);
        }
    }
    word(
        header,
        header.len() - 8,
        if lightsaber { 0 } else { mdx_start as u32 },
    );
    word(header, header.len() - 4, positions as u32);
    extension.write(out, mesh_end, vertices, base_stride);
    word(out, index_pointer, indices as u32);
    word(out, index_count, (triangles.len() * 3) as u32);
    let mesh_sequence = match extension {
        MeshExtension::Lightsaber(blade) => blade.sequence_counters[0],
        _ => 98, // counter used by the canonical tile writer
    };
    word(out, index_count + 4, mesh_sequence);
    for (i, v) in vertices.iter().enumerate() {
        floats(out, positions + 12 * i, &v.position);
    }
    let mut area = 0.;
    let mut edges = HashMap::new();
    for (i, &face) in triangles.iter().enumerate() {
        if face.iter().any(|&v| usize::from(v) >= vertices.len()) {
            return Err(invalid("triangle index outside vertex array"));
        }
        let [a, b, c] = face.map(|v| vertices[usize::from(v)].position.map(f64::from));
        let ab = std::array::from_fn::<_, 3, _>(|j| b[j] - a[j]);
        let ac = std::array::from_fn::<_, 3, _>(|j| c[j] - a[j]);
        let cross = [
            ab[1] * ac[2] - ab[2] * ac[1],
            ab[2] * ac[0] - ab[0] * ac[2],
            ab[0] * ac[1] - ab[1] * ac[0],
        ];
        let length = distance(cross, [0.; 3]);
        let normal = if length == 0. && has_geometry_donor {
            // The validated donor plane replaces this placeholder before return.
            [1., 0., 0.]
        } else {
            if length == 0. {
                return Err(invalid("zero-area triangle"));
            }
            if has_geometry_donor
                && face
                    .iter()
                    .any(|&index| vertices[usize::from(index)].normal == [0.; 3])
            {
                return Err(invalid("zero normal referenced by nondegenerate triangle"));
            }
            cross.map(|x| x / length)
        };
        area += length * 0.5;
        let record = faces + 32 * i;
        floats(out, record, &normal.map(|x| x as f32));
        floats(
            out,
            record + 12,
            &[finite(
                -normal.iter().zip(a).map(|(x, y)| x * y).sum::<f64>(),
            )?],
        );
        word(
            out,
            record + 16,
            collision.map_or_else(
                || materials.map_or(1, |ids| ids[i]),
                |mesh| mesh.surfaces[i],
            ),
        );
        for edge in 0..3 {
            let from = face[edge];
            let to = face[(edge + 1) % 3];
            let neighbor = record + 20 + edge * 2;
            short(out, neighbor, u16::MAX);
            match edges.entry((from.min(to), from.max(to))) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(Some((i, neighbor, from)));
                }
                std::collections::hash_map::Entry::Occupied(mut entry) => {
                    let (other, other_neighbor, other_from) = entry
                        .get_mut()
                        .take()
                        .ok_or_else(|| invalid("nonmanifold edge"))?;
                    if from == other_from {
                        return Err(invalid("inconsistent winding across edge"));
                    }
                    short(out, neighbor, other as u16);
                    short(out, other_neighbor, i as u16);
                }
            }
            short(out, record + 26 + edge * 2, from);
            short(out, indices + (i * 3 + edge) * 2, from);
        }
    }
    floats(out, mesh_end - 16, &[finite(area)?]);
    Ok((min, max))
}
