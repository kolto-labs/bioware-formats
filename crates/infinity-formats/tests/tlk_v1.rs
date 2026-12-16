use infinity_formats::tlk::{TlkError, TlkFile};

// WeiDU 251 --make-tlk generated the input. WeiDU --traify-tlk read back both
// tables and confirmed the edited line, untouched line and both sound refs.
const INPUT: &[u8] = include_bytes!("fixtures/weidu.tlk");
const EDITED: &[u8] = include_bytes!("fixtures/edited.tlk");

#[test]
fn edit_weidu_table() {
    let mut table = TlkFile::parse(INPUT).unwrap();
    assert_eq!(table.to_bytes().unwrap(), INPUT);
    assert_eq!(table.entries[0].sound_resref, *b"VOICEONE");
    assert_eq!(table.entries[0].text.as_ref(), b"Original line");
    table.entries[0].replace_text(b"New test line, longer than before");
    assert_eq!(table.to_bytes().unwrap(), EDITED);
}

#[test]
fn rejects_wrong_version_and_truncated_tables() {
    assert_eq!(TlkFile::parse(b"TLK V3.0"), Err(TlkError::InvalidSignature));
    assert_eq!(
        TlkFile::parse(&INPUT[..18]),
        Err(TlkError::InvalidEntryTable)
    );
    assert_eq!(
        TlkFile::parse(&INPUT[..INPUT.len() - 1]),
        Err(TlkError::InvalidTextRange { strref: 1 })
    );
}
