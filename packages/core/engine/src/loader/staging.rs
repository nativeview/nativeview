//! RAII [`StagedDylib`] loader coordinating private-copy staging and in-place bundle claims.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use libloading::Library;
use nativeview_abi::NvGetInterfaceFn;

use super::LoaderError;
#[cfg(all(test, target_os = "macos"))]
use super::copy::{CloneOutcome, try_clonefile_into_dir_with_seq};
#[cfg(all(test, unix))]
use super::copy::open_private_dir;
pub(super) use super::copy::stage_private_copy;
use super::copy::{stage_private_copy_io_fallback, staging_dir_in};
use super::in_place::{InPlaceClaim, is_macos_app_bundle_frameworks_path};

static TOTAL_STAGED_LOADS: AtomicU64 = AtomicU64::new(0);

/// Whether [`StagedDylib`] loads a private copy (desktop) or the file in place (mobile).
///
/// Android (API 29+ SELinux `execute_no_trans` / W^X) only executes code from the APK's
/// `nativeLibraryDir`, and `std::env::temp_dir()` there (`/data/local/tmp`) is not app-writable;
/// iOS only loads signed images from the bundle. Mobile hot reload therefore relies on the dev
/// tooling pushing a uniquely named (versioned) library per generation, or on an app-private,
/// loadable staging root in [`MODULE_STAGE_DIR_ENV`] (Android `Context.getCodeCacheDir()`).
pub const STAGES_PRIVATE_COPY: bool = !cfg!(any(target_os = "android", target_os = "ios"));

/// Environment variable naming the staging root (instead of `std::env::temp_dir()`); set, it
/// stages on every platform.
pub const MODULE_STAGE_DIR_ENV: &str = "NV_MODULE_STAGE_DIR";

/// Where staged copies go: [`MODULE_STAGE_DIR_ENV`], else the temp dir when
/// [`STAGES_PRIVATE_COPY`]; `None` loads in place.
fn stage_root() -> Option<PathBuf> {
    match std::env::var_os(MODULE_STAGE_DIR_ENV).filter(|v| !v.is_empty()) {
        Some(root) => Some(PathBuf::from(root)),
        None => STAGES_PRIVATE_COPY.then(std::env::temp_dir),
    }
}

enum LoadStrategy {
    StageCopy(PathBuf),
    InPlace { resolved: Option<PathBuf> },
}

/// Effective staging strategy for `dylib_path`: respects `env_stage_dir` ([`MODULE_STAGE_DIR_ENV`])
/// first, loads immutable macOS `.app/Contents/Frameworks/` dylibs in place (canonicalizing once
/// so `InPlaceClaim` does not repeat the syscall), and otherwise delegates to [`stage_root`].
fn resolve_load_strategy(dylib_path: &Path, env_stage_dir: Option<&std::ffi::OsStr>) -> LoadStrategy {
    if let Some(root) = env_stage_dir.filter(|v| !v.is_empty()) {
        return LoadStrategy::StageCopy(PathBuf::from(root));
    }
    if cfg!(target_os = "macos") {
        let resolved = std::fs::canonicalize(dylib_path).ok();
        let check_path = resolved.as_deref().unwrap_or(dylib_path);
        if is_macos_app_bundle_frameworks_path(check_path) {
            return LoadStrategy::InPlace { resolved };
        }
    }
    match STAGES_PRIVATE_COPY.then(std::env::temp_dir) {
        Some(root) => LoadStrategy::StageCopy(root),
        None => LoadStrategy::InPlace { resolved: None },
    }
}

/// The private directory staged copies for `subdir` go to (`<root>/<subdir>-<euid>` on unix, so
/// users sharing `/tmp` never collide; `temp_dir()` is already per user on Windows); `None` when
/// loading in place.
pub fn staging_dir(subdir: &str) -> Option<PathBuf> {
    stage_root().map(|root| staging_dir_in(&root, subdir))
}

/// Canonical RAII dynamic-library loader. On desktop it stages a unique copy in a private
/// (`0700`, per-user, exclusively created) staging directory before calling `dlopen` (a rebuilt
/// file at the same path always runs new code; no Windows DLL locks) and unloads before removing
/// the copy. On Android / iOS and macOS `.app/Contents/Frameworks/` bundles it loads the file in
/// place, permitting unchanged bundle re-opens while refusing reloads whose contents changed on disk.
pub struct StagedDylib {
    lib: Option<Library>,
    get_interface: NvGetInterfaceFn,
    loaded_path: PathBuf,
    /// `true` when `loaded_path` is our private copy (removed after unloading).
    owns_copy: bool,
    /// Claim sealed once `dlopen` maps an in-place file.
    _in_place: Option<InPlaceClaim>,
}

