//! Fast metadata-first and digest-validated in-place dynamic library load claims.
//!
//! On `RTLD_NODELETE` platforms (macOS/iOS dyld, Android Bionic, musl), calling `dlopen` a second
//! time on an inode or canonical path whose bytes changed on disk silently hands back the old
//! mapped image. [`InPlaceClaim`] tracks active and sealed in-place loads in [`IN_PLACE_FILES`]
//! without reading or hashing multi-megabyte libraries on cold start:
//!
//! - Immutable app bundles (macOS `<Name>.app/Contents/Frameworks/` and iOS bundles) record only
//!   `(dev, ino)` and `fstat` metadata (`len`, `mtime`, `ctime`) — zero file reads before `dlopen`.
//! - Small non-bundle files (`<= 64 KiB`, including test fixtures on coarse-clock filesystems)
//!   compute an exact full-file XXH64 digest inline.
//! - Large non-bundle files (`> 64 KiB`, e.g. Android `nativeLibraryDir` `.so` files) record
//!   `fstat` metadata plus a 12 KiB sampled XXH64 over three disjoint 4 KiB windows (head, middle,
//!   tail) read via `pread`.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_abi::Xxh64Hasher;

use super::LoaderError;

/// Non-bundle files up to this size are hashed in full so same-length, same-tick in-place
/// overwrites on coarse-clock filesystems (e.g. Linux `CLOCK_REALTIME_COARSE`) are caught
/// deterministically.
pub(crate) const INLINE_HASH_MAX_BYTES: u64 = 64 * 1024;

/// Size of each disjoint sample window (head, middle, tail) read on large (`> 64 KiB`) non-bundle
/// files.
const SAMPLE_WINDOW_BYTES: usize = 4 * 1024;

static NEXT_IN_PLACE_ENTRY_ID: AtomicU64 = AtomicU64::new(1);

/// Returns `true` when `path` points to a file inside a macOS `<Name>.app/Contents/Frameworks/`
/// bundle directory (checked lexically after collapsing `.` and `..` components).
pub(crate) fn is_macos_app_bundle_frameworks_path(path: &Path) -> bool {
    use std::ffi::OsStr;
    use std::path::Component;

    let mut normals: Vec<&OsStr> = Vec::new();
    let mut ends_with_normal = false;
    for comp in path.components() {
        match comp {
            Component::Normal(s) => {
                normals.push(s);
                ends_with_normal = true;
            }
            Component::CurDir => {}
            Component::ParentDir => {
                normals.pop();
                ends_with_normal = false;
            }
            Component::RootDir | Component::Prefix(_) => {
                normals.clear();
                ends_with_normal = false;
            }
        }
    }
    if !ends_with_normal || normals.len() < 4 {
        return false;
    }
    let parent = &normals[..normals.len() - 1];
    parent.windows(3).any(|w| {
        let app_ok = w[0].to_str().is_some_and(|s| {
            s.len() > 4 && s.as_bytes()[s.len() - 4..].eq_ignore_ascii_case(b".app")
        });
        app_ok && w[1] == OsStr::new("Contents") && w[2] == OsStr::new("Frameworks")
    })
}

/// Returns `true` for signed/immutable bundle locations where cold start must perform zero file
/// reads before `dlopen` (iOS bundles and macOS `<Name>.app/Contents/Frameworks/`).
pub(crate) fn is_immutable_bundle_path(resolved_path: &Path) -> bool {
    cfg!(target_os = "ios")
        || (cfg!(target_os = "macos") && is_macos_app_bundle_frameworks_path(resolved_path))
}

/// O(1) `fstat` metadata snapshot used to detect in-place modifications without reading file data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    #[cfg(unix)]
    mtime: (i64, i64),
    #[cfg(unix)]
    ctime: (i64, i64),
    #[cfg(not(unix))]
    modified: Option<std::time::SystemTime>,
}

impl FileStamp {
    fn from_metadata(meta: &std::fs::Metadata) -> Self {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Self {
                len: meta.len(),
                mtime: (meta.mtime(), meta.mtime_nsec()),
                ctime: (meta.ctime(), meta.ctime_nsec()),
            }
        }
        #[cfg(not(unix))]
        {
            Self { len: meta.len(), modified: meta.modified().ok() }
        }
    }
}

