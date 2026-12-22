use std::collections::{HashMap, HashSet};
use std::io::{Error, ErrorKind, Result};

use super::wire::{walk_nodes, MODEL_HEADER, NODE_HEADER};
use super::{floats, invalid, pc_model_geometry, resref, Edition, K1_MODEL_LAYOUT, MDL_PREAMBLE};

const SUPERMODEL_NAME: std::ops::Range<usize> = 136..168;
const FLAG_MESH: u16 = 0x0020;
const FLAG_LIGHTSABER: u16 = 0x0800;
const MATERIAL_WIDTH: usize = 32;
const UV_ANIMATION_OFFSET: usize = NODE_HEADER + 232;
const UV_ANIMATION_SIZE: usize = 20;

/// Optional values stored in the PC Odyssey mesh header.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MeshHeaderAppearance {
    pub diffuse_rgb: Option<[f32; 3]>,
    pub ambient_rgb: Option<[f32; 3]>,
    pub transparency_hint: Option<u32>,
}

/// Set the appearance of named local mesh headers, including AABB meshes.
/// Unspecified fields retain their bytes. All targets are checked before writing.
pub fn set_pc_model_mesh_header_appearances(
    mdl: &mut [u8],
    appearances: &[(&str, MeshHeaderAppearance)],
) -> Result<()> {
    const OFFSET: usize = NODE_HEADER + 60;
    const SIZE: usize = 28;
    if appearances.is_empty() {
        return Ok(());
    }
    let mut targets = HashMap::with_capacity(appearances.len());
    for &(name, appearance) in appearances {
        if name.is_empty()
            || name.contains('\0')
            || !appearance
                .diffuse_rgb
                .iter()
                .chain(&appearance.ambient_rgb)
                .flatten()
                .all(|value| value.is_finite())
        {
            return Err(invalid("expected a mesh name and finite header colors"));
        }
        if targets
            .insert(name.to_ascii_lowercase(), appearance)
            .is_some()
        {
            return Err(invalid("duplicate mesh header appearance target"));
        }
    }
    for (offset, appearance) in named_mesh_fields(
        pc_model_geometry(mdl)?,
        targets,
        OFFSET..OFFSET + SIZE,
        "header appearance",
    )? {
        let data = &mut mdl[offset..offset + SIZE];
        for (start, rgb) in [(0, appearance.diffuse_rgb), (12, appearance.ambient_rgb)] {
            if let Some([r, g, b]) = rgb {
                // Odyssey stores both header colors in BGR order.
                for (word, value) in data[start..start + 12].chunks_exact_mut(4).zip([b, g, r]) {
                    word.copy_from_slice(&value.to_le_bytes());
                }
            }
        }
        if let Some(hint) = appearance.transparency_hint {
            data[24..].copy_from_slice(&hint.to_le_bytes());
        }
    }
    Ok(())
}

/// A material resource name attached to a PC Odyssey mesh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialSlot {
    Diffuse,
    Lightmap,
}

impl MaterialSlot {
    fn offset(self) -> usize {
        NODE_HEADER
            + match self {
                Self::Diffuse => 88,
                Self::Lightmap => 120,
            }
    }
}

/// Replace matching mesh resource names without rebuilding the model.
///
/// Matching is case-insensitive and limited to the chosen slot. This validates
/// the geometry node tree before writing any changes. No match is an error.
/// The returned count is the number of slots that matched.
pub fn replace_pc_model_material(
    mdl: &mut [u8],
    slot: MaterialSlot,
    from: &str,
    to: &str,
) -> Result<usize> {
    if ![from, to]
        .iter()
        .all(|name| resref(name) && !name.eq_ignore_ascii_case("null"))
    {
        return Err(invalid("expected non-null material resrefs"));
    }
    let geometry = pc_model_geometry(mdl)?;
    let fields = matching_slots(geometry, slot, from)?;
    if fields.is_empty() {
        return Err(invalid("no matching material in the selected mesh slot"));
    }
    for (offset, old_len) in &fields {
        let start = MDL_PREAMBLE + offset;
        let end = start + (*old_len).max(to.len());
        mdl[start..=end].fill(0);
        mdl[start..start + to.len()].copy_from_slice(to.as_bytes());
    }
    Ok(fields.len())
}

