//! Entry and reply links in KotOR DLG resources.
//!
//! Links refer to positions in the alternating node lists. A node's optional
//! `NodeID` field is metadata, independent of its position in either list.

use std::fmt;

use crate::error::PatchError;
use crate::gff::{FieldValue, GffFile, GffStruct};

/// The location of a link in the underlying DLG lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkSite {
    Start(usize),
    EntryReply { entry: usize, link: usize },
    ReplyEntry { reply: usize, link: usize },
}

impl fmt::Display for LinkSite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Start(link) => write!(f, "StartingList\\{link}"),
            Self::EntryReply { entry, link } => {
                write!(f, "EntryList\\{entry}\\RepliesList\\{link}")
            }
            Self::ReplyEntry { reply, link } => {
                write!(f, "ReplyList\\{reply}\\EntriesList\\{link}")
            }
        }
    }
}

/// An offset within an entry or reply list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Node {
    Entry(u32),
    Reply(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Link {
    pub site: LinkSite,
    pub target: Node,
}

#[derive(Debug)]
pub enum DialogueError {
    WrongFileType,
    ExpectedList { path: String },
    MissingIndex { site: LinkSite },
    InvalidIndex { site: LinkSite },
    DanglingLink { link: Link, target_count: usize },
    WrongTargetKind { site: LinkSite, node: Node },
    Gff(PatchError),
}

impl fmt::Display for DialogueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongFileType => f.write_str("expected a DLG resource"),
            Self::ExpectedList { path } => write!(f, "{path} must be a GFF list"),
            Self::MissingIndex { site } => write!(f, "{site}\\Index is missing"),
            Self::InvalidIndex { site } => write!(f, "{site}\\Index must be a DWORD"),
            Self::DanglingLink { link, target_count } => {
                write!(
                    f,
                    "{} points to {:?} but that list has {target_count} nodes",
                    link.site, link.target
                )
            }
            Self::WrongTargetKind { site, node } => write!(f, "{site} cannot link to {node:?}"),
            Self::Gff(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for DialogueError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Gff(error) => Some(error),
            _ => None,
        }
    }
}

/// The ordered link structure, with node references kept separate from payloads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogueGraph {
    pub entry_count: usize,
    pub reply_count: usize,
    pub links: Vec<Link>,
}

impl DialogueGraph {
    /// Read the graph without dropping out-of-range links.
    pub fn read(file: &GffFile) -> Result<Self, DialogueError> {
        if file.file_type != *b"DLG " {
            return Err(DialogueError::WrongFileType);
        }
        let entries = list(&file.root, "EntryList", || "EntryList".to_owned())?;
        let replies = list(&file.root, "ReplyList", || "ReplyList".to_owned())?;
        let mut links = Vec::new();
        let starters = list(&file.root, "StartingList", || "StartingList".to_owned())?;
        collect_links(&mut links, starters, LinkSite::Start, Node::Entry)?;
        for (entry, node) in entries.iter().enumerate() {
            let replies = list(node, "RepliesList", || {
                format!("EntryList[{entry}].RepliesList")
            })?;
            collect_links(
                &mut links,
                replies,
                |link| LinkSite::EntryReply { entry, link },
                Node::Reply,
            )?;
        }
        for (reply, node) in replies.iter().enumerate() {
            let entries = list(node, "EntriesList", || {
                format!("ReplyList[{reply}].EntriesList")
            })?;
            collect_links(
                &mut links,
                entries,
                |link| LinkSite::ReplyEntry { reply, link },
                Node::Entry,
            )?;
        }
        Ok(Self {
            entry_count: entries.len(),
            reply_count: replies.len(),
            links,
        })
    }

    /// Report all links whose target does not exist.
    pub fn dangling_links(&self) -> impl Iterator<Item = Link> + '_ {
        self.links
            .iter()
            .copied()
            .filter(|link| self.check_target(*link).is_err())
    }

    fn check_target(&self, link: Link) -> Result<u32, DialogueError> {
        let (index, target_count) = match (link.site, link.target) {
            (LinkSite::EntryReply { .. }, Node::Reply(index)) => (index, self.reply_count),
            (LinkSite::Start(_) | LinkSite::ReplyEntry { .. }, Node::Entry(index)) => {
                (index, self.entry_count)
            }
            (site, node) => return Err(DialogueError::WrongTargetKind { site, node }),
        };
        if index as usize >= target_count {
            return Err(DialogueError::DanglingLink { link, target_count });
        }
        Ok(index)
    }
}

