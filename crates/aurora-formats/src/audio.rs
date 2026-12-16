//! BMU V1.0 music wraps MP3 data with an eight-byte Aurora header.

use std::fmt;

const BMU_HEADER: &[u8; 8] = b"BMU V1.0";

/// A malformed or unsupported BMU container or MP3 payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BmuError {
    InvalidHeader,
    InvalidMp3,
}

impl fmt::Display for BmuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidHeader => f.write_str("expected a BMU V1.0 header"),
            Self::InvalidMp3 => f.write_str("expected an MP3 payload"),
        }
    }
}

impl std::error::Error for BmuError {}

/// Borrow the MP3 payload of a BMU V1.0 file.
pub fn read_bmu(bytes: &[u8]) -> Result<&[u8], BmuError> {
    let payload = bytes
        .strip_prefix(BMU_HEADER)
        .ok_or(BmuError::InvalidHeader)?;
    if !has_mp3_header(payload) {
        return Err(BmuError::InvalidMp3);
    }
    Ok(payload)
}

/// Prefix MP3 data with a BMU V1.0 header.
pub fn write_bmu(payload: &[u8]) -> Result<Vec<u8>, BmuError> {
    if !has_mp3_header(payload) {
        return Err(BmuError::InvalidMp3);
    }
    let mut bytes = BMU_HEADER.to_vec();
    bytes.extend_from_slice(payload);
    Ok(bytes)
}

/// Recognize an ID3v2 tag or MPEG Layer III frame header.
///
/// This is a signature check. Validating the bitstream requires an MP3 decoder.
pub fn has_mp3_header(bytes: &[u8]) -> bool {
    let [first, second, third, _, ..] = *bytes else {
        return false;
    };
    if bytes.starts_with(b"ID3") {
        return bytes.get(3..10).is_some_and(|tag| {
            (2..=4).contains(&tag[0]) && tag[1] != 0xff && tag[3..].iter().all(|&byte| byte < 0x80)
        });
    }
    first == 0xff
        && second & 0xe0 == 0xe0
        && second & 0x18 != 0x08
        && second & 0x06 == 0x02
        && third & 0xf0 != 0xf0
        && third & 0x0c != 0x0c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_mp3_payload_and_rejects_invalid_containers() {
        let payload = [0xff, 0xfb, 0x90, 0x64];
        let bytes = write_bmu(&payload).unwrap();
        assert_eq!(&bytes[..8], b"BMU V1.0");
        assert_eq!(read_bmu(&bytes).unwrap(), payload);

        assert_eq!(read_bmu(b"BMU V2.0"), Err(BmuError::InvalidHeader));
        assert_eq!(read_bmu(b"BMU V1.0"), Err(BmuError::InvalidMp3));
        assert_eq!(write_bmu(b"RIFF"), Err(BmuError::InvalidMp3));
    }
}
