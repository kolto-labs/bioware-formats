use infinity_formats::key::{Error, KeyFile};

fn synthetic_key() -> Vec<u8> {
    let mut data = b"KEY V1  ".to_vec();
    data.extend([1u32, 2, 24, 48].into_iter().flat_map(u32::to_le_bytes));
    data.extend(192u32.to_le_bytes());
    data.extend(36u32.to_le_bytes());
    data.extend(12u16.to_le_bytes());
    data.extend(1u16.to_le_bytes());
    data.extend(b"data\\ab.bif\0");
    data.extend(b"FIRST\0\0\0");
    data.extend(1012u16.to_le_bytes());
    data.extend(9u32.to_le_bytes());
    data.extend(b"SECOND\0\0");
    data.extend(1012u16.to_le_bytes());
    data.extend(11u32.to_le_bytes());
    data
}

#[test]
fn renaming_changes_only_the_selected_eight_byte_name() {
    let data = synthetic_key();
    let mut key = KeyFile::parse(&data).unwrap();
    assert_eq!(key.as_bytes(), data);
    assert_eq!(key.archives().next().unwrap().path, b"data\\ab.bif");
    assert_eq!(key.archives().next().unwrap().location_flags, 1);
    assert_eq!(
        key.rename_resource(0, b"second"),
        Err(Error::DuplicateResource)
    );
    assert_eq!(
        key.rename_resource(0, b"toolongref"),
        Err(Error::InvalidResRef)
    );
    assert_eq!(key.as_bytes(), data);
    key.rename_resource(0, b"EDIT").unwrap();
    let mut expected = data.clone();
    expected[48..56].copy_from_slice(b"EDIT\0\0\0\0");
    assert_eq!(key.as_bytes(), expected);
    let reparsed = KeyFile::parse(key.as_bytes()).unwrap();
    assert_eq!(reparsed.resources().next().unwrap().locator, 9);
    assert_eq!(reparsed.resources().nth(1).unwrap().name(), b"SECOND");
}

#[test]
fn rejects_truncated_directories_and_invalid_references() {
    let data = synthetic_key();
    assert_eq!(KeyFile::parse(&data[..65]).unwrap_err(), Error::Directory);
    let mut invalid = data.clone();
    invalid[28..32].copy_from_slice(&48u32.to_le_bytes());
    assert_eq!(KeyFile::parse(&invalid).unwrap_err(), Error::ArchiveName);
    let mut missing_archive = data;
    missing_archive[58..62].copy_from_slice(&(1u32 << 20).to_le_bytes());
    assert_eq!(
        KeyFile::parse(&missing_archive).unwrap_err(),
        Error::Directory
    );
}
