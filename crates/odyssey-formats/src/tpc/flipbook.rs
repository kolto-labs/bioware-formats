use aurora_formats::txi::TxiFile;

use super::{
    decode_mip, level_sizes, read_chain, txi_text, validate_2d_shape, DecodedMip, Header,
    PixelFormat, TpcError, RESERVED_SIZE,
};

/// The grid and playback rate from a TPC flipbook's embedded TXI.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameGrid {
    pub columns: u16,
    pub rows: u16,
    pub frames_per_second: f32,
    /// The rate came from the legacy TXI spelling `fp`.
    pub uses_legacy_rate: bool,
}

impl FrameGrid {
    fn parse(txi: &[u8], allow_legacy_rate: bool) -> Result<Self, TpcError> {
        let doc =
            TxiFile::parse(txi_text(txi)?).map_err(|_| TpcError("invalid TPC flipbook TXI"))?;
        if !doc
            .scalar("proceduretype")
            .is_some_and(|value| value.eq_ignore_ascii_case("cycle"))
        {
            return Err(TpcError("TPC flipbook requires proceduretype cycle"));
        }
        let dimension = |name| {
            doc.scalar(name)
                .and_then(|value| value.parse::<u16>().ok())
                .filter(|&value| value > 0)
                .ok_or(TpcError("TPC flipbook grid dimensions must be positive"))
        };
        let canonical_rate = doc.scalar("fps");
        let legacy_rate = if allow_legacy_rate && canonical_rate.is_none() {
            doc.scalar("fp")
        } else {
            None
        };
        Ok(Self {
            columns: dimension("numx")?,
            rows: dimension("numy")?,
            frames_per_second: canonical_rate
                .or(legacy_rate)
                .and_then(|value| value.parse::<f32>().ok())
                .filter(|&value| value.is_finite() && value > 0.0)
                .ok_or(TpcError(
                    "TPC flipbook frame rate must be finite and positive",
                ))?,
            uses_legacy_rate: legacy_rate.is_some(),
        })
    }

    fn frame_count(self) -> usize {
        usize::from(self.columns) * usize::from(self.rows)
    }
}

/// A compressed Odyssey flipbook with frame-major BC1 or BC3 mip chains.
///
/// The native header stores the sheet dimensions and total compressed size.
/// Individual frame dimensions and playback rate are derived from the TXI.
#[derive(Debug, Clone, PartialEq)]
pub struct Flipbook {
    pub frame_width: u16,
    pub frame_height: u16,
    pub format: PixelFormat,
    pub alpha_test: f32,
    pub frames: Vec<Vec<Vec<u8>>>,
    pub txi: Vec<u8>,
    reserved: [u8; RESERVED_SIZE],
    allow_legacy_rate: bool,
}

impl Flipbook {
    /// Create a flipbook from native frame mip chains and a cycle TXI.
    pub fn new(
        frame_width: u16,
        frame_height: u16,
        format: PixelFormat,
        frames: Vec<Vec<Vec<u8>>>,
        txi: Vec<u8>,
    ) -> Self {
        Self {
            frame_width,
            frame_height,
            format,
            alpha_test: 1.0,
            frames,
            txi,
            reserved: [0; RESERVED_SIZE],
            allow_legacy_rate: false,
        }
    }

    /// Read a native compressed flipbook without changing its block order.
    pub fn parse(bytes: &[u8]) -> Result<Self, TpcError> {
        Self::parse_with_rate_policy(bytes, false)
    }

    /// Also read a stock KotOR II variant that spells the rate as `fp`.
    /// The original TXI stays intact when the flipbook is written.
    pub fn parse_compatible(bytes: &[u8]) -> Result<Self, TpcError> {
        Self::parse_with_rate_policy(bytes, true)
    }

    fn parse_with_rate_policy(bytes: &[u8], allow_legacy_rate: bool) -> Result<Self, TpcError> {
        let (header, compressed_len, payload) = Header::read(bytes)?;
        if !header.format.is_compressed() || header.mip_count != 1 {
            return Err(TpcError("expected a native compressed TPC flipbook header"));
        }
        validate_2d_shape(header.width, header.height)?;
        let data_len = usize::try_from(compressed_len)
            .map_err(|_| TpcError("TPC flipbook payload is too large"))?;
        if payload.len() < data_len {
            return Err(TpcError("truncated TPC flipbook payload"));
        }
        let (mut frames_wire, txi) = payload.split_at(data_len);
        let grid = FrameGrid::parse(txi, allow_legacy_rate)?;
        if header.width % grid.columns != 0 || header.height % grid.rows != 0 {
            return Err(TpcError(
                "TPC flipbook grid does not divide its sheet dimensions",
            ));
        }
        let (frame_width, frame_height) = (header.width / grid.columns, header.height / grid.rows);
        let sizes = frame_sizes(header.format, frame_width, frame_height)?;
        if packed_size(&sizes, grid.frame_count())? != compressed_len {
            return Err(TpcError(
                "TPC flipbook payload size does not match its frame mip chains",
            ));
        }
        let mut frames = Vec::with_capacity(grid.frame_count());
        for _ in 0..grid.frame_count() {
            let (frame, rest) = read_chain(frames_wire, &sizes)?;
            frames.push(frame);
            frames_wire = rest;
        }
        Ok(Self {
            frame_width,
            frame_height,
            format: header.format,
            alpha_test: header.alpha_test,
            frames,
            txi: txi.to_vec(),
            reserved: header.reserved,
            allow_legacy_rate: grid.uses_legacy_rate,
        })
    }

