//! Round-trip readers and writers for BioWare Aurora/Odyssey data formats.
//!
//! Binary codecs preserve unchanged resource bytes. The LYT and VIS writers
//! use canonical text encodings.
//!
//! That holds for [`ini`] too, which is not a BioWare format but is the one
//! every tool here reads: the instruction file describing what to patch. It
//! keeps comments, spacing and line endings, so an editor can change one value
//! without rewriting the file around it.

pub use odyssey_formats::{
    erf, erf_v1, error, fsutil, gff, keybif, latin1, ltr, ssf, strtok, text, tlk, twoda, txi,
};

pub use odyssey_formats::{bioware_dds, dds, lip, lyt, mdl, tpc, vis, walkmesh};

pub mod ini;

pub use odyssey_formats::pth;
