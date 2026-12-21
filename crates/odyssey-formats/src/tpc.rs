//! Odyssey 2D and cubemap textures with native mip data and embedded TXI.
//! Mip levels are ordered from largest to smallest. The codec preserves their
//! bytes and does not change the channel order, orientation, or compression.

use std::{borrow::Cow, fmt};

use aurora_formats::block_compression::BlockCompression;

mod flipbook;
pub use flipbook::{Flipbook, FrameGrid};

const HEADER_SIZE: usize = 128;
const RESERVED_SIZE: usize = HEADER_SIZE - 14;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Gray,
    Rgb,
    Rgba,
    Bc1,
    Bc3,
}

impl PixelFormat {
    fn from_header(encoding: u8, compressed_len: u32) -> Result<Self, TpcError> {
        match (encoding, compressed_len == 0) {
            (1, true) => Ok(Self::Gray),
            (2, true) => Ok(Self::Rgb),
            (4, true) => Ok(Self::Rgba),
            (2, false) => Ok(Self::Bc1),
            (4, false) => Ok(Self::Bc3),
            _ => Err(TpcError("unsupported TPC encoding")),
        }
    }

    fn encoding(self) -> u8 {
        match self {
            Self::Gray => 1,
            Self::Rgb | Self::Bc1 => 2,
            Self::Rgba | Self::Bc3 => 4,
        }
    }

    fn is_compressed(self) -> bool {
        matches!(self, Self::Bc1 | Self::Bc3)
    }

