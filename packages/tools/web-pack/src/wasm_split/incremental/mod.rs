//! Persistent split cache. Replan on every build and reuse only validated binary outputs.
//! Metadata (including dependency-only edges) always comes from the current plan.

mod fingerprint;

use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::hash::Hash;
use std::io;
use std::path::Path;
use std::time::Duration;

use nativeview_hash::{Xxh64Hasher, const_id, xxh64};
use serde::{Deserialize, Serialize};

use super::{
    SPLIT_CHUNK_FILE_PREFIX, SPLIT_SHARED_FILE_STEM, SplitError, SplitOptions, SplitOutput,
    SplitResult, is_valid_chunk_id, shared_file_stem, validate_wasm_bytes,
};
use crate::cache::{
    is_directory, read_regular, remove_entry, store_if_changed, temporary_target,
};

pub(super) use fingerprint::{child_key, primary_key};

const INDEX: &str = "index.json";

/// A temporary file of this age was left by a crashed build. A younger one may still be written.
const ABANDONED: Duration = Duration::from_secs(60);

/// Identifies the code that encodes and validates modules, so that no build reuses the output of
/// another splitter: the sources of `wasm_split` (see `build.rs`) and the resolved encoder and
/// validator crates, whose versions and features are part of a [`TypeId`].
fn encoder_id() -> u64 {
    let mut hash = Xxh64Hasher::new(const_id("nativeview.wasm-split"));
    env!("NV_WASM_SPLIT_SOURCES").hash(&mut hash);
    TypeId::of::<wasm_encoder::Module>().hash(&mut hash);
    TypeId::of::<wasmparser::Validator>().hash(&mut hash);
    hash.digest()
}

/// Raw module filenames from the last incremental build, before optimization and compression.
/// A cache miss can still produce identical bytes, in which case the file keeps its mtime.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SplitDelta {
    /// Modules encoded and validated on this build.
    pub emitted: BTreeSet<String>,
    /// Previously validated modules read from the cache.
    pub reused: BTreeSet<String>,
    /// Obsolete raw modules removed from the cache.
    pub removed: BTreeSet<String>,
    /// Why the snapshot for the next build is missing or incomplete. The modules of this build are
    /// complete and validated either way.
    pub cache_error: Option<String>,
}

/// Split with a persistent snapshot in a dedicated directory for this bundle. The directory
/// owns `primary.wasm`, `chunk_*.wasm`, `shared*.wasm` and `index.json`, and replaces anything else
/// at these paths. Corrupt or incomplete snapshots are treated as cache misses, and an unwritable
/// directory is reported in [`SplitDelta::cache_error`]. Concurrent writers only cost each other
/// cache hits.
pub fn split_wasm_module_incremental(
    wasm: &[u8],
    opts: &SplitOptions,
    cache_dir: &Path,
) -> Result<(SplitResult, SplitDelta), SplitError> {
    let mut cache = SplitCache::open(cache_dir);
    let result = super::split(wasm, opts, Some(&mut cache))?;
    let delta = cache.commit(&result);
    Ok((result, delta))
}

#[derive(Deserialize, Serialize)]
struct Index {
    encoder: u64,
    modules: BTreeMap<String, Record>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
struct Record {
    input: u64,
    checksum: u64,
}

pub(super) enum Unit {
    Primary,
    Shared(usize),
    Route(String),
}

impl Unit {
    const fn tag(&self) -> u8 {
        match self {
            Self::Primary => 0,
            Self::Shared(_) => 1,
            Self::Route(_) => 2,
        }
    }

    // Shared names are determined only after emission and collision resolution.
    fn file<'a>(&self, output: &'a SplitOutput) -> (String, &'a [u8]) {
        match self {
            Self::Primary => ("primary.wasm".into(), &output.primary),
            Self::Shared(group) => {
                let id = &output.shared_order[*group];
                (
                    format!("{}.wasm", shared_file_stem(id)),
                    &output.shared_chunks[id].wasm,
                )
            }
            Self::Route(id) => (
                format!("{SPLIT_CHUNK_FILE_PREFIX}{id}.wasm"),
                &output.chunks[id].wasm,
            ),
        }
    }
}

struct Pending {
    unit: Unit,
    record: Record,
    source: Option<String>,
}

pub(super) struct SplitCache<'a> {
    root: &'a Path,
    encoder: u64,
    previous: BTreeMap<u64, (String, u64)>,
    pending: Vec<Pending>,
}

impl<'a> SplitCache<'a> {
    pub(super) fn open(root: &'a Path) -> Self {
        let encoder = encoder_id();
        // A link at the slot leads to files the cache does not own.
        let previous = is_directory(root)
            .then(|| read_regular(&root.join(INDEX)))
            .flatten()
            .and_then(|bytes| serde_json::from_slice::<Index>(&bytes).ok())
            .filter(|index| index.encoder == encoder)
            .map(|index| {
                index
                    .modules
                    .into_iter()
                    .filter(|(name, _)| owned_module(name))
                    .map(|(name, record)| (record.input, (name, record.checksum)))
                    .collect()
            })
            .unwrap_or_default();
        Self {
            root,
            encoder,
            previous,
            pending: Vec::new(),
        }
    }