fn word_at(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

/// Native UV animation fields on a PC Odyssey mesh.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MeshUvAnimation {
    pub enabled: bool,
    pub direction: [f32; 2],
    pub jitter: f32,
    pub jitter_speed: f32,
}

impl MeshUvAnimation {
    fn coefficients(self) -> [f32; 4] {
        [
            self.direction[0],
            self.direction[1],
            self.jitter,
            self.jitter_speed,
        ]
    }
}

/// Set UV animation on named geometry meshes while preserving all other MDL bytes.
///
/// Each requested name must identify exactly one local mesh. All fields are
/// validated before the first write. The companion MDX is independent.
pub fn set_pc_model_uv_animations(
    mdl: &mut [u8],
    animations: &[(&str, MeshUvAnimation)],
) -> Result<()> {
    if animations.is_empty() {
        return Ok(());
    }
    let mut targets = HashMap::with_capacity(animations.len());
    for &(name, animation) in animations {
        if name.is_empty()
            || name.contains('\0')
            || !animation.coefficients().into_iter().all(f32::is_finite)
        {
            return Err(invalid(
                "expected a mesh name and finite UV animation values",
            ));
        }
        if targets
            .insert(name.to_ascii_lowercase(), animation)
            .is_some()
        {
            return Err(invalid("duplicate UV animation target"));
        }
    }

    for (offset, animation) in named_mesh_fields(
        pc_model_geometry(mdl)?,
        targets,
        UV_ANIMATION_OFFSET..UV_ANIMATION_OFFSET + UV_ANIMATION_SIZE,
        "UV animation",
    )? {
        let data = &mut mdl[offset..offset + UV_ANIMATION_SIZE];
        data[..4].copy_from_slice(&u32::from(animation.enabled).to_le_bytes());
        for (field, value) in data[4..].chunks_exact_mut(4).zip(animation.coefficients()) {
            field.copy_from_slice(&value.to_le_bytes());
        }
    }
    Ok(())
}