    /// Number of bytes for one level, including partial compression blocks.
    pub fn level_size(self, width: u16, height: u16) -> Result<usize, TpcError> {
        if width == 0 || height == 0 {
            return Err(TpcError("texture dimensions must be positive"));
        }
        let uncompressed_size = |bytes_per_pixel| {
            usize::from(width)
                .checked_mul(usize::from(height))?
                .checked_mul(bytes_per_pixel)
        };
        let size = match self {
            Self::Bc1 => BlockCompression::Bc1.level_size(width.into(), height.into()),
            Self::Bc3 => BlockCompression::Bc3.level_size(width.into(), height.into()),
            Self::Gray => uncompressed_size(1),
            Self::Rgb => uncompressed_size(3),
            Self::Rgba => uncompressed_size(4),
        };
        size.ok_or(TpcError("mip level size exceeds addressable memory"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TpcError(pub &'static str);

impl fmt::Display for TpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for TpcError {}

/// One mip in native row order, with compressed pixels expanded to RGBA.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DecodedMip<'a> {
    pub width: u16,
    pub height: u16,
    pub format: PixelFormat,
    pub pixels: Cow<'a, [u8]>,
}

/// A texture with one 2D image and zero or more lower-resolution levels.
///
/// The TXI field holds the original trailing bytes, including any final NUL.
///
/// ```
/// use odyssey_formats::tpc::{PixelFormat, Texture};
///
/// let mut texture = Texture::new(2, 2, PixelFormat::Rgb, [255, 96, 64].repeat(4));
/// texture.levels.push(vec![255, 96, 64]);
/// let bytes = texture.to_bytes()?;
/// assert_eq!(Texture::parse(&bytes)?, texture);
/// # Ok::<(), odyssey_formats::tpc::TpcError>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Texture {
    pub width: u16,
    pub height: u16,
    pub format: PixelFormat,
    pub alpha_test: f32,
    pub levels: Vec<Vec<u8>>,
    pub txi: Vec<u8>,
    reserved: [u8; RESERVED_SIZE],
}

impl Texture {
    /// Create a texture with an authored full-resolution level.
    pub fn new(width: u16, height: u16, format: PixelFormat, pixels: Vec<u8>) -> Self {
        Self {
            width,
            height,
            format,
            alpha_test: 1.0,
            levels: vec![pixels],
            txi: Vec::new(),
            reserved: [0; RESERVED_SIZE],
        }
    }

    /// Read a single 2D texture. Use [Cubemap::parse] for six-face textures.
    pub fn parse(bytes: &[u8]) -> Result<Self, TpcError> {
        let (header, compressed_len, payload) = Header::read(bytes)?;
        validate_2d_shape(header.width, header.height)?;
        let sizes = level_sizes(header.format, header.width, header.height, header.mip_count)?;
        header.check_compressed_len(compressed_len, sizes[0])?;
        let (levels, txi) = read_chain(payload, &sizes)?;
        validate_txi(txi)?;
        Ok(Self {
            width: header.width,
            height: header.height,
            format: header.format,
            alpha_test: header.alpha_test,
            levels,
            txi: txi.to_vec(),
            reserved: header.reserved,
        })
    }

    /// Encode the texture after validating its level sizes and TXI layout.
    pub fn to_bytes(&self) -> Result<Vec<u8>, TpcError> {
        validate_2d_shape(self.width, self.height)?;
        let header = Header {
            width: self.width,
            height: self.height,
            format: self.format,
            alpha_test: self.alpha_test,
            mip_count: self.levels.len(),
            reserved: self.reserved,
        };
        header.encode(self.height, std::slice::from_ref(&self.levels), &self.txi)
    }

    /// Decode a selected mip without mutating its stored data or flipping its rows.
    pub fn decode_mip(&self, level: usize) -> Result<DecodedMip<'_>, TpcError> {
        decode_mip(&self.levels, level, self.format, self.width, self.height)
    }
}

/// Six square faces stored in native Odyssey order, each with its own mip chain.
///
/// Face indices refer to the order in the TPC file. A renderer or image exporter
/// can transform the faces for its own coordinate convention. Serialization
/// preserves the native blocks, reserved header bytes and original TXI.
#[derive(Debug, Clone, PartialEq)]
pub struct Cubemap {
    pub side: u16,
    pub format: PixelFormat,
    pub alpha_test: f32,
    pub faces: [Vec<Vec<u8>>; 6],
    pub txi: Vec<u8>,
    reserved: [u8; RESERVED_SIZE],
}

impl Cubemap {
    /// Create an authored cubemap from six complete BC1 or BC3 mip chains.
    pub fn new(side: u16, format: PixelFormat, faces: [Vec<Vec<u8>>; 6]) -> Self {
        Self {
            side,
            format,
            alpha_test: 1.0,
            faces,
            txi: Vec::new(),
            reserved: [0; RESERVED_SIZE],
        }
    }

    /// Read face-major native blocks, without applying image orientation changes.
    pub fn parse(bytes: &[u8]) -> Result<Self, TpcError> {
        let (header, compressed_len, mut payload) = Header::read(bytes)?;
        if header.width.checked_mul(6) != Some(header.height) || !header.format.is_compressed() {
            return Err(TpcError("expected a square-face BC1 or BC3 TPC cubemap"));
        }
        let sizes = level_sizes(header.format, header.width, header.width, header.mip_count)?;
        header.check_compressed_len(compressed_len, sizes[0])?;
        let mut faces: [Vec<Vec<u8>>; 6] = Default::default();
        for face in &mut faces {
            let (levels, rest) = read_chain(payload, &sizes)?;
            *face = levels;
            payload = rest;
        }
        validate_txi(payload)?;
        Ok(Self {
            side: header.width,
            format: header.format,
            alpha_test: header.alpha_test,
            faces,
            txi: payload.to_vec(),
            reserved: header.reserved,
        })
    }

    /// Encode the six faces in native order. Every face must have the same mip count.
    pub fn to_bytes(&self) -> Result<Vec<u8>, TpcError> {
        if !self.format.is_compressed() {
            return Err(TpcError("expected a square-face BC1 or BC3 TPC cubemap"));
        }
        let height = self
            .side
            .checked_mul(6)
            .ok_or(TpcError("TPC cubemap is too tall"))?;
        let header = Header {
            width: self.side,
            height,
            format: self.format,
            alpha_test: self.alpha_test,
            mip_count: self.faces[0].len(),
            reserved: self.reserved,
        };
        header.encode(self.side, &self.faces, &self.txi)
    }

    /// Decode one mip of a native face, without rotating, swapping or flipping it.
    pub fn decode_face_mip(&self, face: usize, level: usize) -> Result<DecodedMip<'_>, TpcError> {
        let chain = self
            .faces
            .get(face)
            .ok_or(TpcError("TPC cubemap face does not exist"))?;
        decode_mip(chain, level, self.format, self.side, self.side)
    }
}

struct Header {
    width: u16,
    height: u16,
    format: PixelFormat,
    alpha_test: f32,
    mip_count: usize,
    reserved: [u8; RESERVED_SIZE],
}

impl Header {
    fn read(bytes: &[u8]) -> Result<(Self, u32, &[u8]), TpcError> {
        if bytes.len() < HEADER_SIZE {
            return Err(TpcError("truncated TPC header"));
        }
        let (header, payload) = bytes.split_at(HEADER_SIZE);
        let compressed_len = u32::from_le_bytes(header[..4].try_into().unwrap());
        let header = Self {
            width: u16::from_le_bytes(header[8..10].try_into().unwrap()),
            height: u16::from_le_bytes(header[10..12].try_into().unwrap()),
            format: PixelFormat::from_header(header[12], compressed_len)?,
            alpha_test: f32::from_le_bytes(header[4..8].try_into().unwrap()),
            mip_count: usize::from(header[13]),
            reserved: header[14..].try_into().unwrap(),
        };
        header.validate()?;
        Ok((header, compressed_len, payload))
    }

