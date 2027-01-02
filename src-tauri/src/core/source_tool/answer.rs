//! What all answers of a catalog's tool have in common. Pure.
//!
//! `{ "schema_version": 1, "cursor": "…", "complete": true, "items": [ … ] }`.
//! `cursor` changes with every change of what the tool knows; `complete`: its
//! source was read to the end at least once.

use serde::Deserialize;

use super::ToolFault;

const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, PartialEq, Eq)]
pub enum Unreadable {
    /// It speaks a newer form than we know.
    Newer,
    /// Not everything, or answers that are not of the same moment: what the
    /// module has is better.
    Unfinished,
    Broken,
}

impl Unreadable {
    pub fn fault(&self) -> ToolFault {
        tracing::warn!(why = ?self, "a tool's answer was not taken over");
        if *self == Self::Newer { ToolFault::NeedsApp } else { ToolFault::Failed }
    }
}

#[derive(Debug, Deserialize)]
pub struct Head {
    schema_version: u32,
    #[serde(default)]
    pub complete: bool,
    #[serde(default)]
    pub cursor: String,
}

#[derive(Deserialize)]
struct Items<T> {
    items: Vec<T>,
}

/// Without the mark some of Windows' tools put in front of a text.
fn text(answer: &[u8]) -> &[u8] {
    answer.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(answer)
}

pub fn head(answer: &[u8]) -> Result<Head, Unreadable> {
    let head: Head = serde_json::from_slice(text(answer)).map_err(|_| Unreadable::Broken)?;
    if head.schema_version == SCHEMA_VERSION { Ok(head) } else { Err(Unreadable::Newer) }
}

/// Whether the tool gave an answer of the form we know.
pub fn is_answer(answer: &[u8]) -> bool {
    head(answer).is_ok()
}

pub fn items<T: for<'a> Deserialize<'a>>(answer: &[u8]) -> Result<Vec<T>, Unreadable> {
    let items: Items<T> = serde_json::from_slice(text(answer)).map_err(|err| {
        // Where, not what: serde's own words quote the answer.
        tracing::warn!(line = err.line(), column = err.column(), kind = ?err.classify(), "an answer of a catalog's tool cannot be read");
        Unreadable::Broken
    })?;
    Ok(items.items)
}