/// Retarget one link without reordering nodes or changing its other fields.
pub fn redirect_link(
    file: &mut GffFile,
    site: LinkSite,
    target: Node,
) -> Result<(), DialogueError> {
    let graph = DialogueGraph::read(file)?;
    let index = graph.check_target(Link { site, target })?;
    let index_path = format!("{site}\\Index");
    let changed = file
        .change_field_value(&index_path, &index.to_string())
        .map_err(DialogueError::Gff)?;
    if !changed {
        return Err(DialogueError::MissingIndex { site });
    }
    Ok(())
}

fn list<'a>(
    parent: &'a GffStruct,
    label: &str,
    path: impl FnOnce() -> String,
) -> Result<&'a [GffStruct], DialogueError> {
    match parent.field(label).map(|field| &field.value) {
        None => Ok(&[]),
        Some(FieldValue::List(items)) => Ok(items),
        Some(_) => Err(DialogueError::ExpectedList { path: path() }),
    }
}

fn collect_links(
    links: &mut Vec<Link>,
    fields: &[GffStruct],
    site: impl Fn(usize) -> LinkSite,
    target: impl Fn(u32) -> Node,
) -> Result<(), DialogueError> {
    for (position, field) in fields.iter().enumerate() {
        let site = site(position);
        let index = match field.field("Index").map(|item| &item.value) {
            Some(FieldValue::Dword(index)) => *index,
            Some(_) => return Err(DialogueError::InvalidIndex { site }),
            None => return Err(DialogueError::MissingIndex { site }),
        };
        links.push(Link {
            site,
            target: target(index),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gff::GffField;

    fn link(index: u32) -> GffStruct {
        let mut link = GffStruct::new();
        link.add_field(GffField::new("Index", FieldValue::Dword(index)));
        link.add_field(GffField::new(
            "Active",
            FieldValue::ResRef("fixture".into()),
        ));
        link
    }

    fn dialogue(initial_target: u32) -> GffFile {
        let mut dialogue = GffFile::new_file("DLG ", "test.dlg");
        let mut entry = GffStruct::new();
        entry.add_field(GffField::new(
            "RepliesList",
            FieldValue::List(vec![link(0)]),
        ));
        let mut reply = GffStruct::new();
        reply.add_field(GffField::new(
            "EntriesList",
            FieldValue::List(vec![link(0)]),
        ));
        dialogue.root.add_field(GffField::new(
            "EntryList",
            FieldValue::List(vec![entry.clone(), entry]),
        ));
        dialogue
            .root
            .add_field(GffField::new("ReplyList", FieldValue::List(vec![reply])));
        dialogue.root.add_field(GffField::new(
            "StartingList",
            FieldValue::List(vec![link(initial_target)]),
        ));
        dialogue
    }

    #[test]
    fn redirects_only_the_selected_link_and_preserves_cycles() {
        let mut dialogue = dialogue(0);
        let original = DialogueGraph::read(&dialogue).unwrap();
        redirect_link(&mut dialogue, LinkSite::Start(0), Node::Entry(1)).unwrap();

        let bytes = dialogue.to_bytes().unwrap();
        let reopened = GffFile::parse(&bytes, "test.dlg").unwrap();
        let changed = DialogueGraph::read(&reopened).unwrap();
        assert_eq!(changed.links[0].target, Node::Entry(1));
        assert_eq!(changed.links[1..], original.links[1..]);
        assert_eq!(
            reopened
                .field_at("StartingList\\0\\Active")
                .unwrap()
                .unwrap()
                .value,
            FieldValue::ResRef("fixture".into())
        );
        assert_eq!(changed.dangling_links().count(), 0);
    }

    #[test]
    fn keeps_dangling_links_visible_and_allows_repair() {
        let mut dialogue = dialogue(5);
        let graph = DialogueGraph::read(&dialogue).unwrap();
        assert_eq!(graph.dangling_links().count(), 1);

        assert!(matches!(
            redirect_link(&mut dialogue, LinkSite::Start(0), Node::Reply(0)),
            Err(DialogueError::WrongTargetKind { .. })
        ));
        assert!(matches!(
            redirect_link(&mut dialogue, LinkSite::Start(3), Node::Entry(0)),
            Err(DialogueError::MissingIndex { .. })
        ));
        assert!(!dialogue.is_dirty());
        redirect_link(&mut dialogue, LinkSite::Start(0), Node::Entry(0)).unwrap();
        assert_eq!(
            DialogueGraph::read(&dialogue)
                .unwrap()
                .dangling_links()
                .count(),
            0
        );
    }
}
