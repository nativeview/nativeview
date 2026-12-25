//! One source file while an app that was built from it runs.

use std::sync::Arc;

use crate::change::{display_col_offset, display_position, Patch};
use crate::edit::{patch, Edit, EditError};

/// A source file that is edited by tools and by a text editor, while places of older builds still
/// come in.
///
/// A place from a running app is a line and a column in the source it was built from. The document
/// knows every change since, so it finds the same thing in the text of now, or says that it is
/// gone. Cross-file undo/redo history lives on [`Project`](crate::Project).
#[derive(Debug, Clone, Default)]
pub struct Document {
    text: Arc<str>,
    builds: Vec<Build>,
}

/// The text one build was made from, and what happened to it.
#[derive(Debug, Clone)]
struct Build {
    id: u64,
    text: Arc<str>,
    since: Vec<Patch>,
}

/// Builds that are remembered. An app reports places of the one it runs.
const MAX_BUILDS: usize = 8;

impl Document {
    /// A document with `text`.
    pub fn new(text: impl Into<Arc<str>>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    /// The text of now.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Build `id` is made from the text of now.
    pub fn built(&mut self, id: u64) {
        self.built_from(id, &self.text.clone());
    }

    /// Build `id` was made from `text`, which may be older than the text of now: somebody can save
    /// while a build runs.
    pub fn built_from(&mut self, id: u64, text: &str) {
        let since = Patch::between(text, &self.text);
        let (text, since) = match since.is_empty() {
            true => (self.text.clone(), Vec::new()),
            false => (text.into(), vec![since]),
        };
        self.builds.retain(|b| b.id != id);
        self.builds.push(Build { id, text, since });
        if self.builds.len() > MAX_BUILDS {
            self.builds.remove(0);
        }
    }

    /// The text that build `id` was made from.
    pub fn text_of(&self, id: u64) -> Option<&str> {
        self.builds.iter().find(|b| b.id == id).map(|b| &*b.text)
    }

    /// Composes every recorded change since build `id` into one exact [`Patch`] from that build's
    /// text to `self.text()`.
    pub fn patch_since(&self, id: u64) -> Option<Patch> {
        let build = self.builds.iter().find(|b| b.id == id)?;
        let mut combined = Patch::default();
        let mut current = build.text.to_string();
        for next in &build.since {
            if next.is_empty() {
                continue;
            }
            let after = next.apply(&current);
            combined = combined.compose(next, &build.text, &current);
            current = after;
        }
        Some(combined)
    }

    /// Where the thing is now that build `id` had at `line` and `column` (both from 1, column in
    /// rustc display width matching [`core::panic::Location::column`]). `None` when it is gone, or
    /// the build is not known.
    pub fn find(&self, id: u64, line: u32, column: u32) -> Option<usize> {
        let build = self.builds.iter().find(|b| b.id == id)?;
        let offset = offset(&build.text, line, column)?;
        build.since.iter().try_fold(offset, |at, change| change.map(at))
    }

    /// Where `line` and `column` are in the text of now, both from 1 (rustc display width).
    pub fn offset(&self, line: u32, column: u32) -> Option<usize> {
        offset(&self.text, line, column)
    }

    /// Line and column of `offset` in the text of now, both from 1 (rustc display width).
    pub fn position(&self, offset: usize) -> (u32, u32) {
        display_position(&self.text, offset)
    }

    /// Line and 1-based Unicode character column of `offset` in the text of now (for launching
    /// external editors such as VS Code or Zed whose `--goto file:line:col` counts characters).
    pub fn char_position(&self, offset: usize) -> (u32, u32) {
        let before = self.text[..offset].trim_start_matches('\u{feff}');
        let line = before.matches('\n').count() + 1;
        let line_start = before.rfind('\n').map_or(0, |i| i + 1);
        let col = before[line_start..].chars().count() + 1;
        (line as u32, col as u32)
    }

    /// Computes the [`Patch`] that `edit` would make at `offset` without mutating this document.
    /// `required` names the inputs that the component at `offset` takes by position.
    ///
    /// # Errors
    /// When the edit does not fit what is there.
    pub fn patch(&self, offset: usize, required: &[String], edit: &Edit) -> Result<Patch, EditError> {
        patch(&self.text, offset, required, edit)
    }

    /// Applies an already-computed `patch` to this document and records it for tracked builds.
    pub fn apply(&mut self, patch: &Patch) {
        if !patch.is_empty() {
            self.text = patch.apply(&self.text).into();
            for build in &mut self.builds {
                build.since.push(patch.clone());
            }
        }
    }

    /// Changes the thing at `offset`, and returns the changed bytes. `required` names the inputs
    /// that the component at `offset` takes by position (`Card::new(title)`).
    ///
    /// # Errors
    /// When the edit does not fit what is there. The text is unchanged then.
    pub fn edit(&mut self, offset: usize, required: &[String], edit: &Edit) -> Result<Patch, EditError> {
        let patch = self.patch(offset, required, edit)?;
        self.apply(&patch);
        Ok(patch)
    }

    /// Takes over the text that somebody else saved, and returns what is different.
    pub fn replace(&mut self, text: &str) -> Patch {
        let patch = Patch::between(&self.text, text);
        self.apply(&patch);
        patch
    }
}

/// Byte offset of a 1-based line and rustc display-width column.
fn offset(text: &str, line: u32, column: u32) -> Option<usize> {
    let line_idx = line.checked_sub(1)? as usize;
    let start: usize = text.split_inclusive('\n').take(line_idx).map(str::len).sum();
    if text.split_inclusive('\n').count() < line_idx {
        return None;
    }
    // The compiler does not count a byte order mark.
    let start = if start == 0 && text.starts_with('\u{feff}') { 3 } else { start };
    let line_text = text[start..].split('\n').next()?;
    display_col_offset(line_text, column).map(|i| start + i)
}
