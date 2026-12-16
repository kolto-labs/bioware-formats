//! Lossless extraction and replacement of WAVE and MP3 payloads in KotOR files.
//!
//! This module identifies containers by their headers. Decode and encode the
//! samples with a WAVE or MP3 codec suited to the payload.

use std::fmt;

use aurora_formats::audio::has_mp3_header;

const SFX_PREFIX: [u8; 4] = [0xff, 0xf3, 0x60, 0xc4];
const SFX_HEADER_LEN: usize = 470;
const VOICE_HEADER_LEN: usize = 20;
const LEGACY_MP3_HEADER_LEN: usize = 58;

/// The embedded media container.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioFormat {
    Wave,
    Mp3,
}

/// The game-specific prefix preceding the media.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioWrapper {
    None,
    StreamSounds,
    CompactVoice,
    Mp3InWave,
}

/// An unrecognized audio file or an incompatible replacement payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioError {
    InvalidContainer,
    IncompatiblePayload { expected: AudioFormat },
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidContainer => {
                f.write_str("unrecognized or truncated KotOR audio container")
            }
            Self::IncompatiblePayload { expected } => {
                write!(f, "replacement audio must have a {expected:?} header")
            }
        }
    }
}

impl std::error::Error for AudioError {}

/// A borrowed audio file split at the start of its media payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Audio<'a> {
    bytes: &'a [u8],
    offset: usize,
    wrapper: AudioWrapper,
    format: AudioFormat,
}

impl<'a> Audio<'a> {
    /// Recognize a standard WAVE or MP3, or a supported KotOR wrapper.
    ///
    /// Recognition checks headers and top-level WAVE length. It does not
    /// validate audio samples or MP3 frames.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, AudioError> {
        let (offset, wrapper, format) = if bytes.starts_with(&SFX_PREFIX)
            && bytes.get(SFX_HEADER_LEN..).is_some_and(is_wave)
        {
            (
                SFX_HEADER_LEN,
                AudioWrapper::StreamSounds,
                AudioFormat::Wave,
            )
        } else if has_legacy_mp3_header(bytes)
            && bytes
                .get(LEGACY_MP3_HEADER_LEN..)
                .is_some_and(has_mp3_header)
        {
            (
                LEGACY_MP3_HEADER_LEN,
                AudioWrapper::Mp3InWave,
                AudioFormat::Mp3,
            )
        } else if is_wave(bytes) {
            (0, AudioWrapper::None, AudioFormat::Wave)
        } else if bytes.starts_with(b"RIFF") && bytes.get(VOICE_HEADER_LEN..).is_some_and(is_wave) {
            (
                VOICE_HEADER_LEN,
                AudioWrapper::CompactVoice,
                AudioFormat::Wave,
            )
        } else if has_mp3_header(bytes) {
            (0, AudioWrapper::None, AudioFormat::Mp3)
        } else {
            return Err(AudioError::InvalidContainer);
        };
        Ok(Self {
            bytes,
            offset,
            wrapper,
            format,
        })
    }

    pub fn wrapper(self) -> AudioWrapper {
        self.wrapper
    }

    pub fn format(self) -> AudioFormat {
        self.format
    }

    pub fn payload(self) -> &'a [u8] {
        &self.bytes[self.offset..]
    }

    /// Wrap media of the same kind, preserving the original prefix verbatim.
    pub fn replace_payload(self, payload: &[u8]) -> Result<Vec<u8>, AudioError> {
        let matches_format = Audio::parse(payload)
            .is_ok_and(|audio| audio.format == self.format && audio.wrapper == AudioWrapper::None);
        if !matches_format {
            return Err(AudioError::IncompatiblePayload {
                expected: self.format,
            });
        }
        let mut result = self.bytes[..self.offset].to_vec();
        result.extend_from_slice(payload);
        Ok(result)
    }
}