/// Set the single inverted sequence counter of each named PC Odyssey mesh.
/// Lightsabers use separate sequence arrays and cannot be updated with this setter.
pub fn set_pc_model_mesh_inverted_counters(mdl: &mut [u8], counters: &[(&str, u32)]) -> Result<()> {
    if counters.is_empty() {
        return Ok(());
    }
    const ARRAY: usize = NODE_HEADER + 200;
    let mut targets = HashMap::with_capacity(counters.len());
    for &(name, value) in counters {
        if name.is_empty() || name.contains('\0') {
            return Err(invalid("expected a mesh name for the inverted counter"));
        }
        if targets.insert(name.to_ascii_lowercase(), value).is_some() {
            return Err(invalid("duplicate inverted counter target"));
        }
    }

    let geometry = pc_model_geometry(mdl)?;
    let mesh_header_size = if word_at(geometry, 0) == super::K1_MODEL_LAYOUT[0] as usize {
        332
    } else {
        340
    };
    let writes = named_mesh_fields(geometry, targets, ARRAY..ARRAY + 12, "inverted counter")?;
    let mut offsets = HashSet::new();
    let counters = writes
        .into_iter()
        .map(|(at, value)| {
            let offset = word_at(mdl, at);
            let node = at - ARRAY;
            let flags = u16::from_le_bytes([mdl[node], mdl[node + 1]]);
            if flags & FLAG_LIGHTSABER != 0
                || word_at(mdl, at + 4) != 1
                || word_at(mdl, at + 8) != 1
                || offset < at - MDL_PREAMBLE + mesh_header_size - 200
                || offset
                    .checked_add(4)
                    .map_or(true, |end| end > geometry.len())
                || !offsets.insert(offset)
            {
                return Err(invalid("invalid or shared single inverted mesh counter"));
            }
            Ok((MDL_PREAMBLE + offset, value))
        })
        .collect::<Result<Vec<_>>>()?;
    for (at, value) in counters {
        mdl[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    Ok(())
}

/// Bounds stored directly in a PC Odyssey model or mesh header.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelBounds {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub radius: f32,
}

impl ModelBounds {
    fn validate(self) -> Result<()> {
        if !self.radius.is_finite()
            || self.radius < 0.
            || !self
                .min
                .into_iter()
                .zip(self.max)
                .all(|(min, max)| min.is_finite() && max.is_finite() && min <= max)
        {
            return Err(invalid(
                "expected finite ordered bounds and a nonnegative radius",
            ));
        }
        Ok(())
    }

    fn write(self, data: &mut [u8]) {
        let values = self.min.into_iter().chain(self.max).chain([self.radius]);
        for (field, value) in data.chunks_exact_mut(4).zip(values) {
            field.copy_from_slice(&value.to_le_bytes());
        }
    }
}

/// Set explicitly supplied model and named local mesh bounds without rebuilding
/// the geometry. Omitted bounds keep their original bytes. All targets and
/// values are validated before the first write.
pub fn set_pc_model_bounds(
    mdl: &mut [u8],
    model: Option<ModelBounds>,
    meshes: &[(&str, ModelBounds)],
) -> Result<()> {
    const MODEL_BOUNDS: usize = MDL_PREAMBLE + 104;
    const MESH_BOUNDS: usize = NODE_HEADER + 20;
    const SIZE: usize = 28;

    let geometry = pc_model_geometry(mdl)?;
    let mut targets = HashMap::with_capacity(meshes.len());
    for &(name, bounds) in meshes {
        bounds.validate()?;
        if name.is_empty() || name.contains('\0') {
            return Err(invalid("expected a mesh name"));
        }
        if targets.insert(name.to_ascii_lowercase(), bounds).is_some() {
            return Err(invalid("duplicate mesh bounds target"));
        }
    }
    let writes = named_mesh_fields(geometry, targets, MESH_BOUNDS..MESH_BOUNDS + SIZE, "bounds")?;
    if let Some(bounds) = model {
        bounds.validate()?;
        bounds.write(&mut mdl[MODEL_BOUNDS..MODEL_BOUNDS + SIZE]);
    }
    for (offset, bounds) in writes {
        bounds.write(&mut mdl[offset..offset + SIZE]);
    }
    Ok(())
}

/// Optional centroid and surface area stored in a PC Odyssey mesh header.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MeshStatistics {
    pub centroid: Option<[f32; 3]>,
    pub surface_area: Option<f32>,
}

/// Set preserved statistics on named local meshes, including AABB meshes.
/// Omitted fields retain their bytes. All targets are checked before writing.
pub fn set_pc_model_mesh_statistics(
    mdl: &mut [u8],
    statistics: &[(&str, MeshStatistics)],
) -> Result<()> {
    if statistics.is_empty() {
        return Ok(());
    }
    let geometry = pc_model_geometry(mdl)?;
    let edition = if word_at(geometry, 0) == K1_MODEL_LAYOUT[0] as usize {
        Edition::K1
    } else {
        Edition::K2
    };
    let centroid_offset = NODE_HEADER + 48;
    let area_offset = NODE_HEADER + edition.mesh_header_size() - 16;
    let mut targets = HashMap::with_capacity(statistics.len());
    for &(name, values) in statistics {
        if name.is_empty()
            || name.contains('\0')
            || !values
                .centroid
                .iter()
                .flatten()
                .all(|value| value.is_finite())
            || values
                .surface_area
                .is_some_and(|area| !area.is_finite() || area < 0.)
        {
            return Err(invalid(
                "expected a mesh name, finite centroid and nonnegative finite area",
            ));
        }
        if targets.insert(name.to_ascii_lowercase(), values).is_some() {
            return Err(invalid("duplicate mesh statistics target"));
        }
    }
    for (offset, values) in named_mesh_fields(
        geometry,
        targets,
        centroid_offset..area_offset + 4,
        "statistics",
    )? {
        if let Some(centroid) = values.centroid {
            floats(mdl, offset, &centroid);
        }
        if let Some(area) = values.surface_area {
            floats(mdl, offset + area_offset - centroid_offset, &[area]);
        }
    }
    Ok(())
}

