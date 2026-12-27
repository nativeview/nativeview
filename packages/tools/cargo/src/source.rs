//! Finds the source files a running app reports ([`SourceRoots`]).

use std::ffi::OsStr;
use std::path::{absolute, Component, Path, PathBuf};

use crate::find_workspace_root;

/// The folders an app is built from: its workspace, folders it depends on by path, and the crates
/// Cargo downloaded.
///
/// The app reports files the way the compiler named them (`std::panic::Location`): relative to the
/// workspace, or with a full path for a crate outside of it. The app may be a page in a browser or
/// run on another device, so what it asks for is not trusted. Only Rust files inside these folders
/// are found.
#[derive(Debug, Clone, Default)]
pub struct SourceRoots(Vec<Root>);

#[derive(Debug, Clone)]
struct Root {
    path: PathBuf,
    /// Without symbolic links.
    canonical: PathBuf,
}

impl SourceRoots {
    /// The source of the app in `folders`, which may be any folders of its packages.
    #[must_use]
    pub fn of_app(folders: &[PathBuf]) -> Self {
        let packages = folders.iter().flat_map(|folder| {
            let package = folder.ancestors().find(|dir| dir.join("Cargo.toml").is_file());
            [find_workspace_root(folder), package.map(Path::to_path_buf), Some(folder.clone())]
        });
        let home = std::env::var_os("CARGO_HOME").map(PathBuf::from).or_else(|| {
            let user = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
            Some(Path::new(&std::env::var_os(user)?).join(".cargo"))
        });
        let downloads = ["registry/src", "git/checkouts"].map(|dir| home.as_ref().map(|h| h.join(dir)));
        Self::new(packages.chain(downloads).flatten())
    }

    fn new(folders: impl IntoIterator<Item = PathBuf>) -> Self {
        let mut roots: Vec<Root> = Vec::new();
        for folder in folders {
            if let (Ok(path), Ok(canonical)) = (absolute(&folder), folder.canonicalize())
                && !roots.iter().any(|r| r.canonical == canonical)
            {
                roots.push(Root { path, canonical });
            }
        }
        Self(roots)
    }

    /// Appends additional read-only source roots (such as non-watched path dependencies of a
    /// standalone app) so library `Location` paths can be read without marking them watched.
    #[must_use]
    pub fn with_extra_roots(mut self, extra: impl IntoIterator<Item = PathBuf>) -> Self {
        for folder in extra {
            if let (Ok(path), Ok(canonical)) = (absolute(&folder), folder.canonicalize())
                && !self.0.iter().any(|r| r.canonical == canonical)
            {
                self.0.push(Root { path, canonical });
            }
        }
        self
    }

    /// The full path of `file`, or `None` when it is not a Rust file of the app.
    #[must_use]
    pub fn find(&self, file: &str) -> Option<PathBuf> {
        // An app built on Windows reports its files with backslashes.
        let slashes = file.replace('\\', "/");
        let file = Path::new(if cfg!(windows) { file } else { &slashes });
        if file.extension() != Some(OsStr::new("rs"))
            || file.components().any(|c| {
                matches!(c, Component::ParentDir)
                    || matches!(c, Component::Normal(s) if s == OsStr::new(".nativeview"))
            })
        {
            return None;
        }
        // Joining a full path gives that path.
        self.0.iter().map(|root| root.path.join(file)).find(|path| {
            path.is_file()
                && path
                    .canonicalize()
                    .is_ok_and(|real| self.0.iter().any(|root| real.starts_with(&root.canonical)))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("nv_source_{name}_{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            let tree = Self(root);
            tree.file("ws/Cargo.toml", "[workspace]\nmembers = [\"app\"]\n");
            tree.file("ws/app/Cargo.toml", "[package]\nname = \"app\"\n");
            tree.file("ws/app/src/lib.rs", "");
            tree.file("ws/app/src/notes.txt", "");
            tree.file("secret.rs", "");
            tree
        }

        fn file(&self, path: &str, text: &str) -> PathBuf {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().expect("a file has a folder")).expect("mkdir");
            fs::write(&path, text).expect("write");
            path
        }

        fn roots(&self, folders: &[&str]) -> SourceRoots {
            SourceRoots::of_app(&folders.iter().map(|f| self.0.join(f)).collect::<Vec<_>>())
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn files_are_found_the_way_the_compiler_names_them() {
        let tree = Tree::new("named");
        let lib = tree.0.join("ws/app/src/lib.rs");
        for folder in ["ws", "ws/app", "ws/app/src"] {
            let roots = tree.roots(&[folder]);
            assert_eq!(roots.find("app/src/lib.rs"), Some(lib.clone()), "from {folder}");
            assert_eq!(roots.find("app\\src\\lib.rs").map(|p| p.canonicalize().ok()), Some(lib.canonicalize().ok()));
            assert_eq!(roots.find(&lib.display().to_string()), Some(lib.clone()));
            assert_eq!(roots.find("app/src/missing.rs"), None);
        }
    }

    #[test]
    fn a_package_without_a_workspace_is_its_own_root() {
        let tree = Tree::new("package");
        tree.file("alone/Cargo.toml", "[package]\nname = \"alone\"\n");
        let main = tree.file("alone/src/main.rs", "");
        assert_eq!(tree.roots(&["alone/src"]).find("src/main.rs"), Some(main));
    }

    #[test]
    fn nothing_outside_of_the_app_is_found() {
        let tree = Tree::new("outside");
        let roots = tree.roots(&["ws/app/src"]);
        let secret = tree.0.join("secret.rs").display().to_string();
        for file in [
            "../secret.rs",
            "app/../../secret.rs",
            "app\\..\\..\\secret.rs",
            "secret.rs",
            secret.as_str(),
            "/etc/passwd",
            "etc/passwd",
            "app/src/notes.txt",
            "app/src",
            "",
        ] {
            assert_eq!(roots.find(file), None, "{file}");
        }
        assert_eq!(SourceRoots::default().find("app/src/lib.rs"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_app_is_not_followed() {
        let tree = Tree::new("link");
        std::os::unix::fs::symlink(tree.0.join("secret.rs"), tree.0.join("ws/app/src/link.rs")).expect("link");
        std::os::unix::fs::symlink(tree.0.join("ws/app/src/lib.rs"), tree.0.join("ws/app/src/same.rs")).expect("link");
        let roots = tree.roots(&["ws"]);
        assert_eq!(roots.find("app/src/link.rs"), None);
        assert!(roots.find("app/src/same.rs").is_some(), "a link inside the app is fine");
    }

    #[test]
    fn nativeview_metadata_snapshots_are_never_returned() {
        let tree = Tree::new("nativeview_dir");
        tree.file("ws/app/.nativeview/bases/0123456789abcdef.rs", "fn snap() {}\n");
        let roots = tree.roots(&["ws/app"]);
        assert_eq!(
            roots.find(".nativeview/bases/0123456789abcdef.rs"),
            None,
            ".nativeview base snapshots must never resolve as app sources"
        );
        let abs = tree
            .0
            .join("ws/app/.nativeview/bases/0123456789abcdef.rs")
            .display()
            .to_string();
        assert_eq!(roots.find(&abs), None);
    }
}