/// Content verification tier recorded alongside [`FileStamp`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContentCheck {
    /// Immutable bundle path: zero bytes read; identity checked via `(inode, FileStamp)`.
    MetadataOnly,
    /// Small non-bundle file (`<= 64 KiB`): full-file `(len, xxh64)` over all bytes read.
    Full { len: u64, xxh64: u64 },
    /// Large non-bundle file (`> 64 KiB`): `(len, xxh64)` over 3 disjoint 4 KiB windows
    /// (head, middle, tail) read via `pread`.
    Sampled { len: u64, xxh64: u64 },
}

fn hash_open_file(file: &mut std::fs::File) -> std::io::Result<(u64, u64)> {
    let mut hasher = Xxh64Hasher::new(0);
    let mut buf = [0u8; 16 * 1024];
    let mut len = 0u64;
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                len = len.saturating_add(n as u64);
                hasher.update(&buf[..n]);
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
    Ok((len, hasher.digest()))
}

pub(crate) fn hash_sampled_file(file: &mut std::fs::File, len: u64) -> std::io::Result<u64> {
    debug_assert!(len > INLINE_HASH_MAX_BYTES);
    let win = SAMPLE_WINDOW_BYTES as u64;
    let offsets = [0u64, (len / 2).saturating_sub(win / 2), len - win];
    let mut hasher = Xxh64Hasher::new(0);
    hasher.update(&len.to_le_bytes());
    let mut buf = [0u8; SAMPLE_WINDOW_BYTES];
    for offset in offsets {
        read_exact_at_compat(file, &mut buf, offset)?;
        hasher.update(&buf);
    }
    Ok(hasher.digest())
}

fn read_exact_at_compat(
    file: &mut std::fs::File,
    buf: &mut [u8],
    offset: u64,
) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        file.read_exact_at(buf, offset)
    }
    #[cfg(not(unix))]
    {
        use std::io::{Seek, SeekFrom};
        file.seek(SeekFrom::Start(offset))?;
        file.read_exact(buf)
    }
}

struct InPlaceEntry {
    id: u64,
    /// `(device, inode)` from `fstat` on the open fd on Unix (`None` on non-Unix).
    inode: Option<(u64, u64)>,
    /// Canonical (or absolute/fallback) path resolved before opening and passed to `Library::new`.
    resolved_path: PathBuf,
    stamp: FileStamp,
    content: ContentCheck,
    /// Unsealed in-flight claims referencing this exact entry.
    pending: usize,
    /// `true` once `Library::new` mapped this image (kept for process lifetime).
    sealed: bool,
}

impl InPlaceEntry {
    fn is_compatible(
        &self,
        inode: Option<(u64, u64)>,
        stamp: FileStamp,
        content: ContentCheck,
    ) -> bool {
        // When both sides have exact full-file digests, byte-for-byte digest equality is
        // authoritative (preserving reopen across `touch` or byte-identical rename).
        if let (
            ContentCheck::Full { len: l1, xxh64: h1 },
            ContentCheck::Full { len: l2, xxh64: h2 },
        ) = (self.content, content)
        {
            return l1 == l2 && h1 == h2;
        }
        // Without full digests on both sides, a changed inode at the same canonical path cannot
        // be proven byte-identical, so reject it conservatively.
        if matches!((self.inode, inode), (Some(a), Some(b)) if a != b) {
            return false;
        }
        if self.stamp != stamp {
            return false;
        }
        match (self.content, content) {
            (
                ContentCheck::Sampled { len: l1, xxh64: h1 },
                ContentCheck::Sampled { len: l2, xxh64: h2 },
            ) => l1 == l2 && h1 == h2,
            (ContentCheck::MetadataOnly, _) | (_, ContentCheck::MetadataOnly) => true,
            _ => false,
        }
    }
}

/// Files claimed for in-place loading in this process, keyed by `(dev, ino)` and resolved path
/// together with `fstat` metadata and (for non-bundle paths) content verification.
static IN_PLACE_FILES: Mutex<Vec<InPlaceEntry>> = Mutex::new(Vec::new());

