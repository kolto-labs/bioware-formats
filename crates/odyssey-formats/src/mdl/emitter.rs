//! Static particle emitter nodes for PC Odyssey tile models.

use super::{
    floats, invalid, short, static_controller_size, word, write_static_controllers, Result,
};

const NODE_HEADER_SIZE: usize = 80;
const EMITTER_HEADER_SIZE: usize = 224;

/// Number of components in one value of a supported emitter animation controller.
pub fn emitter_animation_columns(kind: u32) -> Option<usize> {
    match kind {
        284 | 380 | 392 => Some(3),
        80..=200 | 216..=240 | 252..=272 if kind & 3 == 0 => Some(1),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct StaticEmitterController<'a> {
    pub kind: u32,
    /// One time-zero row in native component order. Orientations use XYZW.
    pub values: &'a [f32],
}

/// A particle emitter in a static tile. Transform controllers are relative
/// to the parent. Controller IDs, flag bits, and the reserved byte use their
/// native wire values so callers can preserve existing data.
#[derive(Clone, Copy, Debug, Default)]
pub struct StaticTileEmitter<'a> {
    pub node_name: &'a str,
    pub dead_space: f32,
    pub blast_radius: f32,
    pub blast_length: f32,
    pub branch_count: u32,
    pub control_point_smoothing: u32,
    pub x_grid: u32,
    pub y_grid: u32,
    pub spawn_type: u32,
    pub update: &'a str,
    pub render: &'a str,
    pub blend: &'a str,
    pub texture: &'a str,
    pub chunk_name: &'a str,
    pub two_sided_texture: u32,
    pub loop_value: u32,
    pub render_order: u16,
    pub frame_blending: u8,
    pub depth_texture_name: &'a str,
    pub reserved_byte: u8,
    pub flags: u32,
    pub controllers: &'a [StaticEmitterController<'a>],
}

impl StaticTileEmitter<'_> {
    fn strings(&self) -> [(usize, usize, &str); 6] {
        [
            (32, 32, self.update),
            (64, 32, self.render),
            (96, 32, self.blend),
            (128, 32, self.texture),
            (160, 16, self.chunk_name),
            (187, 32, self.depth_texture_name),
        ]
    }

    pub(super) fn validate(&self) -> Result<()> {
        if self.strings().iter().any(|(_, capacity, text)| {
            text.len() >= *capacity || !text.is_ascii() || text.as_bytes().contains(&0)
        }) {
            return Err(invalid(
                "emitter strings must be ASCII and fit their terminated fields",
            ));
        }
        if [self.dead_space, self.blast_radius, self.blast_length]
            .iter()
            .any(|value| !value.is_finite())
        {
            return Err(invalid("emitter header values must be finite"));
        }
        if self.controllers.len() > 4096 {
            return Err(invalid("too many emitter controllers"));
        }
        let mut kinds = std::collections::HashSet::new();
        for controller in self.controllers {
            let columns_match = match controller.kind {
                8 => controller.values.len() == 3,
                20 => controller.values.len() == 4,
                36 => controller.values.len() == 1,
                _ => matches!(controller.values.len(), 1 | 3 | 4),
            };
            if !kinds.insert(controller.kind)
                || !columns_match
                || controller.values.iter().any(|value| !value.is_finite())
            {
                return Err(invalid(
                    "expected unique emitter controllers with finite scalar, vector, or quaternion rows",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn block_size(&self) -> usize {
        NODE_HEADER_SIZE
            + EMITTER_HEADER_SIZE
            + self
                .controllers
                .iter()
                .map(|row| static_controller_size(row.values))
                .sum::<usize>()
    }

    pub(super) fn write(&self, out: &mut [u8], node: usize) {
        let header = node + NODE_HEADER_SIZE;
        floats(
            out,
            header,
            &[self.dead_space, self.blast_radius, self.blast_length],
        );
        for (index, value) in [
            self.branch_count,
            self.control_point_smoothing,
            self.x_grid,
            self.y_grid,
            self.spawn_type,
        ]
        .into_iter()
        .enumerate()
        {
            word(out, header + 12 + index * 4, value);
        }
        for (offset, _, text) in self.strings() {
            out[header + offset..header + offset + text.len()].copy_from_slice(text.as_bytes());
        }
        word(out, header + 176, self.two_sided_texture);
        word(out, header + 180, self.loop_value);
        short(out, header + 184, self.render_order);
        out[header + 186] = self.frame_blending;
        out[header + 219] = self.reserved_byte;
        word(out, header + 220, self.flags);

        // Store the rest transform in the node header as well as in the controllers,
        // as MDLOps does for static emitters. The header stores its quaternion WXYZ.
        for controller in self.controllers {
            match (controller.kind, controller.values) {
                (8, [x, y, z]) => floats(out, node + 16, &[*x, *y, *z]),
                (20, [x, y, z, w]) => floats(out, node + 28, &[*w, *x, *y, *z]),
                _ => {}
            }
        }

        write_static_controllers(
            out,
            node,
            header + EMITTER_HEADER_SIZE,
            self.controllers.len(),
            self.controllers.iter().map(|row| (row.kind, row.values)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdl::{encode_static_tile_with_emitters, Edition};

    fn read_word(bytes: &[u8], offset: usize) -> usize {
        u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize
    }

    #[test]
    fn retains_emitter_flags_and_the_reserved_byte() {
        let emitter = StaticTileEmitter {
            node_name: "particles",
            depth_texture_name: "depth",
            reserved_byte: 63,
            flags: 0x8000_0800,
            controllers: &[
                StaticEmitterController {
                    kind: 88,
                    values: &[13.0],
                },
                StaticEmitterController {
                    kind: 8,
                    values: &[1.25, 2.5, 3.75],
                },
                StaticEmitterController {
                    kind: 20,
                    values: &[0.0, 0.0, 0.6, 0.8],
                },
            ],
            ..Default::default()
        };
        for edition in [Edition::K1, Edition::K2] {
            let model =
                encode_static_tile_with_emitters(edition, "room", &[], None, &[], &[emitter])
                    .unwrap();
            assert!(model.mdx.is_empty());
            let mdl = &model.mdl[12..];
            let root = read_word(mdl, 40);
            let child = read_word(mdl, read_word(mdl, root + 44));
            let header = child + NODE_HEADER_SIZE;
            let controllers = read_word(mdl, child + 56);
            let controller_data = read_word(mdl, child + 68);
            assert_eq!(mdl[child], 5);
            assert_eq!(read_word(mdl, child + 16), 1.25_f32.to_bits() as usize);
            assert_eq!(read_word(mdl, child + 28), 0.8_f32.to_bits() as usize);
            assert_eq!(read_word(mdl, child + 40), 0.6_f32.to_bits() as usize);
            assert_eq!(&mdl[header + 187..header + 193], b"depth\0");
            assert_eq!(mdl[header + 219], 63);
            assert_eq!(read_word(mdl, header + 220), 0x8000_0800);
            assert_eq!(controllers, header + EMITTER_HEADER_SIZE);
            assert_eq!(read_word(mdl, controllers), 88);
            assert_eq!(
                read_word(mdl, controller_data + 4),
                13.0_f32.to_bits() as usize
            );
        }
    }
}
