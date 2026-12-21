//! DirectDraw Surface interchange for single-layer BC1 and BC3 textures.
//!
//! Legacy DXT1/DXT5 and DX10 BC1/BC3 containers hold the same blocks as
//! compressed Odyssey TPC textures. This module retains block and mip order.
//! Keep TPC texture metadata such as TXI and alpha-test values separately.

use std::fmt;

use crate::tpc::PixelFormat;

const HEADER_LEN: usize = 128;
const DX10_HEADER_LEN: usize = 20;
const DDS_DIMENSION_TEXTURE2D: u32 = 3;
const DXGI_BC1_UNORM: u32 = 71;
const DXGI_BC1_UNORM_SRGB: u32 = 72;
const DXGI_BC3_UNORM: u32 = 77;
const DXGI_BC3_UNORM_SRGB: u32 = 78;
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

/// The DirectX alpha interpretation of a DX10 DDS surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum AlphaMode {
    Unknown = 0,
    Straight = 1,
    Premultiplied = 2,
    Opaque = 3,
    Custom = 4,
}

/// Color encoding and alpha interpretation carried by a DX10 header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dx10 {
    pub srgb: bool,
    pub alpha_mode: AlphaMode,
}

/// A borrowed view of one DDS surface and its mip levels.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Texture<'a> {
    pub width: u16,
    pub height: u16,
    pub format: PixelFormat,
    pub levels: Vec<&'a [u8]>,
    pub dx10: Option<Dx10>,
}

impl<'a> Texture<'a> {
    /// Read one legacy or DX10 2D BC1/BC3 surface in the Odyssey dimension range.
    ///
    /// A zero mip count represents a single level. The payload must match the
    /// declared mip chain exactly.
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

        let (format, dx10) = match &header[84..88] {
            b"DXT1" => (PixelFormat::Bc1, None),
            b"DXT5" => (PixelFormat::Bc3, None),
            b"DX10" => {
                let (format, metadata, remainder) = read_dx10(payload)?;
                payload = remainder;
                (format, Some(metadata))
            }
            _ => return Err(DdsError("expected a BC1 or BC3 DDS")),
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
            dx10,
        })
    }

    /// Write the existing mip payloads and retain DX10 metadata when present.
    pub fn to_bytes(&self) -> Result<Vec<u8>, DdsError> {
        encode_surface(
            self.width,
            self.height,
            self.format,
            &self.levels,
            self.dx10,
        )
    }
}

fn read_dx10(payload: &[u8]) -> Result<(PixelFormat, Dx10, &[u8]), DdsError> {
    if payload.len() < DX10_HEADER_LEN {
        return Err(DdsError("truncated DDS DX10 header"));
    }
    let (header, pixels) = payload.split_at(DX10_HEADER_LEN);
    let word = |offset: usize| u32::from_le_bytes(header[offset..offset + 4].try_into().unwrap());
    if word(4) != DDS_DIMENSION_TEXTURE2D || word(8) != 0 || word(12) != 1 {
        return Err(DdsError("DDS DX10 input must be a single 2D texture"));
    }
    let (format, srgb) = match word(0) {
        DXGI_BC1_UNORM => (PixelFormat::Bc1, false),
        DXGI_BC1_UNORM_SRGB => (PixelFormat::Bc1, true),
        DXGI_BC3_UNORM => (PixelFormat::Bc3, false),
        DXGI_BC3_UNORM_SRGB => (PixelFormat::Bc3, true),
        _ => return Err(DdsError("DDS DX10 input requires BC1 or BC3 UNORM")),
    };
    let alpha_mode = match word(16) {
        0 => AlphaMode::Unknown,
        1 => AlphaMode::Straight,
        2 => AlphaMode::Premultiplied,
        3 => AlphaMode::Opaque,
        4 => AlphaMode::Custom,
        _ => return Err(DdsError("unsupported DDS DX10 alpha flags")),
    };
    Ok((format, Dx10 { srgb, alpha_mode }, pixels))
}

/// Wrap compressed levels in a canonical legacy DDS header without recompressing.
pub fn encode(
    width: u16,
    height: u16,
    format: PixelFormat,
    levels: &[impl AsRef<[u8]>],
) -> Result<Vec<u8>, DdsError> {
    encode_surface(width, height, format, levels, None)
}

/// Wrap compressed levels in a DX10 DDS header without changing their bytes.
pub fn encode_dx10(
    width: u16,
    height: u16,
    format: PixelFormat,
    levels: &[impl AsRef<[u8]>],
    metadata: Dx10,
) -> Result<Vec<u8>, DdsError> {
    encode_surface(width, height, format, levels, Some(metadata))
}

fn encode_surface(
    width: u16,
    height: u16,
    format: PixelFormat,
    levels: &[impl AsRef<[u8]>],
    dx10: Option<Dx10>,
) -> Result<Vec<u8>, DdsError> {
    let (fourcc, format_id) = match (format, dx10) {
        (PixelFormat::Bc1, None) => (b"DXT1", None),
        (PixelFormat::Bc3, None) => (b"DXT5", None),
        (PixelFormat::Bc1, Some(metadata)) => (
            b"DX10",
            Some(if metadata.srgb {
                DXGI_BC1_UNORM_SRGB
            } else {
                DXGI_BC1_UNORM
            }),
        ),
        (PixelFormat::Bc3, Some(metadata)) => (
            b"DX10",
            Some(if metadata.srgb {
                DXGI_BC3_UNORM_SRGB
            } else {
                DXGI_BC3_UNORM
            }),
        ),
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
    if let (Some(format_id), Some(dx10)) = (format_id, dx10) {
        for word in [
            format_id,
            DDS_DIMENSION_TEXTURE2D,
            0,
            1,
            dx10.alpha_mode as u32,
        ] {
            result.extend_from_slice(&word.to_le_bytes());
        }
    }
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
    fn dx10_preserves_surface_metadata_and_borrowed_mips() {
        for (format, sizes, ids) in [
            (PixelFormat::Bc1, [16, 8, 8], [71u32, 72]),
            (PixelFormat::Bc3, [32, 16, 16], [77u32, 78]),
        ] {
            let levels = sizes.map(|size| vec![size as u8; size]);
            for srgb in [false, true] {
                let metadata = Dx10 {
                    srgb,
                    alpha_mode: AlphaMode::Straight,
                };
                let wire = encode_dx10(5, 3, format, &levels, metadata).unwrap();
                assert_eq!(&wire[84..88], b"DX10");
                assert_eq!(&wire[128..132], &ids[usize::from(srgb)].to_le_bytes());
                assert_eq!(&wire[148..], levels.concat());
                let parsed = Texture::parse(&wire).unwrap();
                assert_eq!((parsed.width, parsed.height, parsed.format), (5, 3, format));
                assert_eq!(parsed.dx10, Some(metadata));
                assert_eq!(parsed.to_bytes().unwrap(), wire);
            }
        }
    }

    #[test]
    fn dx10_rejects_unsupported_surface_layouts() {
        let valid = encode_dx10(
            4,
            4,
            PixelFormat::Bc1,
            &[[0; 8]],
            Dx10 {
                srgb: false,
                alpha_mode: AlphaMode::Unknown,
            },
        )
        .unwrap();
        assert!(Texture::parse(&valid[..147]).is_err());
        for (offset, value) in [(128, 70u32), (132, 4), (136, 4), (140, 2), (144, 5)] {
            let mut wire = valid.clone();
            wire[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            assert!(Texture::parse(&wire).is_err());
        }
    }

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