fn is_wave(bytes: &[u8]) -> bool {
    let [b'R', b'I', b'F', b'F', a, b, c, d, b'W', b'A', b'V', b'E', ..] = *bytes else {
        return false;
    };
    let size = u32::from_le_bytes([a, b, c, d]) as usize;
    (4..=bytes.len() - 8).contains(&size)
}

fn has_legacy_mp3_header(bytes: &[u8]) -> bool {
    bytes.starts_with(b"RIFF\x32\0\0\0WAVEfmt \x12\0\0\0")
        && bytes.get(38..46) == Some(b"fact\x04\0\0\0")
        && bytes.get(50..58) == Some(b"data\0\0\0\0")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(samples: &[u8]) -> Vec<u8> {
        let mut bytes = b"RIFF".to_vec();
        bytes.extend_from_slice(&(36 + samples.len() as u32).to_le_bytes());
        bytes.extend_from_slice(
            b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data",
        );
        bytes.extend_from_slice(&(samples.len() as u32).to_le_bytes());
        bytes.extend_from_slice(samples);
        bytes
    }

    #[test]
    fn preserves_wrapper_and_rejects_a_different_media_kind() {
        let mut sfx = vec![0x5a; SFX_HEADER_LEN];
        sfx[..4].copy_from_slice(&SFX_PREFIX);
        let initial = wave(&[0, 1]);
        let replacement = wave(&[2, 3, 4, 5]);
        let bytes = [sfx.as_slice(), &initial].concat();
        let audio = Audio::parse(&bytes).unwrap();

        assert_eq!(audio.wrapper(), AudioWrapper::StreamSounds);
        assert_eq!(audio.format(), AudioFormat::Wave);
        assert_eq!(audio.payload(), initial);
        assert_eq!(audio.replace_payload(&initial).unwrap(), bytes);
        let updated = audio.replace_payload(&replacement).unwrap();
        assert_eq!(&updated[..SFX_HEADER_LEN], sfx);
        assert_eq!(Audio::parse(&updated).unwrap().payload(), replacement);
        assert!(audio.replace_payload(&[0xff, 0xfb, 0x90, 0x64]).is_err());
        assert!(audio.replace_payload(&bytes).is_err());
    }

    #[test]
    fn distinguishes_legacy_mp3_from_short_wave_and_standalone_mp3() {
        let short_wave = wave(&[0; 14]);
        assert_eq!(short_wave.len(), LEGACY_MP3_HEADER_LEN);
        assert_eq!(
            Audio::parse(&short_wave).unwrap().wrapper(),
            AudioWrapper::None
        );

        let mut legacy = vec![0; LEGACY_MP3_HEADER_LEN];
        legacy[..20].copy_from_slice(b"RIFF\x32\0\0\0WAVEfmt \x12\0\0\0");
        legacy[38..46].copy_from_slice(b"fact\x04\0\0\0");
        legacy[50..54].copy_from_slice(b"data");
        let mp3 = SFX_PREFIX;
        assert_eq!(Audio::parse(&mp3).unwrap().wrapper(), AudioWrapper::None);
        let bytes = [legacy.as_slice(), mp3.as_slice()].concat();
        let audio = Audio::parse(&bytes).unwrap();
        assert_eq!(audio.wrapper(), AudioWrapper::Mp3InWave);
        assert_eq!(audio.format(), AudioFormat::Mp3);
        assert_eq!(audio.payload(), mp3);
        assert_eq!(audio.replace_payload(&mp3).unwrap(), bytes);
    }

    #[test]
    fn recognizes_compact_voice_only_with_a_bounded_inner_wave() {
        let mut bytes = vec![0; VOICE_HEADER_LEN];
        bytes[..4].copy_from_slice(b"RIFF");
        bytes.extend_from_slice(&wave(&[0, 1]));
        let audio = Audio::parse(&bytes).unwrap();
        assert_eq!(audio.wrapper(), AudioWrapper::CompactVoice);
        assert!(Audio::parse(&bytes[..bytes.len() - 1]).is_err());
    }
}