    fn validate(&self) -> Result<(), TpcError> {
        if self.width == 0 || self.height == 0 || !self.alpha_test.is_finite() {
            return Err(TpcError("invalid TPC dimensions or alpha value"));
        }
        Ok(())
    }

    fn check_compressed_len(&self, compressed_len: u32, base_size: usize) -> Result<(), TpcError> {
        if self.format.is_compressed() && u32::try_from(base_size) != Ok(compressed_len) {
            return Err(TpcError(
                "compressed base level size does not match TPC header",
            ));
        }
        Ok(())
    }

    fn encode(
        &self,
        image_height: u16,
        chains: &[Vec<Vec<u8>>],
        txi: &[u8],
    ) -> Result<Vec<u8>, TpcError> {
        self.validate()?;
        let sizes = level_sizes(self.format, self.width, image_height, self.mip_count)?;
        validate_txi(txi)?;
        let compressed_len = if self.format.is_compressed() {
            u32::try_from(sizes[0]).map_err(|_| TpcError("compressed base level is too large"))?
        } else {
            0
        };

        self.write_payload(compressed_len, chains, &sizes, txi)
    }

    fn write_payload(
        &self,
        compressed_len: u32,
        chains: &[Vec<Vec<u8>>],
        sizes: &[usize],
        txi: &[u8],
    ) -> Result<Vec<u8>, TpcError> {
        for chain in chains {
            if chain.iter().map(Vec::len).ne(sizes.iter().copied()) {
                return Err(TpcError("TPC mip data size does not match its dimensions"));
            }
        }
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&compressed_len.to_le_bytes());
        bytes.extend_from_slice(&self.alpha_test.to_le_bytes());
        bytes.extend_from_slice(&self.width.to_le_bytes());
        bytes.extend_from_slice(&self.height.to_le_bytes());
        bytes.push(self.format.encoding());
        bytes.push(self.mip_count as u8);
        bytes.extend_from_slice(&self.reserved);
        for level in chains.iter().flatten() {
            bytes.extend_from_slice(level);
        }
        bytes.extend_from_slice(txi);
        Ok(bytes)
    }
}

fn validate_2d_shape(width: u16, height: u16) -> Result<(), TpcError> {
    // PC readers infer cubemaps from this integer aspect ratio.
    if width != 0 && height / width == 6 {
        return Err(TpcError("use Cubemap for TPC cubemap layouts"));
    }
    Ok(())
}

fn level_sizes(
    format: PixelFormat,
    width: u16,
    height: u16,
    count: usize,
) -> Result<Vec<usize>, TpcError> {
    let max_count = u16::BITS - width.max(height).leading_zeros();
    if count == 0 || count > max_count as usize {
        return Err(TpcError("TPC mip count is outside the texture's mip chain"));
    }
    (0..count)
        .map(|level| format.level_size((width >> level).max(1), (height >> level).max(1)))
        .collect()
}

fn read_chain<'a>(
    mut payload: &'a [u8],
    sizes: &[usize],
) -> Result<(Vec<Vec<u8>>, &'a [u8]), TpcError> {
    let mut levels = Vec::with_capacity(sizes.len());
    for &size in sizes {
        if payload.len() < size {
            return Err(TpcError("truncated TPC mip data"));
        }
        let (level, rest) = payload.split_at(size);
        levels.push(level.to_vec());
        payload = rest;
    }
    Ok((levels, payload))
}

