//! Odyssey KEY V1 and BIFF V1 encoding.

pub use aurora_formats::keybif::{
    read_bif_directory, read_key, BifArchive, BifDirectory, BifResource, BifVariable, KeyBif,
    KeyFileRef, KeyIndex, KeyResource,
};

use crate::error::Result;

/// Encode KEY and BIFF files with the historical Odyssey writer defaults.
///
/// The KEY drive field is 1, matching the original PC KotOR convention.
/// The archives contain variable resources with packed archive/resource IDs.
pub fn encode(archives: &[BifArchive<'_>]) -> Result<KeyBif> {
    aurora_formats::keybif::encode_packed_ids(archives, 1)
}
