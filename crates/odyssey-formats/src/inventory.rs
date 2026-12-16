//! Native inventory and nested item containers in KotOR saves.

use std::num::NonZeroU16;

use crate::{
    error::{PatchError, Result},
    gff::{FieldValue, GffFile, GffStruct},
};

/// A view of a saved item. The GFF retains the rest of its instance fields.
#[derive(Debug, PartialEq, Eq)]
pub struct InventoryItem<'a> {
    pub tag: Option<&'a str>,
    pub base_item: Option<i32>,
    pub stack_size: Option<u16>,
    pub charges: Option<u8>,
    pub max_charges: Option<u8>,
    pub contents: Vec<InventoryItem<'a>>,
}

/// An update to an existing native field on a saved item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InventoryValue {
    StackSize(NonZeroU16),
    Charges(u8),
}

/// Inspect item rows in inventory order, including nested container contents.
pub fn read_inventory(file: &GffFile) -> Result<Vec<InventoryItem<'_>>> {
    check_signature(file)?;
    let items = item_list(&file.root)?.ok_or_else(|| invalid("inventory is missing ItemList"))?;
    items.iter().map(read_item).collect()
}

/// Edit an existing field. The path holds a zero-based item index at each
/// level, starting at the inventory's top-level `ItemList`.
pub fn set_inventory_value(
    file: &mut GffFile,
    path: &[usize],
    update: InventoryValue,
) -> Result<()> {
    check_signature(file)?;
    if path.is_empty() {
        return Err(invalid("expected at least one inventory item index"));
    }
    let mut parent = &mut file.root;
    for (depth, &index) in path.iter().enumerate() {
        let field = parent
            .field_mut("ItemList")
            .ok_or_else(|| invalid(format!("missing ItemList at depth {depth}")))?;
        let FieldValue::List(items) = &mut field.value else {
            return Err(invalid(format!(
                "ItemList at depth {depth} must be a GFF LIST"
            )));
        };
        parent = items.get_mut(index).ok_or_else(|| {
            invalid(format!(
                "no inventory item at index {index} at depth {depth}"
            ))
        })?;
    }
    let (label, value) = match update {
        InventoryValue::StackSize(value) => ("StackSize", FieldValue::Word(value.get())),
        InventoryValue::Charges(value) => ("Charges", FieldValue::Byte(value)),
    };
    let field = parent
        .field_mut(label)
        .ok_or_else(|| invalid(format!("item is missing {label}")))?;
    if field.value.type_code() != value.type_code() {
        return Err(invalid(format!("invalid GFF field type for {label}")));
    }
    field.value = value;
    Ok(())
}

fn read_item(item: &GffStruct) -> Result<InventoryItem<'_>> {
    let tag = match item.field("Tag").map(|field| &field.value) {
        Some(FieldValue::ExoString(value)) => Some(value.as_str()),
        None => None,
        _ => return Err(invalid("Tag must be a GFF CExoString")),
    };
    let base_item = match item.field("BaseItem").map(|field| &field.value) {
        Some(FieldValue::Int(value)) => Some(*value),
        None => None,
        _ => return Err(invalid("BaseItem must be a GFF INT")),
    };
    let stack_size = match item.field("StackSize").map(|field| &field.value) {
        Some(FieldValue::Word(value)) => Some(*value),
        None => None,
        _ => return Err(invalid("StackSize must be a GFF WORD")),
    };
    let contents = item_list(item)?
        .unwrap_or_default()
        .iter()
        .map(read_item)
        .collect::<Result<_>>()?;
    Ok(InventoryItem {
        tag,
        base_item,
        stack_size,
        charges: byte(item, "Charges")?,
        max_charges: byte(item, "MaxCharges")?,
        contents,
    })
}

fn item_list(parent: &GffStruct) -> Result<Option<&[GffStruct]>> {
    match parent.field("ItemList").map(|field| &field.value) {
        Some(FieldValue::List(items)) => Ok(Some(items)),
        None => Ok(None),
        _ => Err(invalid("ItemList must be a GFF LIST")),
    }
}

fn byte(parent: &GffStruct, label: &str) -> Result<Option<u8>> {
    match parent.field(label).map(|field| &field.value) {
        Some(FieldValue::Byte(value)) => Ok(Some(*value)),
        None => Ok(None),
        _ => Err(invalid(format!("{label} must be a GFF BYTE"))),
    }
}

fn check_signature(file: &GffFile) -> Result<()> {
    if file.file_type == *b"INV " {
        Ok(())
    } else {
        Err(invalid("expected an INV inventory"))
    }
}

fn invalid(message: impl Into<String>) -> PatchError {
    PatchError::general(1, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gff::GffField;

    fn row(fields: &[(&str, FieldValue)]) -> GffStruct {
        let mut row = GffStruct::new();
        for (label, value) in fields {
            row.add_field(GffField::new(label, value.clone()));
        }
        row
    }

    fn fixture() -> GffFile {
        let mut file = GffFile::new_file("INV ", "inventory.res");
        let child = row(&[
            ("StackSize", FieldValue::Word(3)),
            ("Charges", FieldValue::Byte(2)),
            ("MaxCharges", FieldValue::Byte(8)),
            ("UpgradeSlot0", FieldValue::Int(17)),
        ]);
        let bag = row(&[
            ("Tag", FieldValue::ExoString("example_bag".into())),
            ("BaseItem", FieldValue::Int(1)),
            ("ItemList", FieldValue::List(vec![child])),
        ]);
        file.root
            .add_field(GffField::new("ItemList", FieldValue::List(vec![bag])));
        file
    }

    #[test]
    fn nested_stack_edit_preserves_native_item_state() {
        let mut file = fixture();
        let items = read_inventory(&file).unwrap();
        assert_eq!(items[0].tag, Some("example_bag"));
        assert_eq!(items[0].contents[0].stack_size, Some(3));
        let mut expected = file.clone();
        assert!(expected
            .change_field_value(r"ItemList\0\ItemList\0\StackSize", "12")
            .unwrap());
        set_inventory_value(
            &mut file,
            &[0, 0],
            InventoryValue::StackSize(NonZeroU16::new(12).unwrap()),
        )
        .unwrap();
        let bytes = file.to_bytes().unwrap();
        assert_eq!(bytes, expected.to_bytes().unwrap());
        let decoded = GffFile::parse(&bytes, "inventory.res").unwrap();
        let items = read_inventory(&decoded).unwrap();
        assert_eq!(items[0].contents[0].stack_size, Some(12));
        assert_eq!(items[0].contents[0].charges, Some(2));
        assert_eq!(items[0].contents[0].max_charges, Some(8));
    }

    #[test]
    fn does_not_edit_a_missing_item_or_field() {
        let mut file = fixture();
        let original = file.to_bytes().unwrap();
        for path in [&[][..], &[1][..], &[0][..], &[0, 1][..]] {
            assert!(set_inventory_value(&mut file, path, InventoryValue::Charges(1)).is_err());
            assert_eq!(file.to_bytes().unwrap(), original);
        }
    }
}
