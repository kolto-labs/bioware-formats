use std::collections::{HashMap, HashSet};
use std::io::{Error, ErrorKind, Result};

use super::{invalid, pc_model_geometry, resref, MDL_PREAMBLE};

const NODE_HEADER: usize = 80;
const MODEL_HEADER: usize = 196;
const SUPERMODEL_NAME: std::ops::Range<usize> = 136..168;
const FLAG_HEADER: u16 = 0x0001;
const FLAG_MESH: u16 = 0x0020;
const MATERIAL_WIDTH: usize = 32;
const UV_ANIMATION_OFFSET: usize = NODE_HEADER + 232;
const UV_ANIMATION_SIZE: usize = 20;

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

/// Native UV animation fields on a PC Odyssey render mesh.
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
    let root = word_at(geometry, 40);
    let mut pending = vec![(root, None)];
    let mut visited = HashSet::from([root]);
    while let Some((offset, parent)) = pending.pop() {
        let bytes = geometry
            .get(offset..)
            .filter(|_| offset >= MODEL_HEADER)
            .ok_or_else(|| invalid("invalid model node offset"))?;
        let node = bytes
            .get(..NODE_HEADER)
            .ok_or_else(|| invalid("truncated model node"))?;
        let flags = u16::from_le_bytes([node[0], node[1]]);
        if flags & FLAG_HEADER == 0 || parent.is_some_and(|parent| word_at(node, 12) != parent) {
            return Err(invalid("invalid model node header or parent"));
        }
        if flags & FLAG_MESH != 0 {
            visit(offset, bytes)?;
        }
        let children = word_at(node, 48);
        if children > local_limit || children != word_at(node, 52) {
            return Err(invalid("invalid model child count"));
        }
        if children != 0 {
            let table = geometry
                .get(word_at(node, 44)..)
                .and_then(|bytes| bytes.get(..children * 4))
                .ok_or_else(|| invalid("invalid model child table"))?;
            for entry in table.chunks_exact(4) {
                let child = word_at(entry, 0);
                if !visited.insert(child) || visited.len() > local_limit {
                    return Err(invalid("model geometry is not a tree"));
                }
                pending.push((child, Some(offset)));
            }
        }
    }
    if !has_supermodel && visited.len() != node_count {
        return Err(invalid("model node count does not match its geometry tree"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdl::{encode_static_mesh, Edition, Vertex};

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
