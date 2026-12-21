//! Static light nodes for PC Odyssey tile models.

use super::{array, floats, invalid, resref, short, word, Result};

const LIGHT_HEADER_SIZE: usize = 92;
const NODE_HEADER_SIZE: usize = 80;
const CONTROLLER_SIZE: usize = 16;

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
    pub position: [f32; 3],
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
}

impl StaticTileLight<'_> {
    fn controllers(&self) -> impl Iterator<Item = (u32, &[f32])> {
        [
            (8, self.position.as_slice()),
            (76, self.color.as_ref().map_or(&[][..], |v| v.as_slice())),
            (88, self.radius.as_slice()),
            (96, self.shadow_radius.as_slice()),
            (100, self.vertical_displacement.as_slice()),
            (140, self.multiplier.as_slice()),
        ]
        .into_iter()
        .filter(|(_, values)| !values.is_empty())
    }

    pub(super) fn validate(&self) -> Result<()> {
        if self.flares.len() > 64 {
            return Err(invalid("a tile light supports at most 64 flares"));
        }
        if !self.flare_radius.is_finite()
            || self
                .controllers()
                .any(|(_, values)| values.iter().any(|v| !v.is_finite()))
        {
            return Err(invalid("light radius and controller values must be finite"));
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
                .map(|(_, v)| CONTROLLER_SIZE + (v.len() + 1) * 4)
                .sum::<usize>()
    }

    pub(super) fn write(&self, out: &mut [u8], node: usize) {
        let header = node + NODE_HEADER_SIZE;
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

        let controllers = next;
        let count = self.controllers().count();
        let data = controllers + count * CONTROLLER_SIZE;
        let mut word_index = 0;
        for (index, (kind, values)) in self.controllers().enumerate() {
            let row = controllers + index * CONTROLLER_SIZE;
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
}
