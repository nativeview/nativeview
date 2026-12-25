//! The source of the running app: finds the places an app reports in the text of now, changes them,
//! and takes changes back.

mod cli;
mod editor;
mod serve;
#[cfg(test)]
mod tests;
mod text;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use nativeview_cargo::{canonicalize_preserving_missing, SourceRoots};
use nativeview_edit::{component, made_by_position, params, Document, Edit, Input};
use nativeview_engine::devtools::{SourceAnswer, SourceChange, SourceEdit, SourcePlace};

pub(crate) use cli::{parse_place, print_answer, SourceAction};
pub(crate) use serve::{Show, Started};

/// Shared by the watch loop, which sees every save, and the DevTools requests.
#[derive(Debug, Clone, Default)]
pub(crate) struct SharedSources(Arc<Mutex<Sources>>);

impl SharedSources {
    pub(crate) fn new(watched: &[PathBuf]) -> Self {
        let roots = SourceRoots::of_app(watched);
        Self(Arc::new(Mutex::new(Sources { roots, ..Sources::default() })))
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Sources> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Every watched Rust file, from the last build until now.
#[derive(Debug, Default)]
pub(crate) struct Sources {
    roots: SourceRoots,
    files: HashMap<PathBuf, Document>,
    /// Number of the build that the hosts run.
    build: u64,
    /// Files of the saved changes, oldest first. The change itself is in the document.
    done: Vec<PathBuf>,
    /// Files of the changes that were taken back, the last one at the end.
    undone: Vec<PathBuf>,
}

/// A place in the text of now.
struct Found {
    path: PathBuf,
    offset: usize,
}

impl Sources {
    /// The hosts run a build that was made from `files`. Somebody may have saved since it started.
    pub(crate) fn adopt_build<'a>(&mut self, files: impl IntoIterator<Item = (&'a PathBuf, &'a String)>) {
        self.build += 1;
        for (path, text) in files {
            let document = self.files.entry(path.clone()).or_insert_with(|| Document::new(text.as_str()));
            if let Ok(saved) = std::fs::read_to_string(path) {
                document.replace(&saved);
            }
            document.built_from(self.build, text);
        }
        let build = self.build;
        self.files.retain(|_, document| document.text_of(build).is_some());
    }

    /// Somebody saved `text` in the file `path`.
    pub(crate) fn saved(&mut self, path: &Path, text: &str) {
        if let Some(document) = self.files.get_mut(path) {
            document.replace(text);
        }
    }

    /// Number of files.
    pub(crate) fn len(&self) -> usize {
        self.files.len()
    }

    /// The text of `path` that the hosts were built from.
    pub(crate) fn built(&self, path: &Path) -> Option<&str> {
        self.files.get(path)?.text_of(self.build)
    }

    /// The watched file of `place`.
    fn file_of(&self, place: &SourcePlace) -> Result<PathBuf, String> {
        let path = self
            .roots
            .find(&place.file)
            .ok_or_else(|| format!("{} is not in the source of this app", place.file))?;
        let path = canonicalize_preserving_missing(&path);
        if self.files.contains_key(&path) {
            return Ok(path);
        }
        Err(format!("{} belongs to a library. Copy the component into the app to change it", place.file))
    }

    fn find(&self, place: &SourcePlace) -> Result<Found, String> {
        let path = self.file_of(place)?;
        let document = &self.files[&path];
        // Without a line of the build it is the place in the text of now.
        let offset = match place.now.filter(|_| place.line == 0) {
            Some((line, col)) => document.offset(line, col).ok_or_else(|| format!("there is no {place}"))?,
            None => document
                .find(self.build, place.line, place.col)
                .ok_or_else(|| format!("the code of {place} is gone since the last build"))?,
        };
        Ok(Found { path, offset })
    }

    /// `document` with `edit`.
    fn change(&self, edit: &SourceEdit, document: &mut Document, offset: usize) -> Result<(), String> {
        // Whoever edits saw this code. After a build, or when somebody else was faster, something else
        // can stand at the place.
        if edit.place.code.is_some() && edit.place.code != text::code_at(document, offset) {
            return Err(format!("the code of {} changed in the meantime", edit.place));
        }
        let (change, input) = change_of(&edit.change);
        // `Card::new(title)` takes what every card needs by position.
        let required = match (&edit.component, input) {
            (Some(component), Some(_)) => self.required_inputs(component),
            // A command line only names the place.
            (None, Some(input)) => match made_by_position(document.text(), offset, input) {
                Some(name) => self.required_by(&name, input)?,
                None => Vec::new(),
            },
            _ => Vec::new(),
        };
        document.edit(offset, &required, &change).map(drop).map_err(|e| e.to_string())
    }

    fn required_inputs(&self, component: &SourcePlace) -> Vec<String> {
        let Ok(found) = self.find(component) else { return Vec::new() };
        required(self.files[&found.path].text(), found.offset)
    }

    /// The inputs that the component `name` needs, for a use of it that gives some by position.
    fn required_by(&self, name: &str, input: &str) -> Result<Vec<String>, String> {
        let defined = self.files.values().filter_map(|d| Some(required(d.text(), component(d.text(), name)?)));
        match defined.collect::<Vec<_>>().as_slice() {
            [required] => Ok(required.clone()),
            _ => Err(format!("`{input}` may be given by position here. Change the argument by its number")),
        }
    }

    /// The file and its text with `edit`, which is not saved.
    pub(crate) fn preview(&self, edit: &SourceEdit) -> Result<(PathBuf, String), String> {
        let found = self.find(&edit.place)?;
        let mut document = self.files[&found.path].clone();
        self.change(edit, &mut document, found.offset)?;
        Ok((found.path, document.text().to_owned()))
    }

    /// Saves `edit`, and returns the file. `None`: it says what the source says already.
    pub(crate) fn edit(&mut self, edit: &SourceEdit) -> Result<Option<PathBuf>, String> {
        // What is on disk counts, also when nobody has seen it yet.
        for place in core::iter::once(&edit.place).chain(&edit.component) {
            if let Ok(path) = self.file_of(place) {
                self.read(&path)?;
            }
        }
        let Found { path, offset } = self.find(&edit.place)?;
        let mut document = self.files[&path].clone();
        self.change(edit, &mut document, offset)?;
        if document.text() == self.files[&path].text() {
            return Ok(None);
        }
        write(&path, document.text())?;
        self.files.insert(path.clone(), document);
        self.done.push(path.clone());
        self.undone.clear();
        Ok(Some(path))
    }

    /// Takes the last saved change back, or with `again` makes the last one again that was taken back.
    pub(crate) fn step_back(&mut self, again: bool) -> Result<PathBuf, String> {
        loop {
            let from = if again { &mut self.undone } else { &mut self.done };
            let Some(path) = from.pop() else {
                return Err(format!("there is nothing to {}", if again { "redo" } else { "undo" }));
            };
            // A file that was deleted, or a change that somebody else changed since, is passed over.
            if self.read(&path).is_err() {
                continue;
            }
            let mut document = self.files[&path].clone();
            if (if again { document.redo() } else { document.undo() }).is_none() {
                continue;
            }
            write(&path, document.text())?;
            self.files.insert(path.clone(), document);
            let to = if again { &mut self.done } else { &mut self.undone };
            to.push(path.clone());
            return Ok(path);
        }
    }

    fn read(&mut self, path: &Path) -> Result<(), String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        self.saved(path, &text);
        Ok(())
    }