fn named_mesh_fields<T: Copy>(
    geometry: &[u8],
    targets: HashMap<String, T>,
    field: std::ops::Range<usize>,
    operation: &str,
) -> Result<Vec<(usize, T)>> {
    if targets.is_empty() {
        return Ok(Vec::new());
    }
    let header = geometry
        .get(..MODEL_HEADER)
        .ok_or_else(|| invalid("truncated model name table header"))?;
    let names = word_at(header, 184);
    let name_count = word_at(header, 188);
    let mut found = HashSet::new();
    let mut writes = Vec::with_capacity(targets.len());
    visit_meshes(geometry, |offset, bytes| {
        let index = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        let name_offset = (index < name_count)
            .then_some(names)
            .and_then(|start| start.checked_add(index * 4))
            .and_then(|at| geometry.get(at..))
            .and_then(|slice| slice.get(..4))
            .map(|entry| word_at(entry, 0))
            .ok_or_else(|| invalid("invalid mesh name index"))?;
        let encoded = geometry
            .get(name_offset..)
            .and_then(|bytes| bytes.split_inclusive(|&byte| byte == 0).next())
            .and_then(|name| name.strip_suffix(&[0]))
            .ok_or_else(|| invalid("invalid mesh name"))?;
        let name = String::from_utf8_lossy(encoded).to_ascii_lowercase();
        if let Some(&value) = targets.get(&name) {
            if !found.insert(name) {
                return Err(Error::new(
                    ErrorKind::InvalidInput,
                    format!("{operation} target matches more than one mesh"),
                ));
            }
            bytes.get(field.clone()).ok_or_else(|| {
                Error::new(
                    ErrorKind::InvalidInput,
                    format!("truncated mesh {operation} fields"),
                )
            })?;
            writes.push((MDL_PREAMBLE + offset + field.start, value));
        }
        Ok(())
    })?;
    if writes.len() != targets.len() {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            format!("{operation} target mesh not found"),
        ));
    }
    Ok(writes)
}

fn matching_slots(geometry: &[u8], slot: MaterialSlot, from: &str) -> Result<Vec<(usize, usize)>> {
    let mut fields = Vec::new();
    visit_meshes(geometry, |offset, bytes| {
        let start = slot.offset();
        let name = bytes
            .get(start..start + MATERIAL_WIDTH)
            .ok_or_else(|| invalid("truncated mesh material slot"))?;
        if let Some(end) = name.iter().position(|&byte| byte == 0) {
            if name[..end].eq_ignore_ascii_case(from.as_bytes()) {
                fields.push((offset + start, end));
            }
        }
        Ok(())
    })?;
    Ok(fields)
}

