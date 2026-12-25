//! The key of a cached first frame: which build rendered it ([`AppBuildId`]) and in which
//! environment ([`Frame0Environment`]).
//!
//! A cached frame is shown before the app runs, so every input that can change what the app renders
//! first is part of the key: a frame of another build, theme, text size, language, window size or
//! launch prop is a miss, never a wrong picture. Every host uses this one builder, C hosts through
//! `NvRuntimeApi::frame0_key`.

use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use nativeview_abi::{ColorScheme, DecodeError, NvValueRef, Xxh64Hasher, encode_bin_value_to_vec};

use super::{AppBuildId, Frame0Meta};
use crate::Viewport;

const BUILD_SEED: u64 = 0x4E56_4630_4255_494C;
const ENVIRONMENT_SEED: u64 = 0x4E56_4630_454E_5631;

/// Feeds `bytes` with their length, so `("ab", "c")` and `("a", "bc")` differ.
fn update_field(h: &mut Xxh64Hasher, bytes: &[u8]) {
    h.update_u64(bytes.len() as u64);
    h.update(bytes);
}

/// `factor` in steps of 1/`steps`: display and text scales arrive with rounding noise.
fn quantized(factor: f32, steps: f32) -> u32 {
    let sane = if factor.is_finite() && factor > 0.0 { factor.clamp(0.1, 100.0) } else { 1.0 };
    (sane * steps).round() as u32
}

/// Feeds what tells one build of `file` from the next: path, size and modification time.
fn update_file(h: &mut Xxh64Hasher, file: &Path) -> io::Result<()> {
    let meta = std::fs::metadata(file)?;
    let modified = meta.modified()?;
    update_field(h, file.as_os_str().as_encoded_bytes());
    h.update_u64(meta.len());
    match modified.duration_since(UNIX_EPOCH) {
        Ok(after) => h.update(&after.as_nanos().to_le_bytes()),
        Err(before) => h.update(&(!before.duration().as_nanos()).to_le_bytes()),
    }
    Ok(())
}

/// Feeds the renderer: the version and C ABI of this runtime, and the running executable, which is
/// the runtime itself wherever it is linked in (a shell or runtime rebuilt under the same version).
fn update_runtime(h: &mut Xxh64Hasher) {
    update_field(h, env!("CARGO_PKG_VERSION").as_bytes());
    h.update_u64(nativeview_abi::NV_RUNTIME_SCHEMA_HASH);
    // Without a readable executable (a sandbox) the version alone has to do.
    if let Ok(exe) = std::env::current_exe() {
        let _ = update_file(h, &exe);
    }
}

impl AppBuildId {
    /// Identifies the build of an app, and of the runtime that renders it: a newer renderer lays
    /// out and paints the same tables differently. The app is its executable or `cdylib` (path,
    /// size, modification time), its own version string (empty when it has none), and any active
    /// OTA release tag (`NV_ACTIVE_OTA_RELEASE` when set and non-empty).
    ///
    /// # Errors
    /// When `binary` cannot be read: a build that cannot be told apart from the next one must not
    /// have a cached frame.
    pub fn of_binary(binary: &Path, version: &str) -> io::Result<Self> {
        let env_ota = std::env::var("NV_ACTIVE_OTA_RELEASE").ok();
        let ota = env_ota.as_deref().filter(|s| !s.is_empty());
        Self::of_binary_with_ota_release(binary, version, ota)
    }

    /// Like [`AppBuildId::of_binary`], mixing an explicit active OTA release tag when present so
    /// `Frame0Cache` automatically invalidates whenever the active OTA slot changes.
    ///
    /// # Errors
    /// When `binary` cannot be read.
    pub fn of_binary_with_ota_release(
        binary: &Path,
        version: &str,
        ota_release: Option<&str>,
    ) -> io::Result<Self> {
        let mut h = Xxh64Hasher::new(BUILD_SEED);
        update_runtime(&mut h);
        update_file(&mut h, binary)?;
        update_field(&mut h, version.as_bytes());
        if let Some(tag) = ota_release.filter(|s| !s.is_empty()) {
            update_field(&mut h, tag.as_bytes());
        }
        Ok(Self(h.digest()))
    }
}

/// Everything besides the build that changes what an app renders first.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Frame0Environment {
    /// The build that renders ([`AppBuildId::of_binary`]).
    pub app_build_id: AppBuildId,
    /// Size of the surface in points and the scale of its display.
    pub viewport: Viewport,
    /// The user's text size (`1.0` = default).
    pub text_scale: f32,
    /// Light or dark (`None`: the host does not know).
    pub color_scheme: Option<ColorScheme>,
    /// Whether the user interface runs from right to left (not: whether the language does).
    pub right_to_left: bool,
    /// Language and region as the OS names them.
    pub locale: String,
    /// [`launch_props_hash`] of the props the app starts with.
    pub launch_props_hash: u64,
}

