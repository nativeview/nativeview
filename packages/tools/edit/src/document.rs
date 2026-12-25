//! One source file while an app that was built from it runs.

use std::sync::Arc;

use crate::change::Patch;
use crate::edit::{patch, Edit, EditError};

/// A source file that is edited by tools and by a text editor, while places of older builds still come
/// in.
///
/// A place from a running app is a line and a column in the source it was built from. The document
/// knows every change since, so it finds the same thing in the text of now, or says that it is gone.
#[derive(Debug, Clone, Default)]
pub struct Document {
    text: Arc<str>,
    builds: Vec<Build>,
    undo: Vec<Patch>,
    redo: Vec<Patch>,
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

    /// Where the thing is now that build `id` had at `line` and `column` (both from 1, the column in
    /// characters). `None` when it is gone, or the build is not known.
    pub fn find(&self, id: u64, line: u32, column: u32) -> Option<usize> {
        let build = self.builds.iter().find(|b| b.id == id)?;
        let offset = offset(&build.text, line, column)?;
        build.since.iter().try_fold(offset, |at, change| change.map(at))
    }

    /// Where `line` and `column` are in the text of now, both from 1.
    pub fn offset(&self, line: u32, column: u32) -> Option<usize> {
        offset(&self.text, line, column)
    }

    /// Line and column of `offset` in the text of now, both from 1.
    pub fn position(&self, offset: usize) -> (u32, u32) {
        let before = self.text[..offset].trim_start_matches('\u{feff}');
        let line = before.matches('\n').count() + 1;
        let column = before.chars().rev().take_while(|&c| c != '\n').count() + 1;
        (line as u32, column as u32)
    }

    /// Changes the thing at `offset`, and returns the changed bytes. `required` names the inputs that
    /// the component at `offset` takes by position (`Card::new(title)`).
    ///
    /// # Errors
    /// When the edit does not fit what is there. The text is unchanged then.
    pub fn edit(&mut self, offset: usize, required: &[String], edit: &Edit) -> Result<Patch, EditError> {
        let patch = patch(&self.text, offset, required, edit)?;
        if !patch.is_empty() {
            self.undo.push(patch.inverse(&self.text));
            self.redo.clear();
            self.change(&patch);
        }
        Ok(patch)
    }

    /// Takes over the text that somebody else saved, and returns what is different. Edits that touch
    /// it cannot be undone any more, all others can.
    pub fn replace(&mut self, text: &str) -> Patch {
        let patch = Patch::between(&self.text, text);
        if !patch.is_empty() {
            for steps in [&mut self.undo, &mut self.redo] {
                rebase(steps, &patch);
            }
            self.change(&patch);
        }
        patch
    }

    /// Takes the last edit back, and returns the changed bytes. `None` when there is none.
    pub fn undo(&mut self) -> Option<Patch> {
        let patch = self.undo.pop()?;
        self.redo.push(patch.inverse(&self.text));
        self.change(&patch);
        Some(patch)
    }

    /// Whether there is an edit to take back, or with `again` one to make again.
    pub fn can_step(&self, again: bool) -> bool {
        !if again { &self.redo } else { &self.undo }.is_empty()
    }

    /// Makes the last edit again that was taken back.
    pub fn redo(&mut self) -> Option<Patch> {
        let patch = self.redo.pop()?;
        self.undo.push(patch.inverse(&self.text));
        self.change(&patch);
        Some(patch)
    }

    fn change(&mut self, patch: &Patch) {
        self.text = patch.apply(&self.text).into();
        for build in &mut self.builds {
            build.since.push(patch.clone());
        }
    }
}

/// Moves the undo `steps`, the last of which is for the text before `other`, behind `other`. A step
/// that `other` touches ends the list, because the steps before it build on its text.
fn rebase(steps: &mut Vec<Patch>, other: &Patch) {
    let mut other = other.clone();
    let mut moved = Vec::with_capacity(steps.len());
    // Each step leads to the text that the one before it is for, so `other` goes back step by step.
    for step in steps.iter().rev() {
        let (Some(after), Some(before)) = (step.after(&other), other.after(step)) else { break };
        moved.push(after);
        other = before;
    }
    moved.reverse();
    *steps = moved;
}

/// Byte offset of a line and a column, both from 1.
fn offset(text: &str, line: u32, column: u32) -> Option<usize> {
    let (line, column) = (line.checked_sub(1)? as usize, column.checked_sub(1)? as usize);
    let start: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
    if text.split_inclusive('\n').count() < line {
        return None;
    }
    // The compiler does not count a byte order mark.
    let start = if start == 0 && text.starts_with('\u{feff}') { 3 } else { start };
    let line = text[start..].split('\n').next()?;
    let ends = line.char_indices().map(|(i, _)| i).chain([line.len()]);
    ends.skip(column).next().map(|i| start + i)
}
