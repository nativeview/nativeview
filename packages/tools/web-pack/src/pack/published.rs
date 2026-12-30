//! Which files earlier builds wrote to a destination, so that a later one can remove those it
//! replaced.
//!
//! One build cache serves many destinations, also those without a public asset manifest. Each
//! canonical asset directory (or explicit `cache_scope`) has one inventory outside of it, with a
//! list of files per bundle. A name is recorded before its file is written, and only a successful
//! build removes anything: whatever a failed or killed build leaves behind belongs to the next
//! successful one, and the files of the last successful build stay until then.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::{self, File};
use std::hash::Hash;
use std::io;
use std::path::{Component, Path, PathBuf};

use nativeview_hash::{Xxh64Hasher, const_id};

use super::bundle_scope_key;
use crate::cache::{
    BuildCache, is_directory, read_regular, remove_entry, store_if_changed, temporary_target,
};

const STEP: &str = "split-outputs";

type Bundles = BTreeMap<String, BTreeSet<String>>;

fn checksum(key: &str, bundles: &Bundles) -> u64 {
    let mut hash = Xxh64Hasher::new(const_id(STEP));
    (key, bundles).hash(&mut hash);
    hash.digest()
}

pub(super) struct Published {
    dir: PathBuf,
    inventory: PathBuf,
    key: String,
    /// Entry file name. Bundles in one directory never remove each other's files.
    bundle: String,
    /// Files that may exist, as recorded on disk.
    bundles: Bundles,
    /// Files of the current build.
    current: BTreeSet<String>,
    failure: Option<io::Error>,
    scratch: PathBuf,
    /// Another build must neither change the inventory nor remove files that this one relies on.
    _lock: File,
}

impl Published {
    /// Waits for other builds of the same destination and loads its inventory.
    pub(super) fn open(
        cache: &BuildCache,
        dir: &Path,
        assets_subdir: &str,
        cache_scope: Option<&str>,
        bundle: &str,
    ) -> io::Result<Self> {
        let dir = dir.canonicalize()?;
        let key = bundle_scope_key(STEP, &dir, assets_subdir, cache_scope, "")?;
        let lock = cache.lock(&key)?;
        let inventory = cache.root().join(STEP).join(format!("{key}.json"));
        let bundles = read_regular(&inventory)
            .and_then(|raw| serde_json::from_slice::<(Bundles, u64)>(&raw).ok())
            .filter(|(bundles, sum)| checksum(&key, bundles) == *sum)
            .map(|(bundles, _)| bundles)
            .filter(|bundles| bundles.values().flatten().all(|name| is_file_name(name)))
            .unwrap_or_default();
        let scratch = cache.root().join("scratch").join(&key);
        remove_entry(&scratch)?;
        Ok(Self {
            dir,
            inventory,
            key,
            bundle: bundle.to_owned(),
            bundles,
            current: BTreeSet::new(),
            failure: None,
            scratch,
            _lock: lock,
        })
    }

    /// Records files of this build. Call it before they are written.
    pub(super) fn add(&mut self, names: impl IntoIterator<Item = String>) {
        let owned = self.bundles.entry(self.bundle.clone()).or_default();
        let known = owned.len();
        for name in names {
            owned.insert(name.clone());
            self.current.insert(name);
        }
        if owned.len() > known && self.failure.is_none() {
            self.failure = self.save().err();
        }
    }

    /// A directory outside of the destination for this build only. The next build clears what a
    /// killed one leaves in it.
    pub(super) fn scratch_dir(&self) -> Option<&Path> {
        fs::create_dir_all(&self.scratch).ok().map(|()| self.scratch.as_path())
    }

