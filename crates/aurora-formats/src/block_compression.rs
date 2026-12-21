//! BC1 and BC3 blocks shared by Aurora and Odyssey.

/// S3TC block formats used in native BioWare DDS and Odyssey TPC textures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockCompression {
    Bc1,
    Bc3,
}

impl BlockCompression {
    /// Stored size of a level, including the blocks along partial edges.
    /// Returns `None` for empty dimensions or sizes the host cannot address.
    pub fn level_size(self, width: u32, height: u32) -> Option<usize> {
        if width == 0 || height == 0 {
            return None;
        }
        let bytes_per_block = match self {
            Self::Bc1 => 8,
            Self::Bc3 => 16,
        };
        usize::try_from(width.div_ceil(4))
            .ok()?
            .checked_mul(usize::try_from(height.div_ceil(4)).ok()?)?
            .checked_mul(bytes_per_block)
    }

    /// Encode tightly packed, row-major RGBA into native BC1 or BC3 blocks.
    /// Partial edge blocks repeat the closest image texel. BC1 treats alpha
    /// below 128 as transparent. BC3 fits an eight-entry alpha palette.
    pub fn encode_rgba(self, rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, BlockError> {
        let size = self
            .level_size(width, height)
            .ok_or(BlockError("invalid BC dimensions"))?;
        let (width, height, rgba_size) = rgba_dimensions(width, height)?;
        if rgba.len() != rgba_size {
            return Err(BlockError("RGBA input size does not match its dimensions"));
        }
        let mut blocks = allocate(size)?;
        for y in (0..height).step_by(4) {
            for x in (0..width).step_by(4) {
                let texels = std::array::from_fn(|index| {
                    let sx = (x + index % 4).min(width - 1);
                    let sy = (y + index / 4).min(height - 1);
                    let offset = (sy * width + sx) * 4;
                    rgba[offset..offset + 4].try_into().unwrap()
                });
                if self == Self::Bc3 {
                    blocks.extend_from_slice(&encode_alpha(&texels));
                }
                let cutout = self == Self::Bc1 && texels.iter().any(|p| p[3] < 128);
                blocks.extend_from_slice(&encode_color(&texels, cutout));
            }
        }
        Ok(blocks)
    }

    /// Decode complete native blocks to tightly packed RGBA in the stored row order.
    pub fn decode_rgba(
        self,
        blocks: &[u8],
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, BlockError> {
        if self.level_size(width, height) != Some(blocks.len()) {
            return Err(BlockError("BC input size does not match its dimensions"));
        }
        let (width, height, rgba_size) = rgba_dimensions(width, height)?;
        let mut pixels = allocate(rgba_size)?;
        pixels.resize(rgba_size, 0);
        let columns = width.div_ceil(4);
        let alpha_bytes = if self == Self::Bc3 { 8 } else { 0 };
        for (index, block) in blocks.chunks_exact(8 + alpha_bytes).enumerate() {
            let color = &block[alpha_bytes..];
            let c0 = u16::from_le_bytes(color[..2].try_into().unwrap());
            let c1 = u16::from_le_bytes(color[2..4].try_into().unwrap());
            let colors = color_palette(c0, c1, self == Self::Bc3 || c0 > c1);
            let color_indices = u32::from_le_bytes(color[4..].try_into().unwrap());
            let mut alpha_indices = [0; 8];
            let mut alpha = [255; 8];
            if self == Self::Bc3 {
                alpha = alpha_palette(block[0], block[1]);
                alpha_indices[..6].copy_from_slice(&block[2..8]);
            }
            let alpha_indices = u64::from_le_bytes(alpha_indices);
            let (x, y) = (4 * (index % columns), 4 * (index / columns));
            for row in 0..(height - y).min(4) {
                for col in 0..(width - x).min(4) {
                    let i = 4 * row + col;
                    let mut pixel = colors[((color_indices >> (2 * i)) & 3) as usize];
                    if self == Self::Bc3 {
                        pixel[3] = alpha[((alpha_indices >> (3 * i)) & 7) as usize];
                    }
                    let offset = 4 * ((y + row) * width + x + col);
                    pixels[offset..offset + 4].copy_from_slice(&pixel);
                }
            }
        }
        Ok(pixels)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockError(pub &'static str);

impl std::fmt::Display for BlockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for BlockError {}

fn rgba_dimensions(width: u32, height: u32) -> Result<(usize, usize, usize), BlockError> {
    let error = BlockError("RGBA image size exceeds addressable memory");
    let width = usize::try_from(width).map_err(|_| error)?;
    let height = usize::try_from(height).map_err(|_| error)?;
    let size = width
        .checked_mul(height)
        .and_then(|count| count.checked_mul(4))
        .ok_or(error)?;
    Ok((width, height, size))
}

fn allocate(size: usize) -> Result<Vec<u8>, BlockError> {
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(size)
        .map_err(|_| BlockError("could not allocate BC output"))?;
    Ok(bytes)
}

fn encode_color(texels: &[[u8; 4]; 16], cutout: bool) -> [u8; 8] {
    let visible = |pixel: &[u8; 4]| !cutout || pixel[3] >= 128;
    let Some(first) = texels.iter().find(|pixel| visible(pixel)) else {
        return [0, 0, 0, 0, 255, 255, 255, 255];
    };
    let mut endpoints = (pack_rgb565(*first), pack_rgb565(*first));
    let mut farthest = 0;
    for (i, a) in texels
        .iter()
        .enumerate()
        .filter(|(_, pixel)| visible(pixel))
    {
        for b in texels[..i].iter().filter(|pixel| visible(pixel)) {
            let distance = rgb_distance(*a, *b);
            if distance > farthest {
                farthest = distance;
                endpoints = (pack_rgb565(*a), pack_rgb565(*b));
            }
        }
    }
    let (low, high) = (endpoints.0.min(endpoints.1), endpoints.0.max(endpoints.1));
    let (c0, c1) = if cutout { (low, high) } else { (high, low) };
    let colors = color_palette(c0, c1, !cutout);
    let mut selectors = 0u32;
    for (i, pixel) in texels.iter().enumerate() {
        let selector = if visible(pixel) {
            let count = if cutout { 3 } else { 4 };
            (0..count)
                .min_by_key(|&candidate| rgb_distance(*pixel, colors[candidate]))
                .unwrap()
        } else {
            3
        };
        selectors |= (selector as u32) << (2 * i);
    }
    let mut block = [0; 8];
    block[..2].copy_from_slice(&c0.to_le_bytes());
    block[2..4].copy_from_slice(&c1.to_le_bytes());
    block[4..].copy_from_slice(&selectors.to_le_bytes());
    block
}

fn encode_alpha(texels: &[[u8; 4]; 16]) -> [u8; 8] {
    let alphas = texels.map(|pixel| pixel[3]);
    let min = *alphas.iter().min().unwrap();
    let max = *alphas.iter().max().unwrap();
    let intermediate = || {
        alphas
            .iter()
            .copied()
            .filter(|&alpha| alpha != 0 && alpha != 255)
    };
    let inner_min = intermediate().min().unwrap_or(0);
    let inner_max = intermediate().max().unwrap_or(0);
    // Full-range ramps can exactly reproduce colors from another standard
    // ramp even when this block contains only a subset of its entries.
    [(max, min), (inner_min, inner_max), (255, 0), (0, 255)]
        .map(|(a0, a1)| fit_alpha(a0, a1, &alphas))
        .into_iter()
        .min_by_key(|&(error, _)| error)
        .unwrap()
        .1
}

fn fit_alpha(a0: u8, a1: u8, alphas: &[u8; 16]) -> (u32, [u8; 8]) {
    let ramp = alpha_palette(a0, a1);
    let (mut error, mut selectors) = (0, 0u64);
    for (i, &alpha) in alphas.iter().enumerate() {
        let (selector, distance) = ramp
            .iter()
            .enumerate()
            .map(|(selector, &value)| (selector, alpha.abs_diff(value)))
            .min_by_key(|&(_, distance)| distance)
            .unwrap();
        error += u32::from(distance).pow(2);
        selectors |= (selector as u64) << (3 * i);
    }
    let mut block = [a0, a1, 0, 0, 0, 0, 0, 0];
    block[2..].copy_from_slice(&selectors.to_le_bytes()[..6]);
    (error, block)
}

fn rgb_distance(a: [u8; 4], b: [u8; 4]) -> u32 {
    (0..3)
        .map(|channel| u32::from(a[channel].abs_diff(b[channel])).pow(2))
        .sum()
}

fn pack_rgb565(pixel: [u8; 4]) -> u16 {
    let r = (u16::from(pixel[0]) * 31 + 127) / 255;
    let g = (u16::from(pixel[1]) * 63 + 127) / 255;
    let b = (u16::from(pixel[2]) * 31 + 127) / 255;
    (r << 11) | (g << 5) | b
}

fn color_palette(c0: u16, c1: u16, four_colors: bool) -> [[u8; 4]; 4] {
    let a = expand_rgb565(c0);
    let b = expand_rgb565(c1);
    if four_colors {
        [a, b, blend(a, b, 1, 3), blend(a, b, 2, 3)]
    } else {
        [a, b, blend(a, b, 1, 2), [0; 4]]
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bc1_encodes_partial_blocks_and_binary_transparency() {
        let pixels: Vec<_> = [[255, 0, 0, 255], [0, 0, 0, 0], [0, 0, 255, 255]]
            .into_iter()
            .cycle()
            .take(15)
            .flatten()
            .collect();
        let blocks = BlockCompression::Bc1.encode_rgba(&pixels, 5, 3).unwrap();
        assert_eq!(blocks.len(), 16);
        assert_eq!(
            BlockCompression::Bc1.decode_rgba(&blocks, 5, 3).unwrap(),
            pixels
        );
        assert!(BlockCompression::Bc1
            .decode_rgba(&blocks[..8], 5, 3)
            .is_err());
        assert!(BlockCompression::Bc1.encode_rgba(&pixels, 0, 3).is_err());
        assert!(BlockCompression::Bc1.encode_rgba(&pixels, 3, 3).is_err());
    }

    #[test]
    fn bc3_selects_a_full_alpha_ramp_even_when_a_block_omits_endpoints() {
        let pixels: Vec<_> = [218, 182, 145, 109, 72, 36]
            .into_iter()
            .cycle()
            .take(16)
            .flat_map(|alpha| [255, 0, 0, alpha])
            .collect();
        let blocks = BlockCompression::Bc3.encode_rgba(&pixels, 4, 4).unwrap();
        assert_eq!(&blocks[..2], &[255, 0]);
        assert_eq!(
            BlockCompression::Bc3.decode_rgba(&blocks, 4, 4).unwrap(),
            pixels
        );
    }
}