/// Returns `true` iff `symbol` is `"nv_get_interface"` or `"nv_get_interface_"` followed by
/// one or more ASCII `[A-Za-z0-9_]` characters (never embedded NULs or arbitrary process symbols).
pub fn is_valid_nv_interface_symbol(symbol: &str) -> bool {
    if symbol == "nv_get_interface" {
        return true;
    }
    let Some(suffix) = symbol.strip_prefix("nv_get_interface_") else {
        return false;
    };
    !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn symbol_c_bytes(symbol: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(symbol.len() + 1);
    bytes.extend_from_slice(symbol.as_bytes());
    bytes.push(0);
    bytes
}

/// Resolves a validated `nv_get_interface*` symbol from the running process image.
pub fn resolve_in_process_symbol(symbol: &str) -> Result<NvGetInterfaceFn, LoaderError> {
    if !is_valid_nv_interface_symbol(symbol) {
        return Err(LoaderError::InvalidSymbol);
    }
    let sym_nul = symbol_c_bytes(symbol);
    #[cfg(unix)]
    {
        // SAFETY: `sym_nul` is NUL-terminated with no interior NULs (`is_valid_nv_interface_symbol`).
        let ptr = unsafe { libc::dlsym(libc::RTLD_DEFAULT, sym_nul.as_ptr().cast()) };
        if ptr.is_null() {
            return Err(LoaderError::MissingSymbol);
        }
        const {
            assert!(
                core::mem::size_of::<*mut libc::c_void>()
                    == core::mem::size_of::<NvGetInterfaceFn>()
            );
        }
        // SAFETY: Non-null `ptr` was resolved from a validated `nv_get_interface*` C ABI export.
        Ok(unsafe { core::mem::transmute::<*mut libc::c_void, NvGetInterfaceFn>(ptr) })
    }
    #[cfg(windows)]
    {
        let lib = libloading::os::windows::Library::this().map_err(LoaderError::Load)?;
        // SAFETY: `symbol` is validated to match `nv_get_interface(_[A-Za-z0-9_]+)?`.
        let sym = unsafe { lib.get::<NvGetInterfaceFn>(sym_nul.as_slice()) }
            .map_err(LoaderError::MissingEntry)?;
        Ok(*sym)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = sym_nul;
        Err(LoaderError::MissingSymbol)
    }
}

impl StagedDylib {
    /// Stages (when configured) and loads `dylib_path`, resolving the default `nv_get_interface` entry point.
    pub fn load(dylib_path: &Path, subdir: &str, label: &str) -> Result<Self, LoaderError> {
        Self::load_symbol(dylib_path, "nv_get_interface", subdir, label)
    }

    /// Stages (when configured) and loads `dylib_path`, resolving a validated `nv_get_interface*` symbol.
    pub fn load_symbol(
        dylib_path: &Path,
        symbol: &str,
        subdir: &str,
        label: &str,
    ) -> Result<Self, LoaderError> {
        if !is_valid_nv_interface_symbol(symbol) {
            return Err(LoaderError::InvalidSymbol);
        }
        let env_dir = std::env::var_os(MODULE_STAGE_DIR_ENV);
        Self::load_with_strategy(
            dylib_path,
            symbol,
            resolve_load_strategy(dylib_path, env_dir.as_deref()),
            subdir,
            label,
        )
    }

    #[cfg(all(test, unix))]
    fn load_with_root(
        dylib_path: &Path,
        root: Option<&Path>,
        subdir: &str,
        label: &str,
    ) -> Result<Self, LoaderError> {
        let strategy = match root {
            Some(r) => LoadStrategy::StageCopy(r.to_path_buf()),
            None => LoadStrategy::InPlace { resolved: None },
        };
        Self::load_with_strategy(dylib_path, "nv_get_interface", strategy, subdir, label)
    }

    fn load_with_strategy(
        dylib_path: &Path,
        symbol: &str,
        strategy: LoadStrategy,
        subdir: &str,
        label: &str,
    ) -> Result<Self, LoaderError> {
        let sym_nul = symbol_c_bytes(symbol);
        let (loaded_path, owns_copy, mut in_place) = match strategy {
            LoadStrategy::StageCopy(root) => {
                (stage_private_copy(&root, dylib_path, subdir, label)?, true, None)
            }
            LoadStrategy::InPlace { resolved } => {
                let claim = InPlaceClaim::new_with_resolved(dylib_path, resolved)?;
                (claim.resolved_path().to_path_buf(), false, Some(claim))
            }
        };
        let discard = |path: &Path| {
            if owns_copy {
                let _ = std::fs::remove_file(path);
            }
        };
        // SAFETY: Loading an NV app `cdylib` via `libloading`.
        let lib = match unsafe { Library::new(&loaded_path) } {
            Ok(lib) => {
                // The OS loader has mapped this image; seal the in-place claim for this process
                // even if symbol lookup fails or this handle is later dropped (`RTLD_NODELETE`).
                if let Some(claim) = in_place.as_mut() {
                    claim.seal();
                }
                lib
            }
            Err(err) => {
                discard(&loaded_path);
                return Err(LoaderError::Load(err));
            }
        };
        // SAFETY: `symbol` is validated to match `nv_get_interface(_[A-Za-z0-9_]+)?`.
        let get_interface: NvGetInterfaceFn = match unsafe {
            lib.get::<NvGetInterfaceFn>(sym_nul.as_slice())
        } {
            Ok(sym) => *sym,
            Err(err) => {
                drop(lib);
                discard(&loaded_path);
                return Err(LoaderError::MissingEntry(err));
            }
        };
        TOTAL_STAGED_LOADS.fetch_add(1, Ordering::Relaxed);
        Ok(Self {
            lib: Some(lib),
            get_interface,
            loaded_path,
            owns_copy,
            _in_place: in_place,
        })
    }

    /// Process-wide count of successful `StagedDylib::load` operations (used to verify
    /// `[INV:multi-surface-shared-dylib]` — N surfaces sharing one `NvAppModule` increment this
    /// counter by exactly 1 per reload generation).
    #[inline]
    pub fn total_staged_loads() -> u64 {
        TOTAL_STAGED_LOADS.load(Ordering::Relaxed)
    }

    /// Returns the resolved `nv_get_interface` entry-point function pointer.
    pub fn get_interface(&self) -> NvGetInterfaceFn {
        self.get_interface
    }

    /// The file the OS loaded: the private staged copy on desktop, the resolved source path on mobile.
    pub fn loaded_copy_path(&self) -> &Path {
        &self.loaded_path
    }
}

impl Drop for StagedDylib {
    fn drop(&mut self) {
        // Unload the dynamic library before removing the temporary copy so Windows
        // releases the OS file lock prior to deletion.
        drop(self.lib.take());
        if self.owns_copy {
            let _ = std::fs::remove_file(&self.loaded_path);
        }
    }
}

/// Internal benchmark entry points for `benches/bench.rs`.
#[doc(hidden)]
pub mod bench_support {
    use std::path::{Path, PathBuf};

    use super::{InPlaceClaim, LoaderError, stage_private_copy, stage_private_copy_io_fallback};

    /// Stages a private copy using the default platform fast path (APFS `fclonefileat` on macOS).
    pub fn bench_stage_private_copy(
        root: &Path,
        dylib_path: &Path,
        subdir: &str,
        label: &str,
    ) -> Result<PathBuf, LoaderError> {
        stage_private_copy(root, dylib_path, subdir, label)
    }

    /// Stages a private copy via the `openat(O_EXCL, 0o600)` + `io::copy` fallback path.
    pub fn bench_stage_private_copy_io_fallback(
        root: &Path,
        dylib_path: &Path,
        subdir: &str,
        label: &str,
    ) -> Result<PathBuf, LoaderError> {
        stage_private_copy_io_fallback(root, dylib_path, subdir, label)
    }

    /// Runs a cold-start [`InPlaceClaim`] and drops it unsealed (rolling back the registry entry).
    pub fn bench_in_place_claim_cold(
        dylib_path: &Path,
        pre_resolved: Option<PathBuf>,
    ) -> Result<(), LoaderError> {
        let claim = InPlaceClaim::new_with_resolved(dylib_path, pre_resolved)?;
        drop(claim);
        Ok(())
    }
}

#[cfg(all(test, unix))]
#[path = "staging_tests.rs"]
mod staging_tests;