    /// Removes what the finished build replaced. A file that cannot be removed now is tried again
    /// by the next build.
    pub(super) fn finish(mut self) -> io::Result<()> {
        if let Some(failure) = self.failure.take() {
            return Err(failure);
        }
        let current = std::mem::take(&mut self.current);
        let owned = self.bundles.insert(self.bundle.clone(), current).unwrap_or_default();
        // `Logo.<hash>.svg` and `logo.<hash>.svg` are one file on macOS and Windows.
        let live: HashSet<String> =
            self.bundles.values().flatten().map(|name| name.to_lowercase()).collect();

        let mut stale: Vec<_> =
            owned.iter().filter(|name| !live.contains(&name.to_lowercase())).cloned().collect();
        for entry in fs::read_dir(&self.dir)? {
            // The lock excludes a running writer of an owned file.
            if let Some(name) = entry?.file_name().to_str()
                && temporary_target(name).is_some_and(|file| owned.contains(file))
            {
                stale.push(name.to_owned());
            }
        }
        let mut result = Ok(());
        for name in stale {
            let path = self.dir.join(&name);
            if is_directory(&path) {
                continue;
            }
            match fs::remove_file(&path) {
                Err(err) if err.kind() != io::ErrorKind::NotFound => {
                    self.bundles.entry(self.bundle.clone()).or_default().insert(name);
                    result = Err(err);
                }
                _ => {}
            }
        }
        self.save()?;
        result
    }

    fn save(&self) -> io::Result<()> {
        let inventory = (&self.bundles, checksum(&self.key, &self.bundles));
        store_if_changed(&self.inventory, &serde_json::to_vec(&inventory)?)
    }
}

impl Drop for Published {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.scratch);
    }
}

