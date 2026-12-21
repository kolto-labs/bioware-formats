use infinity_formats::biff::{BiffFile, Error, Tileset};

fn fixture() -> Vec<u8> {
    let mut bytes = b"BIFFV1  ".to_vec();
    bytes.extend(
        [1u32, 1, 20, 0x1230_0005, 56, 8]
            .into_iter()
            .flat_map(u32::to_le_bytes),
    );
    bytes.extend([1012u16, 19].into_iter().flat_map(u16::to_le_bytes));
    bytes.extend(
        [0x4560_8000u32, 64, 2, 3]
            .into_iter()
            .flat_map(u32::to_le_bytes),
    );
    bytes.extend([1003u16, 23].into_iter().flat_map(u16::to_le_bytes));
    bytes.extend(b"file-oldABCDEF");
    bytes
}

#[test]
fn selects_each_directory_with_its_locator_mask() {
    let bytes = fixture();
    let mut archive = BiffFile::parse(&bytes).unwrap();
    assert_eq!(archive.as_bytes(), bytes);
    assert_eq!(archive.files().len(), 1);
    assert_eq!(archive.tilesets().len(), 1);
    let file = archive.resource(0x0010_4005, 1012).unwrap();
    assert_eq!(file.locator, 0x1230_0005);
    assert_eq!(file.reserved, 19);
    assert_eq!(file.payload, b"file-old");
    let tiles = archive.resource(0x0010_8005, 1003).unwrap();
    assert_eq!(tiles.locator, 0x4560_8000);
    assert_eq!(tiles.reserved, 23);
    assert_eq!(tiles.payload, b"ABCDEF");
    assert_eq!(
        tiles.tileset,
        Some(Tileset {
            tile_count: 2,
            tile_size: 3,
        })
    );

    archive.replace_resource(5, 1012, b"file-new").unwrap();
    archive.replace_resource(0x8000, 1003, b"ABCXEF").unwrap();
    let mut expected = bytes.clone();
    expected[56..].copy_from_slice(b"file-newABCXEF");
    assert_eq!(archive.as_bytes(), expected);
    assert_eq!(
        BiffFile::parse(&expected)
            .unwrap()
            .resource(0x8000, 1003)
            .unwrap()
            .payload,
        b"ABCXEF"
    );
}

#[test]
fn rejects_truncated_directories_and_invalid_or_overlapping_payload_edits() {
    let mut bytes = fixture();
    assert_eq!(BiffFile::parse(&bytes[..55]).unwrap_err(), Error::Directory);
    assert_eq!(
        BiffFile::parse(&bytes[..69]).unwrap_err(),
        Error::PayloadRange {
            locator: 0x4560_8000
        }
    );
    bytes[40..44].copy_from_slice(&60u32.to_le_bytes()); // Tiles overlap the ordinary payload.
    let mut archive = BiffFile::parse(&bytes).unwrap();
    assert_eq!(
        archive.replace_resource(5, 1012, b"short"),
        Err(Error::PayloadSize {
            expected: 8,
            actual: 5
        })
    );
    assert_eq!(
        archive.replace_resource(5, 1012, b"file-new"),
        Err(Error::SharedPayload)
    );
    assert_eq!(
        archive.replace_resource(5, 1000, b"file-new"),
        Err(Error::MissingResource {
            locator: 5,
            resource_type: 1000
        })
    );
    assert_eq!(archive.as_bytes(), bytes);
}
