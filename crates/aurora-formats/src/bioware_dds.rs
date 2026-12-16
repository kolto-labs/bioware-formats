//! The compact BioWare DDS layout used by stock Neverwinter Nights textures.
//!
//! The five little-endian header words give width, height, source channel
//! count, base-level byte size and the engine's alpha value. Mip count is
//! inferred from the payload. Levels halve each dimension, down to one pixel.

use std::fmt;

pub use crate::block_compression::BlockCompression;

const HEADER_LEN: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DdsError(pub &'static str);

impl fmt::Display for DdsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for DdsError {}

/// A compact DDS texture backed by borrowed compressed blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Texture<'a> {
    pub width: u32,
    pub height: u32,
    pub compression: BlockCompression,
    /// The original 32-bit alpha metadata, including any NaN payload bits.
    pub alpha_bits: u32,
    pub levels: Vec<&'a [u8]>,
    /// Opaque bytes after a complete mip chain, present in some stock assets.
    pub trailing: &'a [u8],
}

impl<'a> Texture<'a> {
    /// Read a compact DDS with at least a complete base level.
    ///
    /// Short chains can end at a mip boundary. A partial mip is rejected.
    /// Data beyond the full chain is retained without assigning it a layout.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, DdsError> {
        let header = bytes
            .get(..HEADER_LEN)
            .ok_or(DdsError("truncated BioWare DDS header"))?;
        if header.starts_with(b"DDS ") {
            return Err(DdsError("expected the compact BioWare DDS header"));
        }
        let word =
            |offset: usize| u32::from_le_bytes(header[offset..offset + 4].try_into().unwrap());
        let width = word(0);
        let height = word(4);
        let compression = match word(8) {
            3 => BlockCompression::Bc1,
            4 => BlockCompression::Bc3,
            _ => return Err(DdsError("unsupported BioWare DDS source channel count")),
        };
        let alpha_bits = word(16);
        let mut payload = &bytes[HEADER_LEN..];
        let mut levels = Vec::new();
        let sizes = level_sizes(width, height, compression)?;
        if u32::try_from(sizes[0]) != Ok(word(12)) {
            return Err(DdsError("BioWare DDS base level does not match the header"));
        }
        for size in sizes {
            if payload.is_empty() && !levels.is_empty() {
                break;
            }
            if payload.len() < size {
                return Err(DdsError("truncated BioWare DDS mip data"));
            }
            let (level, rest) = payload.split_at(size);
            levels.push(level);
            payload = rest;
        }
        Ok(Self {
            width,
            height,
            compression,
            alpha_bits,
            levels,
            trailing: payload,
        })
    }

    /// The header's floating-point alpha value.
    pub fn alpha(&self) -> f32 {
        f32::from_bits(self.alpha_bits)
    }

    /// Serialize the header, compressed levels, and any opaque suffix.
    pub fn to_bytes(&self) -> Result<Vec<u8>, DdsError> {
        let sizes = level_sizes(self.width, self.height, self.compression)?;
        if self.levels.is_empty()
            || self.levels.len() > sizes.len()
            || self
                .levels
                .iter()
                .map(|level| level.len())
                .ne(sizes.iter().copied().take(self.levels.len()))
        {
            return Err(DdsError(
                "BioWare DDS mip data does not match its dimensions",
            ));
        }
        if !self.trailing.is_empty() && self.levels.len() != sizes.len() {
            return Err(DdsError("BioWare DDS suffix requires a full mip chain"));
        }

        let base_size =
            u32::try_from(sizes[0]).map_err(|_| DdsError("BioWare DDS base level is too large"))?;
        let channels = match self.compression {
            BlockCompression::Bc1 => 3u32,
            BlockCompression::Bc3 => 4,
        };
        let mut output = Vec::new();
        for word in [
            self.width,
            self.height,
            channels,
            base_size,
            self.alpha_bits,
        ] {
            output.extend_from_slice(&word.to_le_bytes());
        }
        for level in &self.levels {
            output.extend_from_slice(level);
        }
        output.extend_from_slice(self.trailing);
        Ok(output)
    }
}

fn level_sizes(
    width: u32,
    height: u32,
    compression: BlockCompression,
) -> Result<Vec<usize>, DdsError> {
    if width == 0 || height == 0 {
        return Err(DdsError("BioWare DDS dimensions must be positive"));
    }
    let count = u32::BITS - width.max(height).leading_zeros();
    (0..count)
        .map(|i| {
            compression
                .level_size((width >> i).max(1), (height >> i).max(1))
                .ok_or(DdsError("BioWare DDS mip size exceeds addressable memory"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_rectangular_mips_and_opaque_suffix() {
        let texture = Texture {
            width: 4,
            height: 16,
            compression: BlockCompression::Bc3,
            alpha_bits: 0x7fc0_1234,
            levels: vec![&[3; 64], &[2; 32], &[1; 16], &[9; 16], &[8; 16]],
            trailing: b"opaque",
        };
        let bytes = texture.to_bytes().unwrap();
        assert_eq!(
            &bytes[..16],
            &[4, 0, 0, 0, 16, 0, 0, 0, 4, 0, 0, 0, 64, 0, 0, 0]
        );
        let parsed = Texture::parse(&bytes).unwrap();
        assert_eq!(parsed, texture);
        assert_eq!(parsed.alpha().to_bits(), texture.alpha_bits);
        assert_eq!(parsed.to_bytes().unwrap(), bytes);
    }

    #[test]
    fn accepts_short_chain_with_partial_edge_blocks_but_rejects_incomplete_levels() {
        let texture = Texture {
            width: 7,
            height: 5,
            compression: BlockCompression::Bc1,
            alpha_bits: 1f32.to_bits(),
            levels: vec![&[5; 32], &[8; 8]],
            trailing: b"",
        };
        let mut bytes = texture.to_bytes().unwrap();
        assert_eq!(Texture::parse(&bytes).unwrap(), texture);
        assert!(Texture::parse(&bytes[..bytes.len() - 1]).is_err());
        bytes[12] = 16;
        assert!(Texture::parse(&bytes).is_err());
    }

    #[test]
    fn rejects_standard_dds_and_ambiguous_suffix_on_short_chain() {
        let mut header = [0u8; 20];
        header[..4].copy_from_slice(b"DDS ");
        assert!(Texture::parse(&header).is_err());
        assert!(Texture {
            width: 8,
            height: 8,
            compression: BlockCompression::Bc1,
            alpha_bits: 0,
            levels: vec![&[0; 32]],
            trailing: b"this would look like part of another mip",
        }
        .to_bytes()
        .is_err());
    }
}
