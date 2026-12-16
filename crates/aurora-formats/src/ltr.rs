//! LTR V1.0 name-generation probability tables for NWN and KotOR.
//!
//! See the [LTR wire layout](https://github.com/OpenKotOR/PyKotor/wiki/LTR-File-Format).
//! This codec preserves the stored float bits and leaves name generation to callers.

use std::fmt;

const SIGNATURE: &[u8; 8] = b"LTR V1.0";
const HEADER_SIZE: usize = 9;
const POSITIONS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alphabet {
    NeverwinterNights,
    KnightsOfTheOldRepublic,
}

impl Alphabet {
    pub fn letter_count(self) -> usize {
        match self {
            Self::NeverwinterNights => 26,
            Self::KnightsOfTheOldRepublic => 28,
        }
    }

    fn word_count(self) -> usize {
        let letters = self.letter_count();
        POSITIONS * letters * (1 + letters + letters * letters)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    Single,
    Pair { previous: usize },
    Triple { first: usize, second: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    Start,
    Middle,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LtrError {
    InvalidSignature,
    InvalidAlphabet(u8),
    WrongSize { expected: usize, actual: usize },
}

impl fmt::Display for LtrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSignature => f.write_str("expected LTR V1.0"),
            Self::InvalidAlphabet(count) => {
                write!(f, "unsupported LTR alphabet of {count} letters")
            }
            Self::WrongSize { expected, actual } => {
                write!(f, "LTR V1.0 requires {expected} bytes, found {actual}")
            }
        }
    }
}

impl std::error::Error for LtrError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LtrFile {
    alphabet: Alphabet,
    bits: Vec<u32>,
}

impl LtrFile {
    /// Create tables initialized to zero probability.
    pub fn new(alphabet: Alphabet) -> Self {
        Self {
            alphabet,
            bits: vec![0; alphabet.word_count()],
        }
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, LtrError> {
        if !bytes.starts_with(SIGNATURE) {
            return Err(LtrError::InvalidSignature);
        }
        let count = bytes.get(8).ok_or(LtrError::WrongSize {
            expected: HEADER_SIZE,
            actual: bytes.len(),
        })?;
        let alphabet = match count {
            26 => Alphabet::NeverwinterNights,
            28 => Alphabet::KnightsOfTheOldRepublic,
            count => return Err(LtrError::InvalidAlphabet(*count)),
        };
        let expected = HEADER_SIZE + 4 * alphabet.word_count();
        if bytes.len() != expected {
            return Err(LtrError::WrongSize {
                expected,
                actual: bytes.len(),
            });
        }
        let bits = bytes[HEADER_SIZE..]
            .chunks_exact(4)
            .map(|word| u32::from_le_bytes(word.try_into().unwrap()))
            .collect();
        Ok(Self { alphabet, bits })
    }

    pub fn alphabet(&self) -> Alphabet {
        self.alphabet
    }

    /// Read the raw float32 words for one probability distribution.
    pub fn probabilities_bits(&self, context: Context, position: Position) -> Option<&[u32]> {
        let start = self.distribution_start(context, position)?;
        Some(&self.bits[start..start + self.alphabet.letter_count()])
    }

    /// Edit one distribution. Each word is a little-endian float's bit pattern in host order.
    pub fn probabilities_bits_mut(
        &mut self,
        context: Context,
        position: Position,
    ) -> Option<&mut [u32]> {
        let start = self.distribution_start(context, position)?;
        let count = self.alphabet.letter_count();
        Some(&mut self.bits[start..start + count])
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(HEADER_SIZE + self.bits.len() * 4);
        bytes.extend_from_slice(SIGNATURE);
        bytes.push(self.alphabet.letter_count() as u8);
        for word in &self.bits {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes
    }

    fn distribution_start(&self, context: Context, position: Position) -> Option<usize> {
        let count = self.alphabet.letter_count();
        let block = match context {
            Context::Single => 0,
            Context::Pair { previous } if previous < count => 1 + previous,
            Context::Triple { first, second } if first < count && second < count => {
                1 + count + first * count + second
            }
            _ => return None,
        };
        let position = match position {
            Position::Start => 0,
            Position::Middle => 1,
            Position::End => 2,
        };
        Some((block * POSITIONS + position) * count)
    }
}
