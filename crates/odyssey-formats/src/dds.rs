//! DirectDraw Surface interchange for single-layer BC1 and BC3 textures.
//!
//! Legacy DXT1 and DXT5 DDS containers hold the same blocks as ordinary
//! compressed Odyssey TPC textures. This module retains block and mip order.
//! Keep TPC texture metadata such as TXI and alpha-test values separately.

use std::fmt;

use crate::tpc::PixelFormat;

const HEADER_LEN: usize = 128;
const DDSD_TEXTURE: u32 = 0x1007;
const DDSD_MIPMAPCOUNT: u32 = 0x0002_0000;
const DDSD_LINEARSIZE: u32 = 0x0008_0000;
const DDPF_FOURCC: u32 = 0x4;
const DDSCAPS_TEXTURE: u32 = 0x1000;
const DDSCAPS_COMPLEX: u32 = 0x8;
const DDSCAPS_MIPMAP: u32 = 0x0040_0000;
const DDSCAPS2_CUBEMAP_OR_VOLUME: u32 = 0x0020_fe00;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DdsError(pub &'static str);

impl fmt::Display for DdsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for DdsError {}

/// A borrowed view of one DDS surface and its mip levels.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Texture<'a> {
    pub width: u16,
    pub height: u16,
    pub format: PixelFormat,
    pub levels: Vec<&'a [u8]>,
}

impl<'a> Texture<'a> {
    /// Read a legacy 2D DXT1 or DXT5 DDS in the Odyssey texture dimension range.
    ///
    /// A zero mip count represents a single level. The payload must match the
    /// declared mip chain exactly. Cubemaps, volume textures and DX10 headers
    /// are outside this API.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, DdsError> {
        if bytes.len() < HEADER_LEN {
            return Err(DdsError("truncated DDS header"));
        }
        let (header, mut payload) = bytes.split_at(HEADER_LEN);
        let word =
            |offset: usize| u32::from_le_bytes(header[offset..offset + 4].try_into().unwrap());
        if &header[..4] != b"DDS " || word(4) != 124 || word(76) != 32 {
            return Err(DdsError("invalid DDS header"));
        }
        if word(24) > 1 || word(112) & DDSCAPS2_CUBEMAP_OR_VOLUME != 0 {
            return Err(DdsError("DDS cubemaps and volume textures are unsupported"));
        }
        if word(80) & DDPF_FOURCC == 0 {
            return Err(DdsError("DDS pixel format does not declare a FourCC"));
        }

        let format = match &header[84..88] {
            b"DXT1" => PixelFormat::Bc1,
            b"DXT5" => PixelFormat::Bc3,
            _ => return Err(DdsError("expected a DXT1 or DXT5 DDS")),
        };
        let dimension = |offset| {
            u16::try_from(word(offset)).map_err(|_| DdsError("DDS dimension exceeds TPC range"))
        };
        let (width, height) = (dimension(16)?, dimension(12)?);
        let count = word(28).max(1) as usize;
        let sizes = level_sizes(width, height, format, count)?;
        let mut levels = Vec::with_capacity(count);
        for size in sizes {
            if payload.len() < size {
                return Err(DdsError("truncated DDS mip data"));
            }
            let (level, rest) = payload.split_at(size);
            levels.push(level);
            payload = rest;
        }
        if !payload.is_empty() {
            return Err(DdsError("unexpected bytes after the DDS mip chain"));
        }
        Ok(Self {
            width,
            height,
            format,
            levels,
        })
    }

    /// Write a canonical legacy DDS with the existing mip payloads.
    pub fn to_bytes(&self) -> Result<Vec<u8>, DdsError> {
        encode(self.width, self.height, self.format, &self.levels)
    }
}

