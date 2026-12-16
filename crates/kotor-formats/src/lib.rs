//! Round-trip readers and writers for BioWare Aurora/Odyssey data formats.
//!
//! Loading a file and saving it back without edits produces the same bytes,
//! which is what a patcher needs to be trustworthy: it must reproduce
//! everything it does not touch, exactly.
//!
//! That holds for [`ini`] too, which is not a BioWare format but is the one
//! every tool here reads: the instruction file describing what to patch. It
//! keeps comments, spacing and line endings, so an editor can change one value
//! without rewriting the file around it.

pub use odyssey_formats::{error, fsutil, gff, latin1, strtok, text};

pub mod erf;
pub mod ini;
pub mod keybif;
pub mod ssf;
pub mod tlk;
pub mod twoda;
