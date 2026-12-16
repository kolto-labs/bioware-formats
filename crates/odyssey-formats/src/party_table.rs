//! Native KotOR party state stored in `PARTYTABLE.res`.

use crate::{
    error::{PatchError, Result},
    gff::{FieldValue, GffFile, GffStruct},
};

const CREDITS: &str = "PT_GOLD";
const EXPERIENCE: &str = "PT_XP_POOL";
// GFF labels store up to sixteen bytes. The engine refers to PT_ITEM_COMPONENT.
const COMPONENTS: &str = "PT_ITEM_COMPONEN";
const CHEMICALS: &str = "PT_ITEM_CHEMICAL";
const INFLUENCE: &str = "PT_INFLUENCE";
const NPC_INFLUENCE: &str = "PT_NPC_INFLUENCE";

/// Party resources and companion state. Companion availability and influence
/// are ordered by the game's companion slot, independently of party order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartyTable {
    pub credits: u32,
    pub experience_pool: i32,
    pub controlled_npc: i32,
    pub solo_mode: bool,
    pub members: Vec<PartyMember>,
    pub companions: Vec<CompanionState>,
    pub components: Option<u32>,
    pub chemicals: Option<u32>,
    pub influence: Option<Vec<i32>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartyMember {
    pub npc_slot: i32,
    pub is_leader: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanionState {
    pub available: u8,
    pub selectability: u8,
}

/// An update to an existing native party field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartyValue {
    Credits(u32),
    ExperiencePool(i32),
    Components(u32),
    Chemicals(u32),
    Influence { npc_slot: usize, value: i32 },
}

/// Decode the party's members and resources. Treat a field with the wrong GFF
/// type as an error instead of silently substituting the game's default.
pub fn read_party_table(file: &GffFile) -> Result<PartyTable> {
    check_signature(file)?;
    let root = &file.root;
    let rows = list(root, "PT_MEMBERS")?.unwrap_or_default();
    let count = usize::from(byte(root, "PT_NUM_MEMBERS")?.unwrap_or_default());
    if rows.len() != count {
        return Err(invalid(format!(
            "PT_NUM_MEMBERS is {count}, but PT_MEMBERS contains {} rows",
            rows.len()
        )));
    }
    let members = rows
        .iter()
        .map(|row| {
            Ok(PartyMember {
                npc_slot: int(row, "PT_MEMBER_ID")?.unwrap_or(-1),
                is_leader: byte(row, "PT_IS_LEADER")?.unwrap_or_default() != 0,
            })
        })
        .collect::<Result<_>>()?;
    let companions = list(root, "PT_AVAIL_NPCS")?
        .unwrap_or_default()
        .iter()
        .map(|row| {
            Ok(CompanionState {
                available: byte(row, "PT_NPC_AVAIL")?.unwrap_or_default(),
                selectability: byte(row, "PT_NPC_SELECT")?.unwrap_or_default(),
            })
        })
        .collect::<Result<_>>()?;
    let influence = list(root, INFLUENCE)?
        .map(|rows| {
            rows.iter()
                .map(|row| Ok(int(row, NPC_INFLUENCE)?.unwrap_or(-1)))
                .collect::<Result<_>>()
        })
        .transpose()?;
    Ok(PartyTable {
        credits: dword(root, CREDITS)?.unwrap_or_default(),
        experience_pool: int(root, EXPERIENCE)?.unwrap_or_default(),
        controlled_npc: int(root, "PT_CONTROLLED_NPC")?.unwrap_or(-1),
        solo_mode: byte(root, "PT_SOLOMODE")?.unwrap_or_default() != 0,
        members,
        companions,
        components: dword(root, COMPONENTS)?,
        chemicals: dword(root, CHEMICALS)?,
        influence,
    })
}

