use std::{collections::HashMap, io::Result};

use super::{array, finite, floats, hierarchy::Layout, invalid, short, word};

const PALETTE_LEN: usize = 17;
pub(super) const MDX_BYTES: usize = 32;

/// One named bone and its contribution to a cooked vertex.
#[derive(Clone, Copy, Debug)]
pub struct SkinInfluence<'a> {
    pub bone: &'a str,
    pub weight: f32,
}

/// One row of up to four normalized influences per cooked vertex of a render mesh.
#[derive(Clone, Copy, Debug)]
pub struct SkinMesh<'a> {
    pub mesh_index: usize,
    pub weights: &'a [&'a [SkinInfluence<'a>]],
}

pub(super) struct PreparedSkin {
    rows: Vec<([f32; 4], [f32; 4])>,
    palette: Vec<u16>,
    inverse_map: Vec<f32>,
    bind: Vec<([f32; 4], [f32; 3])>,
}

impl PreparedSkin {
    pub(super) fn new(
        skin: SkinMesh<'_>,
        vertices: usize,
        order: &[usize],
        names: &[&str],
        layout: &Layout,
    ) -> Result<Self> {
        if vertices > i16::MAX as usize || skin.weights.len() != vertices {
            return Err(invalid(
                "PC skin needs one weight row per vertex and at most 32767 vertices",
            ));
        }
        let ordinals: HashMap<_, _> = order
            .iter()
            .enumerate()
            .map(|(index, &id)| (names[id].to_ascii_lowercase(), index))
            .collect();
        let mut inverse_map = vec![-1.; order.len()];
        let mut palette = Vec::new();
        let mut rows = Vec::with_capacity(vertices);
        for row in skin.weights {
            if row.is_empty() || row.len() > 4 {
                return Err(invalid("skin vertices need one to four bone influences"));
            }
            let mut weights = [0.; 4];
            let mut slots = [-1.; 4];
            let mut sum = 0.;
            for (index, influence) in row.iter().enumerate() {
                let bone = *ordinals
                    .get(&influence.bone.to_ascii_lowercase())
                    .ok_or_else(|| invalid("skin influence names an unknown bone"))?;
                if !influence.weight.is_finite() || influence.weight <= 0. {
                    return Err(invalid("skin influences need finite positive weights"));
                }
                let remap = &mut inverse_map[bone];
                if *remap < 0. {
                    if palette.len() == PALETTE_LEN {
                        return Err(invalid(
                            "PC skin supports at most 17 weighted bones per mesh",
                        ));
                    }
                    *remap = palette.len() as f32;
                    palette.push(
                        u16::try_from(bone).map_err(|_| invalid("skin bone index out of range"))?,
                    );
                    if bone > i16::MAX as usize {
                        return Err(invalid("skin bone index exceeds the signed PC palette"));
                    }
                }
                if slots[..index].contains(remap) {
                    return Err(invalid("duplicate skin influence"));
                }
                weights[index] = influence.weight;
                slots[index] = *remap;
                sum += influence.weight;
            }
            if (sum - 1.).abs() > 1e-4 {
                return Err(invalid("skin weights must add up to one"));
            }
            rows.push((weights, slots));
        }

        let skin_pose = layout.world[1 + skin.mesh_index];
        if skin_pose.scale == 0. {
            return Err(invalid("zero-scale skin has no inverse bind pose"));
        }
        let inverse_skin = skin_pose.inverse();
        let bind = order
            .iter()
            .map(|&id| {
                let pose = inverse_skin.then(layout.world[id]);
                if (pose.scale - 1.).abs() > f64::EPSILON {
                    return Err(invalid(
                        "skin inverse bind poses cannot store relative scale",
                    ));
                }
                let frame = pose.inverse();
                let [x, y, z, w] = frame.rotation;
                let [tx, ty, tz] = frame.position;
                Ok((
                    [finite(w)?, finite(x)?, finite(y)?, finite(z)?],
                    [finite(tx)?, finite(ty)?, finite(tz)?],
                ))
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            rows,
            palette,
            inverse_map,
            bind,
        })
    }

    pub(super) fn size(&self) -> usize {
        100 + self.bind.len() * 36
    }

    pub(super) fn write(&self, out: &mut [u8], start: usize, weights_offset: usize) {
        let count = self.bind.len();
        let inverse_map = start + 100;
        let quaternions = inverse_map + 4 * count;
        let translations = quaternions + 16 * count;
        let constants = translations + 12 * count;
        word(out, start + 12, weights_offset as u32);
        word(out, start + 16, (weights_offset + 16) as u32);
        word(out, start + 20, inverse_map as u32);
        word(out, start + 24, count as u32);
        array(out, start + 28, quaternions, count);
        array(out, start + 40, translations, count);
        array(out, start + 52, constants, count);
        for (index, &node) in self.palette.iter().enumerate() {
            short(out, start + 64 + 2 * index, node);
        }
        floats(out, inverse_map, &self.inverse_map);
        for (index, (rotation, position)) in self.bind.iter().enumerate() {
            floats(out, quaternions + 16 * index, rotation);
            floats(out, translations + 12 * index, position);
        }
    }

    pub(super) fn append_mdx(&self, mdx: &mut Vec<u8>, index: usize) {
        let (weights, slots) = self.rows[index];
        for value in weights.into_iter().chain(slots) {
            mdx.extend(value.to_le_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdl::{TileGroup, TileHierarchy};

    #[test]
    fn builds_the_palette_and_bind_poses_in_geometry_order() {
        let groups = [
            TileGroup {
                name: "bone_a",
                parent: "root",
                position: [0.; 3],
                orientation: [0., 0., 0., 1.],
            },
            TileGroup {
                name: "bone_b",
                parent: "bone_a",
                position: [0., 0., 1.],
                orientation: [0., 0., 0., 1.],
            },
        ];
        let names = ["root", "cloth", "bone_a", "bone_b"];
        let layout = Layout::new(
            &names,
            1,
            TileHierarchy {
                groups: &groups,
                attachments: &[],
            },
            &[],
        )
        .unwrap();
        let order = layout.preorder();
        let bone_a = SkinInfluence {
            bone: "bone_a",
            weight: 1.,
        };
        let bone_b = SkinInfluence {
            bone: "bone_b",
            weight: 1.,
        };
        let weights: &[&[SkinInfluence<'_>]] = &[&[bone_b], &[bone_a], &[bone_b]];
        let skin = SkinMesh {
            mesh_index: 0,
            weights,
        };
        let output = PreparedSkin::new(skin, 3, &order, &names, &layout).unwrap();
        assert_eq!(output.palette, [3, 2]);
        assert_eq!(output.inverse_map, [-1., -1., 1., 0.]);
        assert_eq!(output.rows[0], ([1., 0., 0., 0.], [0., -1., -1., -1.]));
        assert_eq!(output.rows[1].1[0], 1.);
        assert_eq!(output.bind[3], ([1., 0., 0., 0.], [0., 0., -1.]));
        assert!(PreparedSkin::new(skin, 4, &order, &names, &layout).is_err());
    }
}