/// Reservation for an in-place load. Dropping before [`Self::seal`] rolls it back (a failed
/// `dlopen` never mapped the image); after [`Self::seal`] the recorded identity stays sealed for
/// the lifetime of the process so only unchanged files can re-open that inode or resolved path.
pub(super) struct InPlaceClaim {
    entry_id: u64,
    resolved_path: PathBuf,
    #[cfg(all(test, target_os = "macos"))]
    content: ContentCheck,
    sealed: bool,
}

impl InPlaceClaim {
    #[cfg(all(test, unix))]
    pub(super) fn new(path: &Path) -> Result<Self, LoaderError> {
        Self::new_with_resolved(path, None)
    }

    pub(super) fn new_with_resolved(
        path: &Path,
        pre_resolved: Option<PathBuf>,
    ) -> Result<Self, LoaderError> {
        let resolved_path = pre_resolved.unwrap_or_else(|| {
            std::fs::canonicalize(path)
                .or_else(|_| std::path::absolute(path))
                .unwrap_or_else(|_| path.to_path_buf())
        });
        let mut file = std::fs::File::open(&resolved_path).map_err(LoaderError::Io)?;
        let meta = file.metadata().map_err(LoaderError::Io)?;
        #[cfg(unix)]
        let inode = {
            use std::os::unix::fs::MetadataExt;
            Some((meta.dev(), meta.ino()))
        };
        #[cfg(not(unix))]
        let inode = None;

        let stamp = FileStamp::from_metadata(&meta);
        let content = if is_immutable_bundle_path(&resolved_path) {
            ContentCheck::MetadataOnly
        } else if meta.len() <= INLINE_HASH_MAX_BYTES {
            let (len, xxh64) = hash_open_file(&mut file).map_err(LoaderError::Io)?;
            ContentCheck::Full { len, xxh64 }
        } else {
            let xxh64 = hash_sampled_file(&mut file, meta.len()).map_err(LoaderError::Io)?;
            ContentCheck::Sampled { len: meta.len(), xxh64 }
        };
        drop(file);

        let mut loaded =
            IN_PLACE_FILES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for entry in loaded.iter() {
            let same_inode = inode.is_some() && entry.inode == inode;
            let same_path = entry.resolved_path == resolved_path;
            if (same_inode || same_path) && !entry.is_compatible(inode, stamp, content) {
                return Err(LoaderError::AlreadyLoadedInPlace(resolved_path));
            }
        }
        let entry_id = if let Some(existing) = loaded.iter_mut().find(|e| {
            e.inode == inode
                && e.resolved_path == resolved_path
                && e.stamp == stamp
                && e.content == content
        }) {
            existing.pending += 1;
            existing.id
        } else {
            let id = NEXT_IN_PLACE_ENTRY_ID.fetch_add(1, Ordering::Relaxed);
            loaded.push(InPlaceEntry {
                id,
                inode,
                resolved_path: resolved_path.clone(),
                stamp,
                content,
                pending: 1,
                sealed: false,
            });
            id
        };
        Ok(Self {
            entry_id,
            resolved_path,
            #[cfg(all(test, target_os = "macos"))]
            content,
            sealed: false,
        })
    }

    pub(super) fn resolved_path(&self) -> &Path {
        &self.resolved_path
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(super) fn content_check(&self) -> ContentCheck {
        self.content
    }

    /// Seals the recorded identity for the lifetime of the process once `dlopen` mapped the file.
    pub(super) fn seal(&mut self) {
        if self.sealed {
            return;
        }
        self.sealed = true;
        let mut loaded =
            IN_PLACE_FILES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(entry) = loaded.iter_mut().find(|e| e.id == self.entry_id) {
            entry.sealed = true;
            entry.pending = entry.pending.saturating_sub(1);
        }
    }
}

impl Drop for InPlaceClaim {
    fn drop(&mut self) {
        if self.sealed {
            return;
        }
        let mut loaded =
            IN_PLACE_FILES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(at) = loaded.iter().position(|e| e.id == self.entry_id) {
            loaded[at].pending = loaded[at].pending.saturating_sub(1);
            if !loaded[at].sealed && loaded[at].pending == 0 {
                loaded.swap_remove(at);
            }
        }
    }
}