/// Edit one field in place, keeping every other field and its native type.
pub fn set_party_value(file: &mut GffFile, update: PartyValue) -> Result<()> {
    check_signature(file)?;
    let root = &mut file.root;
    let (parent, label, value) = match update {
        PartyValue::Credits(value) => (root, CREDITS, FieldValue::Dword(value)),
        PartyValue::ExperiencePool(value) => (root, EXPERIENCE, FieldValue::Int(value)),
        PartyValue::Components(value) => (root, COMPONENTS, FieldValue::Dword(value)),
        PartyValue::Chemicals(value) => (root, CHEMICALS, FieldValue::Dword(value)),
        PartyValue::Influence { npc_slot, value } => {
            let field = root
                .field_mut(INFLUENCE)
                .ok_or_else(|| invalid(format!("missing {INFLUENCE}")))?;
            let FieldValue::List(rows) = &mut field.value else {
                return Err(wrong_type(INFLUENCE, "LIST"));
            };
            let row = rows
                .get_mut(npc_slot)
                .ok_or_else(|| invalid(format!("no influence row for NPC slot {npc_slot}")))?;
            (row, NPC_INFLUENCE, FieldValue::Int(value))
        }
    };
    let field = parent
        .field_mut(label)
        .ok_or_else(|| invalid(format!("missing {label}")))?;
    if field.value.type_code() != value.type_code() {
        return Err(invalid(format!("invalid GFF field type for {label}")));
    }
    field.value = value;
    Ok(())
}

fn check_signature(file: &GffFile) -> Result<()> {
    if file.file_type == *b"PT  " {
        Ok(())
    } else {
        Err(invalid("expected a PT party table"))
    }
}

fn list<'a>(parent: &'a GffStruct, label: &str) -> Result<Option<&'a [GffStruct]>> {
    match parent.field(label).map(|field| &field.value) {
        Some(FieldValue::List(rows)) => Ok(Some(rows)),
        None => Ok(None),
        _ => Err(wrong_type(label, "LIST")),
    }
}

fn byte(parent: &GffStruct, label: &str) -> Result<Option<u8>> {
    match parent.field(label).map(|field| &field.value) {
        Some(FieldValue::Byte(value)) => Ok(Some(*value)),
        None => Ok(None),
        _ => Err(wrong_type(label, "BYTE")),
    }
}

fn int(parent: &GffStruct, label: &str) -> Result<Option<i32>> {
    match parent.field(label).map(|field| &field.value) {
        Some(FieldValue::Int(value)) => Ok(Some(*value)),
        None => Ok(None),
        _ => Err(wrong_type(label, "INT")),
    }
}

fn dword(parent: &GffStruct, label: &str) -> Result<Option<u32>> {
    match parent.field(label).map(|field| &field.value) {
        Some(FieldValue::Dword(value)) => Ok(Some(*value)),
        None => Ok(None),
        _ => Err(wrong_type(label, "DWORD")),
    }
}

fn wrong_type(field: &str, expected: &str) -> PatchError {
    invalid(format!("{field} must be a GFF {expected}"))
}