/// `true` if joining `name` to a directory names an entry of that directory on this platform.
fn is_file_name(name: &str) -> bool {
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(only)) if only == name)
        && components.next().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Destination {
        tmp: tempfile::TempDir,
        cache: BuildCache,
    }

    impl Destination {
        fn new() -> Self {
            let tmp = tempfile::tempdir().expect("tempdir");
            fs::create_dir(tmp.path().join("assets")).expect("assets");
            let cache = BuildCache::new(tmp.path().join("cache"));
            Self { tmp, cache }
        }

        fn dir(&self) -> PathBuf {
            self.tmp.path().join("assets")
        }

        fn open(&self, bundle: &str) -> Published {
            Published::open(&self.cache, &self.dir(), "assets", None, bundle).expect("open")
        }

        /// A build that writes `names`.
        fn build(&self, bundle: &str, names: &[&str]) {
            let mut published = self.open(bundle);
            for name in names {
                published.add([(*name).to_owned()]);
                fs::write(self.dir().join(name), b"content").expect("output");
            }
            published.finish().expect("finish");
        }

        fn files(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(self.dir())
                .expect("assets")
                .map(|entry| entry.expect("entry").file_name().into_string().expect("UTF-8"))
                .collect();
            names.sort();
            names
        }

        fn inventory(&self) -> PathBuf {
            let mut entries = fs::read_dir(self.tmp.path().join("cache").join(STEP)).expect("dir");
            let path = entries.next().expect("inventory").expect("entry").path();
            assert!(entries.next().is_none());
            path
        }
    }

    #[test]
    fn only_successful_builds_remove_files_and_only_their_own() {
        let destination = Destination::new();
        fs::write(destination.dir().join("manual.js"), b"manual").expect("manual");
        destination.build("a.js", &["a1.js", "a1.js.br", "both.css"]);
        destination.build("b.js", &["b1.js", "both.css"]);

        let mut failed = destination.open("a.js");
        failed.add(["a2.js".to_owned(), "a2.js.br".to_owned()]);
        fs::write(destination.dir().join("a2.js"), b"partial").expect("partial");
        drop(failed);
        assert_eq!(
            destination.files(),
            ["a1.js", "a1.js.br", "a2.js", "b1.js", "both.css", "manual.js"]
        );

        destination.build("a.js", &["a3.js"]);
        assert_eq!(destination.files(), ["a3.js", "b1.js", "both.css", "manual.js"]);
        destination.build("b.js", &["b2.js"]);
        assert_eq!(destination.files(), ["a3.js", "b2.js", "manual.js"]);
    }

    #[test]
    fn a_crash_between_write_and_rename_leaves_nothing_behind() {
        let destination = Destination::new();
        let mut killed = destination.open("a.js");
        killed.add(["a1.js".to_owned()]);
        drop(killed);
        for name in [".a1.js.tmp-7-1", ".other.js.tmp-7-1"] {
            fs::write(destination.dir().join(name), b"partial").expect("partial");
        }
        destination.build("a.js", &["a2.js"]);
        assert_eq!(destination.files(), [".other.js.tmp-7-1", "a2.js"]);
    }

    #[test]
    fn scratch_files_never_outlive_the_next_build() {
        let destination = Destination::new();
        let killed = destination.open("a.js");
        let scratch = killed.scratch_dir().expect("scratch").to_owned();
        assert!(!scratch.starts_with(destination.dir().canonicalize().expect("assets")));
        fs::write(scratch.join("opt.wasm"), b"partial").expect("partial");
        drop(killed);
        assert!(scratch.join("opt.wasm").exists());

        let next = destination.open("a.js");
        assert!(!scratch.exists());
        assert!(next.scratch_dir().is_some());
        next.finish().expect("finish");
        assert!(!scratch.exists());
    }

    /// Windows cannot create such a file.
    #[cfg(unix)]
    #[test]
    fn separators_of_other_platforms_do_not_end_the_tracking() {
        let destination = Destination::new();
        destination.build("a.js", &["12:30.css", "back\\slash.css"]);
        destination.build("a.js", &["a2.js"]);
        assert_eq!(destination.files(), ["a2.js"]);
    }

    #[test]
    fn a_directory_at_an_owned_name_is_not_ours() {
        let destination = Destination::new();
        destination.build("a.js", &["a1.js"]);
        fs::remove_file(destination.dir().join("a1.js")).expect("remove");
        fs::create_dir(destination.dir().join("a1.js")).expect("directory");
        destination.build("a.js", &["a2.js"]);
        assert_eq!(destination.files(), ["a1.js", "a2.js"]);
    }

    #[test]
    fn an_unchanged_build_does_not_rewrite_the_inventory() {
        let destination = Destination::new();
        destination.build("a.js", &["a1.js", "a1.js.br"]);
        let inventory = destination.inventory();
        fs::File::options()
            .write(true)
            .open(&inventory)
            .expect("open")
            .set_modified(std::time::SystemTime::UNIX_EPOCH)
            .expect("backdate");
        destination.build("a.js", &["a1.js", "a1.js.br"]);
        let modified = inventory.metadata().expect("metadata").modified().expect("mtime");
        assert_eq!(modified, std::time::SystemTime::UNIX_EPOCH);
    }

    #[test]
    fn a_damaged_or_forged_inventory_never_deletes_a_file() {
        let mut names = vec!["../victim", "/victim", "", "..", ".", "./victim", "nested/victim"];
        if cfg!(windows) {
            names.extend(["..\\victim", "C:victim"]);
        }
        for forged in names {
            let destination = Destination::new();
            let victim = destination.tmp.path().join("victim");
            fs::write(&victim, b"keep").expect("victim");
            destination.build("a.js", &["a1.js"]);
            let inventory = destination.inventory();
            let key = inventory.file_stem().and_then(|stem| stem.to_str()).expect("key").to_owned();
            let bundles = Bundles::from([(
                "a.js".to_owned(),
                BTreeSet::from(["a1.js".to_owned(), forged.to_owned()]),
            )]);
            let valid = checksum(&key, &bundles);
            for checksum in [valid, valid ^ 1] {
                let raw = serde_json::to_vec(&(&bundles, checksum)).expect("json");
                fs::write(&inventory, raw).expect("forge");
                fs::write(destination.dir().join("a1.js"), b"content").expect("output");
                destination.build("a.js", &["a2.js"]);
                assert_eq!(fs::read(&victim).expect("victim"), b"keep");
                assert_eq!(destination.files(), ["a1.js", "a2.js"], "{forged}");
            }
        }
    }
}
