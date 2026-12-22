//! Static light nodes for PC Odyssey tile models.

use std::collections::HashMap;

use super::wire::{names, read_word, walk_nodes, MAX_NODE_ID};
use super::{
    array, floats, invalid, pc_model_geometry, resref, static_controller_size, word,
    write_static_controllers, ModelBytes, Result, MDL_PREAMBLE,
};

const LIGHT_HEADER_SIZE: usize = 92;
const NODE_HEADER_SIZE: usize = 80;
const DEFAULT_CONTROLLER_ORDER: [u32; 7] = [8, 20, 76, 88, 96, 100, 140];

#[derive(Clone, Copy, Debug)]
pub struct TileFlare<'a> {
    pub texture: &'a str,
    pub size: f32,
    pub position: f32,
    pub color_shift: [f32; 3],
}

/// A light directly below the static tile root. Coordinates are root-relative.
/// Absent controller values are left to the engine's defaults.
#[derive(Clone, Copy, Debug, Default)]
pub struct StaticTileLight<'a> {
    pub node_name: &'a str,
    /// Position in the node header, separate from the time-zero controller.
    pub rest_position: [f32; 3],
    /// Position in the time-zero controller.
    pub position: [f32; 3],
    /// Explicit static orientation controller in XYZW order.
    pub orientation: Option<[f32; 4]>,
    pub color: Option<[f32; 3]>,
    pub radius: Option<f32>,
    pub shadow_radius: Option<f32>,
    pub vertical_displacement: Option<f32>,
    pub multiplier: Option<f32>,
    pub flare_radius: f32,
    pub priority: u32,
    pub ambient_only: bool,
    pub dynamic_type: u32,
    pub affect_dynamic: bool,
    pub shadow: bool,
    pub flare: bool,
    pub fading_light: bool,
    pub flares: &'a [TileFlare<'a>],
    /// Original controller order, or empty to use the canonical order.
    /// A supplied order must list every present controller exactly once.
    pub controller_order: &'a [u32],
}

impl ModelBytes {
    /// Set the node-header orientations of named lights in XYZW order.
    /// Time-zero controllers, animation nodes and the MDX keep their bytes.
    pub fn set_light_rest_orientations(&mut self, orientations: &[(&str, [f32; 4])]) -> Result<()> {
        if orientations.is_empty() {
            return Ok(());
        }
        let mut targets = HashMap::with_capacity(orientations.len());
        for &(name, orientation) in orientations {
            super::animation::validate_orientation(orientation)?;
            if name.is_empty()
                || name.contains('\0')
                || targets
                    .insert(name.to_ascii_lowercase(), (orientation, None))
                    .is_some()
            {
                return Err(invalid("expected unique light node names"));
            }
        }

        let geometry = pc_model_geometry(&self.mdl)?;
        let names = names(geometry)?;
        walk_nodes(
            geometry,
            read_word(geometry, 40)?,
            MAX_NODE_ID + 1,
            |offset, _, node| {
                let index = u16::from_le_bytes([node[4], node[5]]) as usize;
                let name = names
                    .get(index)
                    .ok_or_else(|| invalid("invalid model node name index"))?;
                if let Some((_, location)) = targets.get_mut(&name.to_ascii_lowercase()) {
                    if u16::from_le_bytes([node[0], node[1]]) != 0x0003 {
                        return Err(invalid("rest orientation target must be a light"));
                    }
                    if location.replace(MDL_PREAMBLE + offset + 28).is_some() {
                        return Err(invalid("ambiguous light rest orientation target"));
                    }
                }
                Ok(())
            },
        )?;
        if targets.values().any(|(_, offset)| offset.is_none()) {
            return Err(invalid("light rest orientation target not found"));
        }
        for ([x, y, z, w], offset) in targets.into_values() {
            if let Some(offset) = offset {
                floats(&mut self.mdl, offset, &[w, x, y, z]);
            }
        }
        Ok(())
    }
}