    /// Opens `place` in the editor of the developer.
    pub(crate) fn open(&self, place: &SourcePlace) -> Result<(), String> {
        let path = self
            .roots
            .find(&place.file)
            .ok_or_else(|| format!("{} is not in the source of this app", place.file))?;
        let (line, col) = self.now(place).unwrap_or((place.line, place.col));
        editor::open(&path, line, col)
    }

    /// Line and column where `place` is now.
    fn now(&self, place: &SourcePlace) -> Option<(u32, u32)> {
        let found = self.find(place).ok()?;
        Some(self.files[&found.path].position(found.offset))
    }

    /// What a client is told after a request.
    pub(crate) fn answer(&self, saved: Option<&Path>, needs_build: Option<String>) -> SourceAnswer {
        // Somebody else may have changed what an edit left.
        let can_step = |files: &[PathBuf], again| {
            files.iter().any(|path| self.files.get(path).is_some_and(|document| document.can_step(again)))
        };
        SourceAnswer {
            places: Vec::new(),
            saved: saved.map(|path| path.display().to_string()),
            needs_build,
            can_undo: can_step(&self.done, false),
            can_redo: can_step(&self.undone, true),
        }
    }
}

/// The inputs that every use has to give of the component whose name starts at `offset`.
fn required(text: &str, offset: usize) -> Vec<String> {
    params(text, offset).into_iter().flatten().filter(|p| !p.optional).map(|p| p.name).collect()
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// The edit, and the name of the input it is about.
fn change_of(change: &SourceChange) -> (Edit, Option<&str>) {
    match change {
        SourceChange::Classes { remove, add } => {
            (Edit::Classes { remove: remove.clone(), add: add.clone() }, None)
        }
        SourceChange::Text(text) => (Edit::Text(text.clone()), None),
        SourceChange::Type { input, text } => {
            (Edit::Type { input: input.clone(), text: text.clone() }, input.as_deref())
        }
        SourceChange::Input { name, value } => {
            (Edit::Set { input: Input::Named(name.clone()), value: value.clone() }, Some(name))
        }
        SourceChange::Argument { index, value } => {
            (Edit::Set { input: Input::At(*index as usize), value: value.clone() }, None)
        }
        SourceChange::RemoveInput(name) => (Edit::Unset(name.clone()), Some(name)),
    }
}
