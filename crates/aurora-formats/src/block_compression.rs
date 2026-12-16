//! Wire sizes for the block compression formats shared by Aurora and Odyssey.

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
}