impl StaticTileLight<'_> {
    fn controller_values(&self, kind: u32) -> &[f32] {
        match kind {
            8 => &self.position,
            20 => self
                .orientation
                .as_ref()
                .map_or(&[], |value| value.as_slice()),
            76 => self.color.as_ref().map_or(&[], |value| value.as_slice()),
            88 => self.radius.as_slice(),
            96 => self.shadow_radius.as_slice(),
            100 => self.vertical_displacement.as_slice(),
            140 => self.multiplier.as_slice(),
            _ => &[],
        }
    }

    fn controllers(&self) -> impl Iterator<Item = (u32, &[f32])> {
        let order = if self.controller_order.is_empty() {
            &DEFAULT_CONTROLLER_ORDER
        } else {
            self.controller_order
        };
        order
            .iter()
            .map(|&kind| (kind, self.controller_values(kind)))
            .filter(|(_, values)| !values.is_empty())
    }

    pub(super) fn validate(&self) -> Result<()> {
        if !self.controller_order.is_empty()
            && (self.controller_order.len()
                != DEFAULT_CONTROLLER_ORDER
                    .iter()
                    .filter(|&&kind| !self.controller_values(kind).is_empty())
                    .count()
                || self
                    .controller_order
                    .iter()
                    .enumerate()
                    .any(|(index, &kind)| {
                        self.controller_values(kind).is_empty()
                            || self.controller_order[..index].contains(&kind)
                    }))
        {
            return Err(invalid(
                "light controller order must list every present controller once",
            ));
        }
        if self.flares.len() > 64 {
            return Err(invalid("a tile light supports at most 64 flares"));
        }
        if !self.flare_radius.is_finite()
            || !self.rest_position.into_iter().all(f32::is_finite)
            || self
                .controllers()
                .any(|(_, values)| values.iter().any(|v| !v.is_finite()))
        {
            return Err(invalid(
                "light rest position, radius and controller values must be finite",
            ));
        }
        if self.flares.iter().any(|flare| {
            !resref(flare.texture)
                || !flare.size.is_finite()
                || !flare.position.is_finite()
                || flare.color_shift.iter().any(|v| !v.is_finite())
        }) {
            return Err(invalid(
                "expected valid flare texture names and finite flare values",
            ));
        }
        Ok(())
    }

    pub(super) fn block_size(&self) -> usize {
        NODE_HEADER_SIZE
            + LIGHT_HEADER_SIZE
            + self.flares.len() * 24
            + self
                .flares
                .iter()
                .map(|f| f.texture.len() + 1)
                .sum::<usize>()
            + self
                .controllers()
                .map(|(_, v)| static_controller_size(v))
                .sum::<usize>()
    }

    pub(super) fn write(&self, out: &mut [u8], node: usize) {
        let header = node + NODE_HEADER_SIZE;
        floats(out, node + 16, &self.rest_position);
        floats(out, header, &[self.flare_radius]);
        for (index, value) in [
            self.priority,
            u32::from(self.ambient_only),
            self.dynamic_type,
            u32::from(self.affect_dynamic),
            u32::from(self.shadow),
            u32::from(self.flare),
            u32::from(self.fading_light),
        ]
        .into_iter()
        .enumerate()
        {
            word(out, header + 64 + index * 4, value);
        }

        let count = self.flares.len();
        let sizes = header + LIGHT_HEADER_SIZE;
        let positions = sizes + count * 4;
        let colors = positions + count * 4;
        let textures = colors + count * 12;
        let mut next = textures + count * 4;
        if count != 0 {
            for (index, offset) in [sizes, positions, colors, textures].into_iter().enumerate() {
                array(out, header + 16 + index * 12, offset, count);
            }
            for (index, flare) in self.flares.iter().enumerate() {
                floats(out, sizes + index * 4, &[flare.size]);
                floats(out, positions + index * 4, &[flare.position]);
                floats(out, colors + index * 12, &flare.color_shift);
                word(out, textures + index * 4, next as u32);
                out[next..next + flare.texture.len()].copy_from_slice(flare.texture.as_bytes());
                next += flare.texture.len() + 1;
            }
        }

        write_static_controllers(
            out,
            node,
            next,
            self.controllers().count(),
            self.controllers(),
        );
    }
}