fn decode_mip(
    levels: &[Vec<u8>],
    level: usize,
    format: PixelFormat,
    width: u16,
    height: u16,
) -> Result<DecodedMip<'_>, TpcError> {
    let pixels = levels
        .get(level)
        .ok_or(TpcError("TPC mip level does not exist"))?;
    let max_levels = u16::BITS - width.max(height).leading_zeros();
    if level >= max_levels as usize || width == 0 || height == 0 {
        return Err(TpcError("TPC mip level is outside the texture's mip chain"));
    }
    let width = (width >> level).max(1);
    let height = (height >> level).max(1);
    if format.level_size(width, height)? != pixels.len() {
        return Err(TpcError("TPC mip data size does not match its dimensions"));
    }

    let (format, pixels) = if format.is_compressed() {
        (
            PixelFormat::Rgba,
            Cow::Owned(decode_blocks(pixels, format, width, height)?),
        )
    } else {
        (format, Cow::Borrowed(pixels.as_slice()))
    };
    Ok(DecodedMip {
        width,
        height,
        format,
        pixels,
    })
}

fn decode_blocks(
    input: &[u8],
    format: PixelFormat,
    width: u16,
    height: u16,
) -> Result<Vec<u8>, TpcError> {
    let size = PixelFormat::Rgba.level_size(width, height)?;
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(size)
        .map_err(|_| TpcError("could not allocate decoded TPC mip"))?;
    pixels.resize(size, 0);

    let (width, height) = (usize::from(width), usize::from(height));
    let columns = width.div_ceil(4);
    let alpha_bytes = if format == PixelFormat::Bc3 { 8 } else { 0 };
    for (index, block) in input.chunks_exact(8 + alpha_bytes).enumerate() {
        let color = &block[alpha_bytes..];
        let endpoint0 = u16::from_le_bytes(color[..2].try_into().unwrap());
        let endpoint1 = u16::from_le_bytes(color[2..4].try_into().unwrap());
        let rgba0 = expand_rgb565(endpoint0);
        let rgba1 = expand_rgb565(endpoint1);
        let colors = if alpha_bytes != 0 || endpoint0 > endpoint1 {
            [
                rgba0,
                rgba1,
                blend(rgba0, rgba1, 1, 3),
                blend(rgba0, rgba1, 2, 3),
            ]
        } else {
            [rgba0, rgba1, blend(rgba0, rgba1, 1, 2), [0; 4]]
        };
        let color_indices = u32::from_le_bytes(color[4..].try_into().unwrap());
        let mut alpha_indices = [0; 8];
        let mut alpha = [255; 8];
        if alpha_bytes != 0 {
            alpha = alpha_palette(block[0], block[1]);
            alpha_indices[..6].copy_from_slice(&block[2..8]);
        }
        let alpha_indices = u64::from_le_bytes(alpha_indices);
        let (x, y) = (4 * (index % columns), 4 * (index / columns));
        for row in 0..(height - y).min(4) {
            for col in 0..(width - x).min(4) {
                let i = 4 * row + col;
                let mut pixel = colors[((color_indices >> (2 * i)) & 3) as usize];
                if alpha_bytes != 0 {
                    pixel[3] = alpha[((alpha_indices >> (3 * i)) & 7) as usize];
                }
                let offset = 4 * ((y + row) * width + x + col);
                pixels[offset..offset + 4].copy_from_slice(&pixel);
            }
        }
    }
    Ok(pixels)
}

fn expand_rgb565(color: u16) -> [u8; 4] {
    let r = ((color >> 11) & 31) as u8;
    let g = ((color >> 5) & 63) as u8;
    let b = (color & 31) as u8;
    [
        (r << 3) | (r >> 2),
        (g << 2) | (g >> 4),
        (b << 3) | (b >> 2),
        255,
    ]
}

fn blend(a: [u8; 4], b: [u8; 4], weight_b: u16, divisor: u16) -> [u8; 4] {
    std::array::from_fn(|i| interpolate(a[i], b[i], weight_b, divisor))
}

fn interpolate(a: u8, b: u8, weight_b: u16, divisor: u16) -> u8 {
    ((u16::from(a) * (divisor - weight_b) + u16::from(b) * weight_b) / divisor) as u8
}

fn alpha_palette(a: u8, b: u8) -> [u8; 8] {
    let divisor = if a > b { 7 } else { 5 };
    let mut colors = [a, b, 0, 0, 0, 0, 0, 255];
    for weight_b in 1..divisor {
        colors[usize::from(weight_b + 1)] = interpolate(a, b, weight_b, divisor);
    }
    colors
}

fn txi_text(bytes: &[u8]) -> Result<&[u8], TpcError> {
    let end = bytes
        .iter()
        .rposition(|&byte| byte != 0)
        .map_or(0, |last| last + 1);
    let text = &bytes[..end];
    if text
        .iter()
        .any(|byte| !byte.is_ascii_graphic() && !byte.is_ascii_whitespace())
    {
        return Err(TpcError("TPC trailing data is not ASCII TXI"));
    }

    Ok(text)
}