/// Wrap compressed levels in a canonical legacy DDS header without recompressing.
pub fn encode(
    width: u16,
    height: u16,
    format: PixelFormat,
    levels: &[impl AsRef<[u8]>],
) -> Result<Vec<u8>, DdsError> {
    let fourcc = match format {
        PixelFormat::Bc1 => b"DXT1",
        PixelFormat::Bc3 => b"DXT5",
        _ => return Err(DdsError("DDS output requires BC1 or BC3 blocks")),
    };
    let sizes = level_sizes(width, height, format, levels.len())?;
    if levels
        .iter()
        .map(|level| level.as_ref().len())
        .ne(sizes.iter().copied())
    {
        return Err(DdsError("DDS mip data size does not match its dimensions"));
    }
    let linear_size =
        u32::try_from(sizes[0]).map_err(|_| DdsError("DDS base level is too large"))?;
    let mut header = [0u8; HEADER_LEN];
    header[..4].copy_from_slice(b"DDS ");
    header[84..88].copy_from_slice(fourcc);
    let mut flags = DDSD_TEXTURE | DDSD_LINEARSIZE;
    let mut caps = DDSCAPS_TEXTURE;
    if levels.len() > 1 {
        flags |= DDSD_MIPMAPCOUNT;
        caps |= DDSCAPS_COMPLEX | DDSCAPS_MIPMAP;
    }
    for (offset, value) in [
        (4, 124),
        (8, flags),
        (12, u32::from(height)),
        (16, u32::from(width)),
        (20, linear_size),
        (28, levels.len() as u32),
        (76, 32),
        (80, DDPF_FOURCC),
        (108, caps),
    ] {
        header[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    let mut result = header.to_vec();
    for level in levels {
        result.extend_from_slice(level.as_ref());
    }
    Ok(result)
}

fn level_sizes(
    width: u16,
    height: u16,
    format: PixelFormat,
    count: usize,
) -> Result<Vec<usize>, DdsError> {
    let max_levels = u16::BITS - width.max(height).leading_zeros();
    if width == 0 || height == 0 || count == 0 || count > max_levels as usize {
        return Err(DdsError("invalid DDS dimensions or mip count"));
    }
    (0..count)
        .map(|mip| {
            format
                .level_size((width >> mip).max(1), (height >> mip).max(1))
                .map_err(|err| DdsError(err.0))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_partial_blocks_and_multiple_mips() {
        let source = [vec![0x52; 32], vec![0x63; 16], vec![0x74; 16]];
        let bytes = encode(5, 3, PixelFormat::Bc3, &source).unwrap();
        assert_eq!(&bytes[..4], b"DDS ");
        assert_eq!(&bytes[8..12], &0x000a_1007u32.to_le_bytes());
        assert_eq!(&bytes[20..24], &32u32.to_le_bytes());
        assert_eq!(&bytes[28..32], &3u32.to_le_bytes());
        assert_eq!(&bytes[84..88], b"DXT5");
        assert_eq!(&bytes[108..112], &0x0040_1008u32.to_le_bytes());
        assert_eq!(&bytes[128..], &source.concat());
        let parsed = Texture::parse(&bytes).unwrap();
        assert_eq!((parsed.width, parsed.height), (5, 3));
        assert_eq!(parsed.format, PixelFormat::Bc3);
        assert_eq!(
            parsed.levels,
            source.iter().map(Vec::as_slice).collect::<Vec<_>>()
        );
        assert_eq!(parsed.to_bytes().unwrap(), bytes);
    }

    #[test]
    fn reads_single_mip_with_unspecified_count_and_linear_size() {
        let mut bytes = encode(4, 4, PixelFormat::Bc1, &[[5; 8]]).unwrap();
        bytes[20..32].fill(0);
        let parsed = Texture::parse(&bytes).unwrap();
        assert_eq!(parsed.levels, [&[5; 8][..]]);
        assert_eq!(parsed.format, PixelFormat::Bc1);
    }

    #[test]
    fn rejects_invalid_format_dimensions_and_payload() {
        assert!(encode(0, 4, PixelFormat::Bc1, &[[0; 8]]).is_err());
        assert!(encode(4, 4, PixelFormat::Bc1, &[[0; 8]; 4]).is_err());
        assert!(encode(5, 3, PixelFormat::Bc1, &[[0; 8]]).is_err());
        assert!(encode(1, 1, PixelFormat::Rgba, &[[0; 4]]).is_err());
        let mut bytes = encode(4, 4, PixelFormat::Bc1, &[[0; 8]]).unwrap();
        assert!(Texture::parse(&bytes[..135]).is_err());
        bytes.push(0);
        assert!(Texture::parse(&bytes).is_err());
        bytes.pop();
        bytes[112..116].copy_from_slice(&0x200u32.to_le_bytes());
        assert!(Texture::parse(&bytes).is_err());
        bytes[112..116].fill(0);
        bytes[84..88].copy_from_slice(b"DX10");
        assert!(Texture::parse(&bytes).is_err());
    }
}