    fn lookup(&self, input: u64) -> Option<(Vec<u8>, String, u64)> {
        let (name, checksum) = self.previous.get(&input)?;
        let bytes = read_regular(&self.root.join(name))?;
        // Bind the checksum to the recipe too. A damaged index cannot silently swap entries.
        (xxh64(&bytes, input) == *checksum).then(|| (bytes, name.clone(), *checksum))
    }

    // Nothing changes on disk until all misses have passed validation. The modules are complete by
    // then, so a snapshot that cannot be stored only costs the next build its cache hits.
    pub(super) fn commit(self, result: &SplitResult) -> SplitDelta {
        let mut delta = SplitDelta::default();
        let mut modules = BTreeMap::new();
        let mut moved = Vec::new();
        if let SplitResult::Split(output) = result {
            for pending in &self.pending {
                let (name, bytes) = pending.unit.file(output);
                if pending.source.as_deref() != Some(name.as_str()) {
                    moved.push((name.clone(), bytes));
                }
                if pending.source.is_some() {
                    delta.reused.insert(name.clone());
                } else {
                    delta.emitted.insert(name.clone());
                }
                modules.insert(name, pending.record);
            }
        }
        if !modules.is_empty() || is_directory(self.root) {
            delta.cache_error = self
                .publish(&moved, modules, &mut delta.removed)
                .err()
                .map(|e| format!("{}: {e}", self.root.display()));
        }
        delta
    }

    // Publish the index last. After an interrupted publish, or one that raced another build, every
    // stale record fails its per-module checksum.
    fn publish(
        &self,
        moved: &[(String, &[u8])],
        modules: BTreeMap<String, Record>,
        removed: &mut BTreeSet<String>,
    ) -> io::Result<()> {
        if !is_directory(self.root) {
            remove_entry(self.root)?;
            fs::create_dir_all(self.root)?;
        }
        for (name, bytes) in moved {
            store_if_changed(&self.root.join(name), bytes)?;
        }
        // Recover orphans even when the previous index was lost. Never delete a path from JSON.
        for entry in fs::read_dir(self.root)? {
            let entry = entry?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if temporary_target(&name).is_some_and(|file| file == INDEX || owned_module(file)) {
                if is_abandoned(&entry) {
                    remove_entry(&entry.path())?;
                }
            } else if owned_module(&name) && !modules.contains_key(&name) {
                remove_entry(&entry.path())?;
                removed.insert(name);
            }
        }
        let index = serde_json::to_vec(&Index {
            encoder: self.encoder,
            modules,
        })?;
        store_if_changed(&self.root.join(INDEX), &index)
    }
}

fn is_abandoned(entry: &fs::DirEntry) -> bool {
    let modified = entry.metadata().and_then(|meta| meta.modified());
    modified.is_ok_and(|time| time.elapsed().is_ok_and(|age| age >= ABANDONED))
}

fn owned_module(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".wasm") else {
        return false;
    };
    stem == "primary"
        || stem == SPLIT_SHARED_FILE_STEM
        || stem
            .strip_prefix(SPLIT_CHUNK_FILE_PREFIX)
            .is_some_and(is_valid_chunk_id)
        || stem.strip_prefix("shared_").is_some_and(|suffix| {
            let (tag, sequence) = suffix
                .split_once('_')
                .map_or((suffix, None), |(tag, n)| (tag, Some(n)));
            matches!(tag.len(), 8 | 12)
                && tag.bytes().all(|b| b.is_ascii_hexdigit())
                && sequence.is_none_or(|n| {
                    tag.len() == 12 && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
                })
        })
}

/// Common validation boundary for cold and incremental builds. Skip even hashing when uncached.
pub(super) fn emit(
    cache: Option<&mut SplitCache<'_>>,
    unit: Unit,
    label: &str,
    key: impl FnOnce(&mut Xxh64Hasher) -> Result<(), SplitError>,
    encode: impl FnOnce() -> Result<Vec<u8>, SplitError>,
) -> Result<Vec<u8>, SplitError> {
    let build = || {
        let bytes = encode()?;
        validate_wasm_bytes(label, &bytes)?;
        Ok::<_, SplitError>(bytes)
    };
    let Some(cache) = cache else { return build() };
    let mut hash = Xxh64Hasher::new(cache.encoder);
    unit.tag().hash(&mut hash);
    if let Unit::Route(id) = &unit {
        id.hash(&mut hash);
    }
    key(&mut hash)?;
    let input = hash.digest();
    let (bytes, source, checksum) = match cache.lookup(input) {
        Some((bytes, name, checksum)) => (bytes, Some(name), checksum),
        None => {
            let bytes = build()?;
            let checksum = xxh64(&bytes, input);
            (bytes, None, checksum)
        }
    };
    cache.pending.push(Pending {
        unit,
        record: Record { input, checksum },
        source,
    });
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::Unit;

    #[test]
    fn unit_variant_tags_are_explicit_and_distinct() {
        assert_eq!(Unit::Primary.tag(), 0);
        assert_eq!(Unit::Shared(0).tag(), 1);
        assert_eq!(Unit::Shared(7).tag(), 1);
        assert_eq!(Unit::Route("a".into()).tag(), 2);
    }
}
