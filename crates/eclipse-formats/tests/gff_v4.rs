use eclipse_formats::gff_v4::{Error, GffFile, Scalar};

fn fixture(platform: &[u8; 4]) -> Vec<u8> {
    let word = if platform == b"PC  " {
        u32::to_le_bytes
    } else {
        u32::to_be_bytes
    };
    let mut bytes = b"GFF V4.0".to_vec();
    bytes.extend(platform);
    bytes.extend(b"ARL V0.1");
    bytes.extend([1, 80].into_iter().flat_map(word));
    bytes.extend(b"AREA");
    bytes.extend([3, 44, 16].into_iter().flat_map(word));
    bytes.extend(
        [501, 4, 0, 502, 5, 4, 503, 0x8000_0000, 8]
            .into_iter()
            .flat_map(word),
    );
    bytes.extend(
        [7, (-41_i32) as u32, 16, 0xABCD_EF12, 3]
            .into_iter()
            .flat_map(word),
    );
    bytes.extend([19, 27, 32]);
    bytes
}

#[test]
fn edits_a_scalar_without_reserializing_other_gff4_data() {
    for platform in [b"PC  ", b"X360", b"PS3 "] {
        let bytes = fixture(platform);
        let mut file = GffFile::parse(&bytes).unwrap();
        assert_eq!(file.platform(), *platform);
        assert_eq!(file.file_type(), *b"ARL ");
        assert_eq!(file.file_version(), *b"V0.1");
        assert_eq!(file.templates()[0].tag, *b"AREA");
        assert_eq!(file.templates()[0].fields[2].flags, 0x8000);
        assert_eq!(file.as_bytes(), bytes);
        assert_eq!(file.root_scalar(502), Ok(Scalar::I32(-41)));
        assert_eq!(file.root_scalar(503), Err(Error::UnsupportedField(503)));

        assert_eq!(
            file.set_root_scalar(501, Scalar::I32(-1)),
            Err(Error::WrongScalarType(501))
        );
        assert_eq!(file.as_bytes(), bytes);
        file.set_root_scalar(501, Scalar::U32(13579)).unwrap();
        let expected = if platform == b"PC  " {
            13579_u32.to_le_bytes()
        } else {
            13579_u32.to_be_bytes()
        };
        assert_eq!(&file.as_bytes()[..80], &bytes[..80]);
        assert_eq!(&file.as_bytes()[80..84], &expected);
        assert_eq!(&file.as_bytes()[84..], &bytes[84..]);
        let parsed = GffFile::parse(file.as_bytes()).unwrap();
        assert_eq!(parsed.root_scalar(501), Ok(Scalar::U32(13579)));
    }
}

#[test]
fn rejects_out_of_bounds_template_and_scalar_ranges() {
    let bytes = fixture(b"PC  ");
    assert_eq!(
        GffFile::parse(&bytes[..79]).unwrap_err(),
        Error::InvalidDirectory
    );
    assert_eq!(
        GffFile::parse(&bytes[..95]).unwrap_err(),
        Error::InvalidRoot
    );

    let mut invalid_offset = bytes;
    invalid_offset[52..56].copy_from_slice(&15_u32.to_le_bytes());
    let mut file = GffFile::parse(&invalid_offset).unwrap();
    assert_eq!(file.root_scalar(501), Err(Error::InvalidFieldRange(501)));
    assert_eq!(
        file.set_root_scalar(501, Scalar::U32(1)),
        Err(Error::InvalidFieldRange(501))
    );
    assert_eq!(file.as_bytes(), invalid_offset);
}
