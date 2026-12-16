use std::borrow::Cow;

use eclipse_formats::erf_v2::{ErfError, ErfFile};

// The original archive was assembled from the Toolset specification.
// xoreos unerf 0.0.6 read both directories and extracted both payloads.
const INPUT: &[u8] = include_bytes!("fixtures/original.erf");
const EDITED: &[u8] = include_bytes!("fixtures/edited.erf");

#[test]
fn edit_pc_origins_archive() {
    let mut archive = ErfFile::parse(INPUT).unwrap();
    assert_eq!(archive.to_bytes().unwrap(), INPUT);
    assert_eq!(archive.resources[0].name().unwrap(), "original.txt");
    assert_eq!(archive.resources[0].data.as_ref(), b"Original data");
    archive.resources[0].rename("edited.txt").unwrap();
    archive.resources[0].data = Cow::Borrowed(b"Longer replacement data");
    assert_eq!(archive.to_bytes().unwrap(), EDITED);
}

#[test]
fn rejects_wrong_version_and_truncated_archives() {
    let mut wrong_version = INPUT.to_vec();
    wrong_version[14] = b'2';
    assert_eq!(
        ErfFile::parse(&wrong_version),
        Err(ErfError::InvalidSignature)
    );
    assert_eq!(
        ErfFile::parse(&INPUT[..32]),
        Err(ErfError::InvalidDirectory)
    );
    assert_eq!(
        ErfFile::parse(&INPUT[..INPUT.len() - 1]),
        Err(ErfError::InvalidResourceRange { index: 1 })
    );
}
