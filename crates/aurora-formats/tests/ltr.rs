use aurora_formats::ltr::{Alphabet, Context, LtrError, LtrFile, Position};

#[test]
fn edits_one_probability_in_each_wire_variant() {
    // Offsets cross-checked against the PyKotor/Kaitai LTR reader.
    for (alphabet, count, size, offset) in [
        (Alphabet::NeverwinterNights, 26, 219_345, 8_961),
        (Alphabet::KnightsOfTheOldRepublic, 28, 273_177, 10_321),
    ] {
        let mut fixture = vec![0; size];
        fixture[..8].copy_from_slice(b"LTR V1.0");
        fixture[8] = count;
        fixture[offset..offset + 4].copy_from_slice(&0.25_f32.to_le_bytes());

        let mut table = LtrFile::parse(&fixture).unwrap();
        assert_eq!(table.alphabet(), alphabet);
        assert_eq!(table.to_bytes(), fixture);
        let context = Context::Triple {
            first: 0,
            second: 1,
        };
        let distribution = table
            .probabilities_bits_mut(context, Position::End)
            .unwrap();
        assert_eq!(distribution[2], 0.25_f32.to_bits());
        distribution[2] = 0.75_f32.to_bits();
        fixture[offset..offset + 4].copy_from_slice(&0.75_f32.to_le_bytes());
        assert_eq!(table.to_bytes(), fixture);
        assert!(table
            .probabilities_bits(
                Context::Pair {
                    previous: usize::from(count)
                },
                Position::Start
            )
            .is_none());
    }
}

#[test]
fn rejects_unsupported_alphabet_and_truncation() {
    assert_eq!(
        LtrFile::parse(b"LTR V1.0\x1b"),
        Err(LtrError::InvalidAlphabet(27))
    );
    let complete = LtrFile::new(Alphabet::NeverwinterNights).to_bytes();
    assert!(matches!(
        LtrFile::parse(&complete[..complete.len() - 1]),
        Err(LtrError::WrongSize { .. })
    ));
}