fn invalid(message: impl Into<String>) -> PatchError {
    PatchError::general(1, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gff::GffField;

    fn row(fields: &[(&str, FieldValue)]) -> GffStruct {
        let mut structure = GffStruct::new();
        for (label, value) in fields {
            structure.add_field(GffField::new(label, value.clone()));
        }
        structure
    }

    fn fixture() -> GffFile {
        let mut file = GffFile::new_file("PT  ", "partytable.res");
        file.root = row(&[
            (CREDITS, FieldValue::Dword(220)),
            (EXPERIENCE, FieldValue::Int(1000)),
            ("PT_NUM_MEMBERS", FieldValue::Byte(1)),
            (
                "PT_MEMBERS",
                FieldValue::List(vec![row(&[
                    ("PT_MEMBER_ID", FieldValue::Int(2)),
                    ("PT_IS_LEADER", FieldValue::Byte(1)),
                ])]),
            ),
            (
                "PT_AVAIL_NPCS",
                FieldValue::List(vec![row(&[
                    ("PT_NPC_AVAIL", FieldValue::Byte(1)),
                    ("PT_NPC_SELECT", FieldValue::Byte(2)),
                ])]),
            ),
            ("PT_AISTATE", FieldValue::Int(1)),
            ("PT_FOLLOWSTATE", FieldValue::Int(1)),
            ("PT_LAST_GUI_PNL", FieldValue::Int(2)),
            ("PT_UNKNOWN", FieldValue::Void(vec![0x80, 0xf3])),
        ]);
        file
    }

    #[test]
    fn party_edits_keep_native_types_and_unrelated_fields() {
        let mut file = fixture();
        let before = read_party_table(&file).unwrap();
        assert_eq!(before.credits, 220);
        assert_eq!(before.experience_pool, 1000);
        assert_eq!(
            before.members,
            [PartyMember {
                npc_slot: 2,
                is_leader: true
            }]
        );
        assert_eq!(before.companions[0].selectability, 2);
        assert_eq!(before.influence, None);
        assert_eq!(before.components, None);

        let original = file.root.clone();
        set_party_value(&mut file, PartyValue::Credits(221)).unwrap();
        let bytes = file.to_bytes().unwrap();
        let edited = GffFile::parse(&bytes, "partytable.res").unwrap();
        assert_eq!(read_party_table(&edited).unwrap().credits, 221);
        for old in original.fields() {
            if old.label() != CREDITS {
                assert_eq!(edited.root.field(&old.label()).unwrap().value, old.value);
            }
        }

        set_party_value(&mut file, PartyValue::ExperiencePool(-1)).unwrap();
        assert_eq!(
            file.root.field(EXPERIENCE).unwrap().value,
            FieldValue::Int(-1)
        );
    }

    #[test]
    fn tsl_fields_keep_their_types_and_companion_slots() {
        let mut file = fixture();
        file.root
            .add_field(GffField::new(COMPONENTS, FieldValue::Dword(12)));
        file.root
            .add_field(GffField::new(CHEMICALS, FieldValue::Dword(9)));
        file.root.add_field(GffField::new(
            INFLUENCE,
            FieldValue::List(vec![
                row(&[(NPC_INFLUENCE, FieldValue::Int(-1))]),
                row(&[(NPC_INFLUENCE, FieldValue::Int(50))]),
            ]),
        ));
        set_party_value(&mut file, PartyValue::Components(20)).unwrap();
        set_party_value(
            &mut file,
            PartyValue::Influence {
                npc_slot: 1,
                value: 65,
            },
        )
        .unwrap();
        let before = file.to_bytes().unwrap();
        assert!(set_party_value(
            &mut file,
            PartyValue::Influence {
                npc_slot: 2,
                value: 65
            }
        )
        .is_err());
        assert_eq!(file.to_bytes().unwrap(), before);
        let state = read_party_table(&file).unwrap();
        assert_eq!(state.components, Some(20));
        assert_eq!(state.chemicals, Some(9));
        assert_eq!(state.influence.as_deref(), Some(&[-1, 65][..]));
        assert_eq!(state.members[0].npc_slot, 2);
    }

    #[test]
    fn rejects_incorrect_integer_type_without_rewriting_the_file() {
        let mut file = fixture();
        file.root.field_mut("PT_NUM_MEMBERS").unwrap().value = FieldValue::Dword(1);
        assert!(read_party_table(&file)
            .unwrap_err()
            .to_string()
            .contains("PT_NUM_MEMBERS"));
        file.root.field_mut(EXPERIENCE).unwrap().value = FieldValue::Dword(1000);
        let before = file.to_bytes().unwrap();
        assert!(set_party_value(&mut file, PartyValue::ExperiencePool(4)).is_err());
        assert_eq!(file.to_bytes().unwrap(), before);
    }
}
