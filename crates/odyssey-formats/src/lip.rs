//! Odyssey lip-sync tracks (`LIP V1.0`).
//!
//! The 16-byte header contains the signature, duration in seconds, and
//! keyframe count. Each five-byte keyframe contains a timestamp and a shape
//! byte. The duration, count, and timestamps are little-endian.
//!
//! The standalone parser requires the keyframe records to consume the whole
//! resource. Pass the resource slice when reading from a larger container.
//! The codec preserves every shape byte, including IDs outside PyKotor's
//! `LIPShape` enum (0 through 15).

use crate::error::{PatchError, Result};

const SIGNATURE: &[u8; 4] = b"LIP ";
const VERSION: &[u8; 4] = b"V1.0";
const HEADER_SIZE: usize = 16;
const KEYFRAME_SIZE: usize = 5;

/// A mouth shape ID. The codec preserves every byte value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape(pub u8);

/// A mouth shape at a specific time in the track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keyframe {
    /// Offset from the start of the track, in seconds.
    pub time: f32,
    /// Raw mouth shape ID.
    pub shape: Shape,
}

/// The authored duration and keyframes of one lip-sync track.
#[derive(Clone, Debug, PartialEq)]
pub struct LipFile {
    /// Authored duration in seconds, normally matching the voice-over.
    pub length: f32,
    /// Keyframes in their original order.
    pub keyframes: Vec<Keyframe>,
}

/// Recognize the four-byte file type, independently of version or validity.
pub fn sniff(bytes: &[u8]) -> bool {
    bytes.starts_with(SIGNATURE)
}

impl LipFile {
    /// Parse a complete standalone LIP V1.0 resource.
    ///
    /// The header count must match the entire keyframe payload. Duration and
    /// timestamps must be finite. Use [`Self::validate_timeline`] to check
    /// playback bounds and order separately.
    pub fn parse(bytes: &[u8], path: &str) -> Result<Self> {
        let error = |message: &str| invalid(format!("{path}: {message}"));
        if bytes.len() < HEADER_SIZE {
            return Err(error("truncated header"));
        }
        if !sniff(bytes) {
            return Err(error("invalid file type"));
        }
        if &bytes[4..8] != VERSION {
            return Err(error("unsupported version"));
        }

        let length = f32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        if !length.is_finite() {
            return Err(error("duration is not finite"));
        }
        let count = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
        let payload = &bytes[HEADER_SIZE..];
        let frame_count = payload.len() / KEYFRAME_SIZE;
        if payload.len() % KEYFRAME_SIZE != 0 || u32::try_from(frame_count) != Ok(count) {
            return Err(error("keyframe count does not match the payload length"));
        }

        let mut keyframes = Vec::new();
        keyframes
            .try_reserve_exact(frame_count)
            .map_err(|_| error("unable to allocate keyframes"))?;
        for (index, frame) in payload.chunks_exact(KEYFRAME_SIZE).enumerate() {
            let time = f32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]);
            if !time.is_finite() {
                return Err(error(&format!("keyframe {index} time is not finite")));
            }
            keyframes.push(Keyframe {
                time,
                shape: Shape(frame[4]),
            });
        }
        Ok(Self { length, keyframes })
    }

    /// Write LIP V1.0 bytes, preserving the duration and all keyframes in order.
    ///
    /// Duration and timestamps must be finite. The keyframe count must fit a
    /// `u32`, and the output size must fit in memory.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if !self.length.is_finite() {
            return Err(invalid("duration is not finite"));
        }
        let count = u32::try_from(self.keyframes.len())
            .map_err(|_| invalid("keyframe count exceeds the LIP format limit"))?;
        let size = self
            .keyframes
            .len()
            .checked_mul(KEYFRAME_SIZE)
            .and_then(|size| size.checked_add(HEADER_SIZE))
            .ok_or_else(|| invalid("encoded size overflow"))?;

        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(size)
            .map_err(|_| invalid("unable to allocate encoded bytes"))?;
        bytes.extend_from_slice(SIGNATURE);
        bytes.extend_from_slice(VERSION);
        bytes.extend_from_slice(&self.length.to_le_bytes());
        bytes.extend_from_slice(&count.to_le_bytes());
        for (index, frame) in self.keyframes.iter().enumerate() {
            if !frame.time.is_finite() {
                return Err(invalid(format!("keyframe {index} time is not finite")));
            }
            bytes.extend_from_slice(&frame.time.to_le_bytes());
            bytes.push(frame.shape.0);
        }
        Ok(bytes)
    }

    /// Check playback timing bounds and keyframe order.
    ///
    /// The duration must be finite and nonnegative. Keyframe times must be
    /// within `0..=length` in nondecreasing order. Equal times and all shape
    /// IDs are allowed by this check.
    pub fn validate_timeline(&self) -> Result<()> {
        if !self.length.is_finite() || self.length < 0.0 {
            return Err(invalid("duration must be finite and nonnegative"));
        }
        let mut previous = 0.0;
        for (index, frame) in self.keyframes.iter().enumerate() {
            if !(0.0..=self.length).contains(&frame.time) {
                return Err(invalid(format!(
                    "keyframe {index} lies outside the duration"
                )));
            }
            if frame.time < previous {
                return Err(invalid(format!("keyframe {index} is out of time order")));
            }
            previous = frame.time;
        }
        Ok(())
    }
}

fn invalid(message: impl AsRef<str>) -> PatchError {
    PatchError::general(1, format!("LIP: {}", message.as_ref()))
}
