use aurora_formats::gff::{FieldValue, GffFile};
use odyssey_formats::gff::GffFile as OdysseyGffFile;

// These original synthetic fixtures were authored with PyKotor. The NWN
// shape is a UTC. Both KotOR shapes are DLGs, with K2 extended entry fields.
#[test]
fn neverwinter_nights_and_kotor_fixtures_keep_the_same_public_type() {
    for (filename, fixture) in [
        ("nwn.utc", &include_bytes!("fixtures/nwn.utc")[..]),
        ("k1.dlg", &include_bytes!("fixtures/k1.dlg")[..]),
        ("k2.dlg", &include_bytes!("fixtures/k2.dlg")[..]),
    ] {
        let original = GffFile::parse(fixture, filename).unwrap();
        let mut odyssey: OdysseyGffFile = original.clone();
        odyssey.field_at_mut("Comment").unwrap().unwrap().value =
            FieldValue::ExoString("compatibility edit".into());
        let legacy: kotor_formats::gff::GffFile = odyssey;
        let output = legacy.to_bytes().unwrap();
        let mut edited = GffFile::parse(&output, filename).unwrap();
        let field = edited.field_at_mut("Comment").unwrap().unwrap();
        assert_eq!(
            field.value,
            FieldValue::ExoString("compatibility edit".into())
        );
        field.value = FieldValue::ExoString("original".into());
        assert_eq!(
            edited.to_bytes().unwrap(),
            original.to_bytes().unwrap(),
            "{filename}"
        );
    }
}
