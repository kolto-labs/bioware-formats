use aurora_formats::txi::{Coordinate, Corners, TxiFile};

#[test]
fn modifies_the_effective_scalar_and_preserves_binary_text() {
    let fixture = b"MipMap 1\r\n  MIPMAP\t1 \r\nUnknown \xff\r\ndecal1";
    let mut file = TxiFile::parse(fixture).unwrap();
    assert_eq!(file.to_bytes(), fixture);
    assert_eq!(file.scalar("mipmap"), Some("1"));
    assert_eq!(file.scalar("decal"), Some("1"));

    file.set_scalar("mipmap", "0").unwrap();
    file.set_scalar("decal", "0").unwrap();
    assert_eq!(
        file.to_bytes(),
        b"MipMap 1\r\n  MIPMAP\t0 \r\nUnknown \xff\r\ndecal 0"
    );
    assert_eq!(file.scalar("mipmap"), Some("0"));
    assert_eq!(file.scalar("decal"), Some("0"));
    file.validate().unwrap();
}

#[test]
fn replaces_a_coordinate_block_and_keeps_its_neighbor() {
    let fixture = b"upperleftcoords 1\n0 0 0\nlowerrightcoords 1\n1 1 0\n";
    let mut file = TxiFile::parse(fixture).unwrap();
    let replacement = [Coordinate {
        u: 0.125,
        v: 0.25,
        z: 0.0,
    }];
    file.set_coordinates(Corners::UpperLeft, &replacement)
        .unwrap();
    assert_eq!(
        file.coordinates(Corners::UpperLeft).unwrap().unwrap(),
        replacement
    );
    assert_eq!(
        file.to_bytes(),
        b"upperleftcoords 1\n0.125 0.25 0\nlowerrightcoords 1\n1 1 0\n"
    );
}

#[test]
fn rejects_malformed_vectors_and_known_scalar_values() {
    let malformed = TxiFile::parse(b"upperleftcoords 2\n0 0 0\n").unwrap_err();
    assert_eq!(malformed.line, Some(1));

    let mut file = TxiFile::parse(b"blending unknown\n\n").unwrap();
    assert_eq!(file.validate().unwrap_err().line, Some(1));
    assert!(file.set_scalar("mipmap", "2").is_err());
    assert!(file.set_scalar("unknown", "value\nnumx 3").is_err());
    file.set_scalar("blending", "additive").unwrap();
    file.validate().unwrap();
}