    /// Return the native mip count for a frame of the given dimensions.
    ///
    /// Odyssey frame chains stop once either shrinking axis reaches zero.
    /// A zero dimension yields a count of zero.
    pub fn frame_mip_count(width: u16, height: u16) -> usize {
        (u16::BITS - width.min(height).leading_zeros()) as usize
    }

    /// Read the playback settings from the current TXI.
    pub fn grid(&self) -> Result<FrameGrid, TpcError> {
        FrameGrid::parse(&self.txi, self.allow_legacy_rate)
    }

    /// Encode complete mip chains in native frame order.
    pub fn to_bytes(&self) -> Result<Vec<u8>, TpcError> {
        let grid = self.grid()?;
        if self.frames.len() != grid.frame_count() {
            return Err(TpcError("TPC flipbook frame count does not match its grid"));
        }
        let dimension = |frame: u16, count| {
            frame
                .checked_mul(count)
                .ok_or(TpcError("TPC flipbook sheet dimensions are too large"))
        };
        let header = Header {
            width: dimension(self.frame_width, grid.columns)?,
            height: dimension(self.frame_height, grid.rows)?,
            format: self.format,
            alpha_test: self.alpha_test,
            mip_count: 1,
            reserved: self.reserved,
        };
        header.validate()?;
        validate_2d_shape(header.width, header.height)?;
        let sizes = frame_sizes(self.format, self.frame_width, self.frame_height)?;
        header.write_payload(
            packed_size(&sizes, self.frames.len())?,
            &self.frames,
            &sizes,
            &self.txi,
        )
    }

    /// Decode one mip of a frame in native file and row order.
    pub fn decode_frame_mip(&self, frame: usize, level: usize) -> Result<DecodedMip<'_>, TpcError> {
        let chain = self
            .frames
            .get(frame)
            .ok_or(TpcError("TPC flipbook frame does not exist"))?;
        decode_mip(
            chain,
            level,
            self.format,
            self.frame_width,
            self.frame_height,
        )
    }
}

fn frame_sizes(format: PixelFormat, width: u16, height: u16) -> Result<Vec<usize>, TpcError> {
    if !format.is_compressed() {
        return Err(TpcError("TPC flipbooks require BC1 or BC3"));
    }
    level_sizes(
        format,
        width,
        height,
        Flipbook::frame_mip_count(width, height),
    )
}

fn packed_size(sizes: &[usize], count: usize) -> Result<u32, TpcError> {
    sizes
        .iter()
        .map(|&size| size as u64)
        .sum::<u64>()
        .checked_mul(count as u64)
        .and_then(|size| u32::try_from(size).ok())
        .ok_or(TpcError("TPC flipbook payload is too large"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_frame_rate_requires_compatible_read() {
        let original = Flipbook::new(
            4,
            4,
            PixelFormat::Bc1,
            vec![vec![vec![0; 8]; 3]],
            b"proceduretype cycle\r\nnumx 1\r\nnumy 1\r\nfps 16".to_vec(),
        )
        .to_bytes()
        .unwrap();
        let mut legacy = original.clone();
        legacy.remove(legacy.len() - 4);
        assert!(Flipbook::parse(&legacy).is_err());
        let recovered = Flipbook::parse_compatible(&legacy).unwrap();
        assert!(recovered.grid().unwrap().uses_legacy_rate);
        assert_eq!(recovered.grid().unwrap().frames_per_second, 16.0);
        assert_eq!(recovered.to_bytes().unwrap(), legacy);

        let mut invalid = legacy;
        invalid.extend_from_slice(b"\r\nfps 0");
        assert!(Flipbook::parse_compatible(&invalid).is_err());
    }

    #[test]
    fn compressed_flipbook_uses_all_frame_mips_and_preserves_txi() {
        let red = vec![0, 0xf8, 0, 0, 0, 0, 0, 0];
        let green = vec![0xe0, 0x07, 0, 0, 0, 0, 0, 0];
        let mut flipbook = Flipbook::new(
            4,
            2,
            PixelFormat::Bc1,
            vec![vec![red.clone(), red], vec![green.clone(), green]],
            b"numx 2\r\nnumy 1\r\nproceduretype cycle\r\nfps 2.5\r\n\0".to_vec(),
        );
        let mut wire = flipbook.to_bytes().unwrap();
        wire[31] = 0x76;
        assert_eq!(&wire[..4], &32u32.to_le_bytes());
        assert_eq!(&wire[8..14], &[8, 0, 2, 0, 2, 1]);
        let read = Flipbook::parse(&wire).unwrap();
        assert_eq!(read.grid().unwrap().frames_per_second, 2.5);
        assert_eq!(read.to_bytes().unwrap(), wire);
        assert_eq!(
            &read.decode_frame_mip(1, 1).unwrap().pixels[..4],
            &[0, 255, 0, 255]
        );
        assert!(Flipbook::parse(&wire[..128 + 31]).is_err());
        flipbook.frames[0].pop();
        assert!(flipbook.to_bytes().is_err());
    }
}
