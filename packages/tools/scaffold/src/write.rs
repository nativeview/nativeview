//! All-or-nothing writing of a [`ModulePlan`] or [`SceneFactPlan`]: a failure at any step leaves
//! the tree as it was.
//!
//! New files are created exclusively (never overwriting), each existing file is replaced by a
//! complete sibling temp file renamed over it (never left half-written), and on any error every
//! created file and directory is removed again and every replaced file gets its old content back.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use crate::{ModulePlan, PlannedFile, SceneFactPlan};

/// What a write did so far, undone in reverse on failure.
#[derive(Default)]
struct Journal {
    created_dirs: Vec<PathBuf>,
    created_files: Vec<PathBuf>,
    temps: Vec<PathBuf>,
    /// Replaced files and their previous content (`None`: the file did not exist).
    replaced: Vec<(PathBuf, Option<Vec<u8>>)>,
}

impl Journal {
    fn create_dirs(&mut self, dir: &Path) -> io::Result<()> {
        let mut missing = Vec::new();
        let mut at = Some(dir);
        while let Some(d) = at.filter(|d| !d.as_os_str().is_empty() && !d.exists()) {
            missing.push(d.to_path_buf());
            at = d.parent();
        }
        for d in missing.into_iter().rev() {
            fs::create_dir(&d)?;
            self.created_dirs.push(d);
        }
        Ok(())
    }

    fn create_new(&mut self, path: &Path, content: &str) -> io::Result<()> {
        let mut file = fs::OpenOptions::new().write(true).create_new(true).open(path)?;
        self.created_files.push(path.to_path_buf());
        file.write_all(content.as_bytes())?;
        file.sync_all()
    }

    /// Writes `content` to a sibling temp file of `path` (renamed over it by [`Self::replace`]).
    fn stage(&mut self, path: &Path, content: &str) -> io::Result<PathBuf> {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(".nve-scaffold.tmp");
        let temp = path.with_file_name(name);
        let _ = fs::remove_file(&temp);
        self.temps.push(temp.clone());
        let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        Ok(temp)
    }

    fn replace(&mut self, temp: &Path, path: &Path) -> io::Result<()> {
        let before = match fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        fs::rename(temp, path)?;
        self.temps.retain(|t| t != temp);
        self.replaced.push((path.to_path_buf(), before));
        Ok(())
    }

    /// Best effort: every step is attempted even when an earlier one fails.
    fn roll_back(self) {
        for temp in &self.temps {
            let _ = fs::remove_file(temp);
        }
        for (path, before) in self.replaced.iter().rev() {
            let _ = match before {
                Some(bytes) => fs::write(path, bytes),
                None => fs::remove_file(path),
            };
        }
        for file in self.created_files.iter().rev() {
            let _ = fs::remove_file(file);
        }
        for dir in self.created_dirs.iter().rev() {
            let _ = fs::remove_dir(dir);
        }
    }
}

impl ModulePlan {
    /// Writes the plan under `root`, all or nothing ([`write_files`]).
    ///
    /// # Errors
    /// A taken path or any I/O failure; the tree is then restored.
    pub fn write(&self, root: &Path) -> io::Result<()> {
        write_files(root, &self.files)
    }
}

impl SceneFactPlan {
    /// Writes the plan under `root`, all or nothing ([`write_files`]).
    ///
    /// # Errors
    /// A taken path or any I/O failure; the tree is then restored.
    pub fn write(&self, root: &Path) -> io::Result<()> {
        write_files(root, &self.files)
    }
}

/// Writes `files` under `root`, all or nothing. New files are created exclusively: when any of
/// them exists, nothing is written.
fn write_files(root: &Path, files: &[PlannedFile]) -> io::Result<()> {
    if let Some(taken) = files.iter().find(|f| !f.edits_existing && root.join(&f.rel).exists()) {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} already exists", taken.rel)));
    }
    let mut journal = Journal::default();
    match write_steps(root, files, &mut journal) {
        Ok(()) => Ok(()),
        Err(e) => {
            journal.roll_back();
            Err(e)
        }
    }
}

fn write_steps(root: &Path, files: &[PlannedFile], journal: &mut Journal) -> io::Result<()> {
    let mut staged = Vec::new();
    for file in files {
        let path = root.join(&file.rel);
        journal.create_dirs(path.parent().unwrap_or(root))?;
        if file.edits_existing {
            staged.push((journal.stage(&path, &file.content)?, path));
        } else {
            journal.create_new(&path, &file.content)?;
        }
    }
    for (temp, path) in &staged {
        journal.replace(temp, path)?;
    }
    Ok(())
}