impl Frame0Environment {
    /// Hash of every field but the build.
    pub fn env_hash(&self) -> u64 {
        let mut h = Xxh64Hasher::new(ENVIRONMENT_SEED);
        for side in [self.viewport.width, self.viewport.height] {
            h.update_u32(if side.is_finite() { side.round().max(0.0) as u32 } else { 0 });
        }
        h.update_u32(quantized(self.viewport.scale_factor, 100.0));
        h.update_u32(quantized(self.text_scale, 1000.0));
        h.update_u32(u32::from(ColorScheme::opt_to_u8(self.color_scheme)));
        h.update_u32(u32::from(self.right_to_left));
        update_field(&mut h, self.locale.as_bytes());
        h.update_u64(self.launch_props_hash);
        h.digest()
    }

    /// Whether the window `now` is one this process would open again: a
    /// frame saved from any other one can never be shown, it would only replace one that can.
    pub fn opens_as(&self, now: Viewport) -> bool {
        let of = |viewport| Self { viewport, ..self.clone() }.env_hash();
        of(now) == of(self.viewport)
    }

    /// What a cached frame of this environment carries in its footer.
    pub fn meta(&self) -> Frame0Meta {
        Frame0Meta::core(self.app_build_id, self.env_hash())
    }
}

/// Hash of launch props, independent of their order (`0`: none).
///
/// # Errors
/// When a value is malformed.
pub fn launch_props_hash<'a>(
    props: impl IntoIterator<Item = (&'a str, NvValueRef<'a>)>,
) -> Result<u64, DecodeError> {
    let mut digests = Vec::new();
    for (key, value) in props {
        let mut h = Xxh64Hasher::new(ENVIRONMENT_SEED);
        update_field(&mut h, key.as_bytes());
        h.update(&encode_bin_value_to_vec(value)?);
        digests.push(h.digest());
    }
    if digests.is_empty() {
        return Ok(0);
    }
    digests.sort_unstable();
    let mut h = Xxh64Hasher::new(ENVIRONMENT_SEED);
    digests.iter().for_each(|&d| h.update_u64(d));
    Ok(h.digest())
}

/// A cached first frame on disk and the environment this process starts in.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame0Cache {
    /// The `frame0.nv02` file.
    pub path: PathBuf,
    /// The environment of the first window.
    pub environment: Frame0Environment,
}

#[cfg(test)]
mod tests {
    use nativeview_abi::NvValue;

    use super::*;

    fn str_value(s: &str) -> NvValue {
        NvValue::from_str(s)
    }

    fn hash(props: &[(&str, &str)]) -> u64 {
        let values: Vec<_> = props.iter().map(|(k, v)| (*k, str_value(v))).collect();
        // SAFETY: `values` borrows string literals and outlives the call.
        launch_props_hash(values.iter().map(|(k, v)| (*k, unsafe { NvValueRef::from_raw(v) }))).unwrap()
    }

    fn base() -> Frame0Environment {
        Frame0Environment {
            app_build_id: AppBuildId(7),
            viewport: Viewport { width: 393.0, height: 852.0, scale_factor: 3.0 },
            text_scale: 1.0,
            color_scheme: Some(ColorScheme::Light),
            right_to_left: false,
            locale: "en-US".into(),
            launch_props_hash: hash(&[("title", "A")]),
        }
    }

    #[test]
    fn every_input_changes_the_key() {
        let with = |edit: &dyn Fn(&mut Frame0Environment)| {
            let mut e = base();
            edit(&mut e);
            e.meta()
        };
        let variants = [
            base().meta(),
            with(&|e| e.app_build_id = AppBuildId(8)),
            with(&|e| e.viewport.width = 852.0),
            with(&|e| e.viewport.height = 393.0),
            with(&|e| (e.viewport.width, e.viewport.height) = (852.0, 393.0)),
            with(&|e| e.viewport.scale_factor = 2.0),
            with(&|e| e.text_scale = 1.12),
            with(&|e| e.color_scheme = Some(ColorScheme::Dark)),
            with(&|e| e.color_scheme = None),
            with(&|e| e.right_to_left = true),
            with(&|e| e.locale = "ar-EG".into()),
            with(&|e| e.locale = String::new()),
            with(&|e| e.launch_props_hash = hash(&[("title", "B")])),
            with(&|e| e.launch_props_hash = 0),
        ];
        for (i, a) in variants.iter().enumerate() {
            assert_eq!(a.table_schema_hash, variants[0].table_schema_hash);
            for (j, b) in variants.iter().enumerate().skip(i + 1) {
                assert_ne!(a, b, "variants {i} and {j} share a key");
            }
        }
        assert_eq!(base().meta(), base().meta());
    }