fn validate_txi(bytes: &[u8]) -> Result<(), TpcError> {
    let text = txi_text(bytes)?;
    for line in text.split(|byte| matches!(byte, b'\r' | b'\n')) {
        let mut words = line
            .split(u8::is_ascii_whitespace)
            .filter(|word| !word.is_empty());
        if words
            .next()
            .is_some_and(|word| word.eq_ignore_ascii_case(b"proceduretype"))
            && words
                .next()
                .is_some_and(|word| word.eq_ignore_ascii_case(b"cycle"))
        {
            return Err(TpcError("use Flipbook for animated TPC frame layouts"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cubemap_preserves_face_mips_and_header_bytes() {
        let colors = [0xf800u16, 0x07e0, 0x001f, 0xffff, 0xffe0, 0xf81f];
        let faces = colors.map(|color| {
            let mut base = vec![0; 8];
            base[..2].copy_from_slice(&color.to_le_bytes());
            vec![base, vec![0; 8]]
        });
        let mut cube = Cubemap::new(2, PixelFormat::Bc1, faces);
        cube.txi = b"cube 1\r\n\0".to_vec();
        let mut wire = cube.to_bytes().unwrap();
        wire[31] = 0x76;

        // The header describes one compressed base face. The payload stores
        // that face's lower mip before the next face starts.
        assert_eq!(&wire[..4], &8u32.to_le_bytes());
        assert_eq!(&wire[8..14], &[2, 0, 12, 0, 2, 2]);
        for (index, color) in colors.iter().enumerate() {
            let offset = HEADER_SIZE + index * 16;
            assert_eq!(&wire[offset..offset + 2], &color.to_le_bytes());
            assert_eq!(&wire[offset + 8..offset + 16], &[0; 8]);
        }

        let readback = Cubemap::parse(&wire).unwrap();
        assert_eq!(readback.faces, cube.faces);
        assert_eq!(readback.to_bytes().unwrap(), wire);
        assert_eq!(
            &readback.decode_face_mip(1, 0).unwrap().pixels[..4],
            &[0, 255, 0, 255]
        );
        assert_eq!(readback.decode_face_mip(4, 1).unwrap().pixels.len(), 4);
        assert!(readback.decode_face_mip(6, 0).is_err());
        assert!(Texture::parse(&wire).is_err());

        assert!(Cubemap::parse(&wire[..HEADER_SIZE + 95]).is_err());
        wire[0] = 16;
        assert!(Cubemap::parse(&wire).is_err());
        cube.faces[5].pop();
        assert!(cube.to_bytes().is_err());
    }

    #[test]
    fn bc1_clips_partial_blocks_and_keeps_one_bit_alpha() {
        let mut blocks = [0; 16];
        blocks[4..8].fill(0xff);
        blocks[8..10].copy_from_slice(&0xf800u16.to_le_bytes());
        let texture = Texture::new(5, 3, PixelFormat::Bc1, blocks.to_vec());
        let mip = texture.decode_mip(0).unwrap();
        assert_eq!(
            (mip.width, mip.height, mip.format),
            (5, 3, PixelFormat::Rgba)
        );
        for row in mip.pixels.chunks_exact(20) {
            assert_eq!(&row[..16], &[0; 16]);
            assert_eq!(&row[16..], &[255, 0, 0, 255]);
        }
        assert_eq!(texture.levels[0], blocks);
    }

    #[test]
    fn bc3_uses_six_interpolated_alpha_values_and_four_colors() {
        let mut block = [0; 16];
        block[..2].copy_from_slice(&[250, 3]);
        let alpha_indices: u64 = (0..8).map(|i| i << (3 * i)).sum();
        block[2..8].copy_from_slice(&alpha_indices.to_le_bytes()[..6]);
        block[10..12].copy_from_slice(&0xf800u16.to_le_bytes());
        block[12..].fill(0xaa);

        let texture = Texture::new(4, 4, PixelFormat::Bc3, block.to_vec());
        let mip = texture.decode_mip(0).unwrap();
        assert_eq!(
            mip.pixels[..32]
                .iter()
                .skip(3)
                .step_by(4)
                .copied()
                .collect::<Vec<_>>(),
            [250, 3, 214, 179, 144, 108, 73, 38]
        );
        assert!(mip
            .pixels
            .chunks_exact(4)
            .all(|pixel| pixel[..3] == [85, 0, 0]));
    }
}