fn visit_meshes(geometry: &[u8], mut visit: impl FnMut(usize, &[u8]) -> Result<()>) -> Result<()> {
    let node_count = word_at(geometry, 44);
    let supermodel = geometry
        .get(SUPERMODEL_NAME)
        .ok_or_else(|| invalid("truncated model supermodel field"))?;
    let name = supermodel
        .split(|&byte| byte == 0)
        .next()
        .unwrap_or_default();
    let has_supermodel = !name.is_empty() && !name.eq_ignore_ascii_case(b"null");
    // The header count of a linked model can include inherited slots that
    // have no node bytes in this MDL. Bound the walk by the local bytes too.
    let local_limit = node_count.min(geometry.len() / NODE_HEADER);
    if local_limit == 0 || (!has_supermodel && local_limit != node_count) {
        return Err(invalid("invalid model node count"));
    }
    let visited = walk_nodes(
        geometry,
        word_at(geometry, 40),
        local_limit,
        |offset, _, bytes| {
            if u16::from_le_bytes([bytes[0], bytes[1]]) & FLAG_MESH != 0 {
                visit(offset, bytes)?;
            }
            Ok(())
        },
    )?;
    if !has_supermodel && visited != node_count {
        return Err(invalid("model node count does not match its geometry tree"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdl::{encode_static_mesh, Edition, Vertex};

    #[test]
    fn inverted_counter_changes_only_the_named_mesh_word() {
        let vertices = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]].map(|position| Vertex {
            position,
            normal: [0., 0., 1.],
            uv: [position[0], position[1]],
        });
        for edition in [Edition::K1, Edition::K2] {
            let mut mdl = encode_static_mesh(edition, "room", "stone", &vertices, &[[0, 1, 2]])
                .unwrap()
                .mdl;
            let original = mdl.clone();
            assert!(set_pc_model_mesh_inverted_counters(
                &mut mdl,
                &[("mesh", 61), ("missing", 62)],
            )
            .is_err());
            assert_eq!(mdl, original);

            let geometry = &original[MDL_PREAMBLE..];
            let root = word_at(geometry, 40);
            let child = word_at(geometry, word_at(geometry, root + 44));
            let counter = MDL_PREAMBLE + word_at(geometry, child + NODE_HEADER + 200);
            assert_eq!(word_at(&original, counter), 98);
            let mut expected = original;
            expected[counter..counter + 4].copy_from_slice(&61_u32.to_le_bytes());
            set_pc_model_mesh_inverted_counters(&mut mdl, &[("MESH", 61)]).unwrap();
            assert_eq!(mdl, expected);

            let at = MDL_PREAMBLE + child;
            mdl[at..at + 2].copy_from_slice(&(FLAG_MESH | FLAG_LIGHTSABER | 1).to_le_bytes());
            let before = mdl.clone();
            assert!(set_pc_model_mesh_inverted_counters(&mut mdl, &[("mesh", 62)]).is_err());
            assert_eq!(mdl, before);
        }
    }

    #[test]
    fn preserves_authored_bounds_independently_of_geometry() {
        let vertices = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]].map(|position| Vertex {
            position,
            normal: [0., 0., 1.],
            uv: [position[0], position[1]],
        });
        let model = ModelBounds {
            min: [-5., -5., -1.],
            max: [5., 5., 10.],
            radius: 40.,
        };
        let mesh = ModelBounds {
            min: [0., 0., -0.125],
            max: [1., 1., 0.25],
            radius: 2.,
        };
        for edition in [Edition::K1, Edition::K2] {
            let mut mdl = encode_static_mesh(edition, "room", "stone", &vertices, &[[0, 1, 2]])
                .unwrap()
                .mdl;
            let mut expected = mdl.clone();
            let geometry = &mdl[MDL_PREAMBLE..];
            let root = word_at(geometry, 40);
            let child = word_at(geometry, word_at(geometry, root + 44));
            assert!(set_pc_model_bounds(&mut mdl, Some(model), &[("missing", mesh)]).is_err());
            let bad = ModelBounds {
                radius: f32::NAN,
                ..model
            };
            assert!(set_pc_model_bounds(&mut mdl, Some(bad), &[("mesh", mesh)]).is_err());
            assert_eq!(mdl, expected);
            for (offset, values) in [
                (116, [-5., -5., -1., 5., 5., 10., 40.]),
                (
                    MDL_PREAMBLE + child + 100,
                    [0., 0., -0.125, 1., 1., 0.25, 2.],
                ),
            ] {
                for (field, value) in expected[offset..offset + 28]
                    .chunks_exact_mut(4)
                    .zip(values)
                {
                    field.copy_from_slice(&f32::to_le_bytes(value));
                }
            }
            set_pc_model_bounds(&mut mdl, Some(model), &[("MESH", mesh)]).unwrap();
            assert_eq!(mdl, expected);
        }
    }

    #[test]
    fn preserves_mesh_statistics_at_both_pc_header_offsets() {
        let vertices = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]].map(|position| Vertex {
            position,
            normal: [0., 0., 1.],
            uv: [position[0], position[1]],
        });
        let statistics = MeshStatistics {
            centroid: Some([-0., 1.25, -3.]),
            surface_area: Some(2.5),
        };
        for (edition, area_offset) in [(Edition::K1, 316), (Edition::K2, 324)] {
            let mut mdl = encode_static_mesh(edition, "room", "stone", &vertices, &[[0, 1, 2]])
                .unwrap()
                .mdl;
            let mut expected = mdl.clone();
            let geometry = &mdl[MDL_PREAMBLE..];
            let root = word_at(geometry, 40);
            let mesh = MDL_PREAMBLE + NODE_HEADER + word_at(geometry, word_at(geometry, root + 44));
            assert!(set_pc_model_mesh_statistics(
                &mut mdl,
                &[("mesh", statistics), ("missing", statistics)]
            )
            .is_err());
            assert!(set_pc_model_mesh_statistics(
                &mut mdl,
                &[(
                    "mesh",
                    MeshStatistics {
                        surface_area: Some(-1.),
                        ..statistics
                    }
                )]
            )
            .is_err());
            assert_eq!(mdl, expected);
            set_pc_model_mesh_statistics(
                &mut mdl,
                &[(
                    "MESH",
                    MeshStatistics {
                        surface_area: None,
                        ..statistics
                    },
                )],
            )
            .unwrap();
            floats(&mut expected, mesh + 48, &[-0., 1.25, -3.]);
            assert_eq!(mdl, expected);
            set_pc_model_mesh_statistics(
                &mut mdl,
                &[(
                    "mesh",
                    MeshStatistics {
                        centroid: None,
                        ..statistics
                    },
                )],
            )
            .unwrap();
            floats(&mut expected, mesh + area_offset, &[2.5]);
            assert_eq!(mdl, expected);
        }
    }

    #[test]
    fn changes_only_the_named_mesh_uv_animation() {
        let vertices = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]].map(|position| Vertex {
            position,
            normal: [0., 0., 1.],
            uv: [position[0], position[1]],
        });
        let settings = MeshUvAnimation {
            enabled: true,
            direction: [-0.125, 0.25],
            jitter: 0.0625,
            jitter_speed: 2.,
        };
        for edition in [Edition::K1, Edition::K2] {
            let mut mdl = encode_static_mesh(edition, "room", "stone", &vertices, &[[0, 1, 2]])
                .unwrap()
                .mdl;
            let original = mdl.clone();
            assert!(set_pc_model_uv_animations(
                &mut mdl,
                &[("mesh", settings), ("missing", settings)]
            )
            .is_err());
            assert_eq!(mdl, original);
            let geom = &original[MDL_PREAMBLE..];
            let root = word_at(geom, 40);
            let child = word_at(geom, word_at(geom, root + 44));
            let start = MDL_PREAMBLE + child + UV_ANIMATION_OFFSET;
            let end = start + UV_ANIMATION_SIZE;
            set_pc_model_uv_animations(&mut mdl, &[("MESH", settings)]).unwrap();
            assert_eq!(&mdl[..start], &original[..start]);
            assert_eq!(&mdl[end..], &original[end..]);
            assert_eq!(word_at(&mdl, start), 1);
            for (slot, coefficient) in settings.coefficients().into_iter().enumerate() {
                assert_eq!(
                    word_at(&mdl, start + 4 + slot * 4),
                    coefficient.to_bits() as usize
                );
            }
            set_pc_model_uv_animations(&mut mdl, &[("mesh", MeshUvAnimation::default())]).unwrap();
            assert_eq!(mdl, original);
        }
    }

    #[test]
    fn replaces_local_material_with_inherited_node_count() {
        for edition in [Edition::K1, Edition::K2] {
            let vertices = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]].map(|position| Vertex {
                position,
                normal: [0., 0., 1.],
                uv: [position[0], position[1]],
            });
            let mut mdl = encode_static_mesh(edition, "room", "old_tex", &vertices, &[[0, 1, 2]])
                .unwrap()
                .mdl;
            let count = MDL_PREAMBLE + 44;
            mdl[count..count + 4].copy_from_slice(&99u32.to_le_bytes());
            let original = mdl.clone();
            assert!(replace_pc_model_material(
                &mut mdl,
                MaterialSlot::Diffuse,
                "old_tex",
                "new_tex"
            )
            .is_err());
            assert_eq!(mdl, original);

            let name = MDL_PREAMBLE + SUPERMODEL_NAME.start;
            mdl[name..name + 8].copy_from_slice(b"base_fx\0");
            let mut expected = mdl.clone();
            let offset = expected
                .windows(b"old_tex\0".len())
                .position(|bytes| bytes == b"old_tex\0")
                .unwrap();
            expected[offset..offset + 7].copy_from_slice(b"new_tex");
            assert_eq!(
                replace_pc_model_material(&mut mdl, MaterialSlot::Diffuse, "old_tex", "new_tex")
                    .unwrap(),
                1
            );
            assert_eq!(mdl, expected);
        }
    }
}