    #[test]
    fn rounding_noise_and_garbage_do_not_split_the_key() {
        let key = base().env_hash();
        let mut e = base();
        e.viewport = Viewport { width: 393.2, height: 851.8, scale_factor: 3.001 };
        e.text_scale = 1.0002;
        assert_eq!(e.env_hash(), key);
        for bad in [f32::NAN, f32::INFINITY, -1.0, 0.0] {
            e.viewport.scale_factor = bad;
            e.text_scale = bad;
            let garbage = e.env_hash();
            (e.viewport.scale_factor, e.text_scale) = (1.0, 1.0);
            assert_eq!(e.env_hash(), garbage, "{bad} counts as 1");
        }
    }

    #[test]
    fn only_the_window_a_launch_opens_is_worth_saving() {
        let e = base();
        let now = |width, height, scale_factor| e.opens_as(Viewport { width, height, scale_factor });
        assert!(now(393.0, 852.0, 3.0) && now(393.3, 852.0, 3.0));
        assert!(!now(500.0, 852.0, 3.0), "resized");
        assert!(!now(393.0, 852.0, 2.0), "moved to another display");
    }

    /// The runtime is part of every id. Its parts cannot be exchanged in a test, so this pins that
    /// they are fed at all and are stable within one process.
    #[test]
    fn the_runtime_is_part_of_the_build() {
        let digest = |with_runtime: bool| {
            let mut h = Xxh64Hasher::new(BUILD_SEED);
            if with_runtime {
                update_runtime(&mut h);
            }
            h.digest()
        };
        assert_ne!(digest(true), digest(false));
        assert_eq!(digest(true), digest(true));
        let exe = std::env::current_exe().unwrap();
        let mut h = Xxh64Hasher::new(BUILD_SEED);
        update_runtime(&mut h);
        update_file(&mut h, &exe).unwrap();
        update_field(&mut h, b"1.0");
        assert_eq!(AppBuildId::of_binary(&exe, "1.0").unwrap(), AppBuildId(h.digest()));
    }

    #[test]
    fn launch_props_hash_ignores_order_only() {
        assert_eq!(hash(&[]), 0);
        assert_eq!(hash(&[("a", "1"), ("b", "2")]), hash(&[("b", "2"), ("a", "1")]));
        let distinct = [
            hash(&[("a", "1")]),
            hash(&[("a", "1"), ("b", "2")]),
            hash(&[("a", "2"), ("b", "1")]),
            hash(&[("ab", "12")]),
            hash(&[("a", "b12")]),
            hash(&[("a", "")]),
        ];
        for (i, a) in distinct.iter().enumerate() {
            assert!(!distinct[i + 1..].contains(a), "{i}");
        }
        let (text, number) = (str_value("1"), NvValue::i64(1));
        // SAFETY: both values outlive the calls.
        let one = |v| launch_props_hash([("a", unsafe { NvValueRef::from_raw(v) })]).unwrap();
        assert_ne!(one(&text), one(&number), "the type of a value counts");
    }

    #[test]
    fn a_build_is_its_file_and_its_version() {
        let dir = std::env::temp_dir().join(format!("nv_frame0_build_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.dylib"), dir.join("b.dylib"));
        let at = |secs| UNIX_EPOCH + std::time::Duration::from_secs(secs);
        let write = |p: &Path, bytes: &[u8], secs: u64| {
            std::fs::write(p, bytes).unwrap();
            std::fs::File::options().write(true).open(p).unwrap().set_modified(at(secs)).unwrap();
        };
        write(&a, b"one", 1_000);
        write(&b, b"one", 1_000);
        let id = AppBuildId::of_binary(&a, "1.0").unwrap();
        assert_eq!(AppBuildId::of_binary(&a, "1.0").unwrap(), id);
        assert_ne!(AppBuildId::of_binary(&a, "1.1").unwrap(), id, "version");
        assert_ne!(AppBuildId::of_binary(&b, "1.0").unwrap(), id, "path");
        write(&a, b"one", 1_001);
        assert_ne!(AppBuildId::of_binary(&a, "1.0").unwrap(), id, "modification time");
        write(&a, b"four", 1_000);
        assert_ne!(AppBuildId::of_binary(&a, "1.0").unwrap(), id, "size");
        assert!(AppBuildId::of_binary(&dir.join("gone"), "1.0").is_err(), "no file, no identity");
        assert_eq!(AppBuildId::of_binary_with_ota_release(&a, "1.0", None).unwrap(), AppBuildId::of_binary(&a, "1.0").unwrap());
        let ota_a = AppBuildId::of_binary_with_ota_release(&a, "1.0", Some("a:ota-1.1.0:2")).unwrap();
        let ota_b = AppBuildId::of_binary_with_ota_release(&a, "1.0", Some("b:ota-1.2.0:3")).unwrap();
        assert_ne!(ota_a, AppBuildId::of_binary(&a, "1.0").unwrap(), "active OTA release invalidates frame0");
        assert_ne!(ota_a, ota_b, "different OTA releases produce distinct frame0 keys");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
