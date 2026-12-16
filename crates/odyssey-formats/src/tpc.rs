//! Single-layer Odyssey TPC textures with native mip data and embedded TXI.
//! Mip levels are ordered from largest to smallest. The codec preserves their
//! bytes and does not change the channel order, orientation, or compression.

use std::fmt;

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
        let width = usize::from(width);
        let height = usize::from(height);
        let (columns, rows, stride) = match self {
            Self::Gray => (width, height, 1),
            Self::Rgb => (width, height, 3),
            Self::Rgba => (width, height, 4),
            Self::Bc1 => (width.div_ceil(4), height.div_ceil(4), 8),
            Self::Bc3 => (width.div_ceil(4), height.div_ceil(4), 16),
        };
        columns
            .checked_mul(rows)
            .and_then(|pixels| pixels.checked_mul(stride))
            .ok_or(TpcError("mip level size exceeds addressable memory"))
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

    /// Read a 2D texture. Cubemap encodings and animated frame layouts are unsupported.
    pub fn parse(bytes: &[u8]) -> Result<Self, TpcError> {
        if bytes.len() < HEADER_SIZE {
            return Err(TpcError("truncated TPC header"));
        }
        let (header, mut payload) = bytes.split_at(HEADER_SIZE);
        let compressed_len = u32::from_le_bytes(header[..4].try_into().unwrap());
        let mut texture = Self {
            width: u16::from_le_bytes(header[8..10].try_into().unwrap()),
            height: u16::from_le_bytes(header[10..12].try_into().unwrap()),
            format: PixelFormat::from_header(header[12], compressed_len)?,
            alpha_test: f32::from_le_bytes(header[4..8].try_into().unwrap()),
            levels: Vec::new(),
            txi: Vec::new(),
            reserved: header[14..].try_into().unwrap(),
        };

        let sizes = texture.level_sizes(usize::from(header[13]))?;
        if texture.format.is_compressed() && u32::try_from(sizes[0]) != Ok(compressed_len) {
            return Err(TpcError(
                "compressed base level size does not match TPC header",
            ));
        }
        for size in sizes {
            if payload.len() < size {
                return Err(TpcError("truncated TPC mip data"));
            }
            let (level, rest) = payload.split_at(size);
            texture.levels.push(level.to_vec());
            payload = rest;
        }
        validate_txi(payload)?;
        texture.txi = payload.to_vec();
        Ok(texture)
    }

    /// Encode the texture after validating its level sizes and TXI layout.
    pub fn to_bytes(&self) -> Result<Vec<u8>, TpcError> {
        let sizes = self.level_sizes(self.levels.len())?;
        validate_txi(&self.txi)?;
        if self.levels.iter().map(Vec::len).ne(sizes.iter().copied()) {
            return Err(TpcError("TPC mip data size does not match its dimensions"));
        }
        let compressed_len = if self.format.is_compressed() {
            u32::try_from(sizes[0]).map_err(|_| TpcError("compressed base level is too large"))?
        } else {
            0
        };

        let mut bytes = Vec::new();
        bytes.extend_from_slice(&compressed_len.to_le_bytes());
        bytes.extend_from_slice(&self.alpha_test.to_le_bytes());
        bytes.extend_from_slice(&self.width.to_le_bytes());
        bytes.extend_from_slice(&self.height.to_le_bytes());
        bytes.push(self.format.encoding());
        bytes.push(self.levels.len() as u8);
        bytes.extend_from_slice(&self.reserved);
        for level in &self.levels {
            bytes.extend_from_slice(level);
        }
        bytes.extend_from_slice(&self.txi);
        Ok(bytes)
    }

    fn level_sizes(&self, count: usize) -> Result<Vec<usize>, TpcError> {
        if self.width == 0 || self.height == 0 || !self.alpha_test.is_finite() {
            return Err(TpcError("invalid TPC dimensions or alpha value"));
        }
        // PC readers infer a cubemap from this integer aspect ratio.
        if self.height / self.width == 6 {
            return Err(TpcError("TPC cubemap layouts are unsupported"));
        }
        let max_count = u16::BITS - self.width.max(self.height).leading_zeros();
        if count == 0 || count > max_count as usize {
            return Err(TpcError("TPC mip count is outside the texture's mip chain"));
        }
        (0..count)
            .map(|level| {
                self.format
                    .level_size((self.width >> level).max(1), (self.height >> level).max(1))
            })
            .collect()
    }
}

fn validate_txi(bytes: &[u8]) -> Result<(), TpcError> {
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
            return Err(TpcError("animated TPC frame layouts are unsupported"));
        }
    }
    Ok(())
}
