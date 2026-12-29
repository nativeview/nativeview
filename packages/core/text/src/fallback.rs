//! Locale-aware CJK Han unification, cross-OS script fallback chains, installed-family generic
//! defaults, and single-scan process-wide system `fontdb` initialization for
//! [`crate::CosmicTextEngine`].

use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};

use cosmic_text::{fontdb, Attrs, Buffer, Fallback, Family, FontSystem, Metrics, PlatformFallback, Shaping, Wrap};
use unicode_script::Script;

use crate::face_weight::FaceWeights;
use crate::family::{resolve_css_font_family_with_overrides, GenericFamily, GenericFamilyOverrides};

/// Ordered Linux/Unix candidate families for `sans-serif` (fontconfig-typical preference order).
pub const LINUX_SANS_CANDIDATES: &[&str] = &[
    "Noto Sans",
    "DejaVu Sans",
    "Liberation Sans",
    "Ubuntu",
    "Cantarell",
    "FreeSans",
    "Nimbus Sans",
    "Droid Sans",
];

/// Ordered Linux/Unix candidate families for `monospace`.
pub const LINUX_MONO_CANDIDATES: &[&str] = &[
    "JetBrains Mono",
    "Noto Sans Mono",
    "DejaVu Sans Mono",
    "Liberation Mono",
    "Ubuntu Mono",
    "Hack",
    "Droid Sans Mono",
    "FreeMono",
];

/// Ordered Linux/Unix candidate families for `serif`.
pub const LINUX_SERIF_CANDIDATES: &[&str] = &[
    "Noto Serif",
    "DejaVu Serif",
    "Liberation Serif",
    "FreeSerif",
    "Nimbus Roman",
];

/// Ordered Windows candidate families for `sans-serif`.
pub const WINDOWS_SANS_CANDIDATES: &[&str] = &["Segoe UI", "Arial", "Tahoma"];
/// Ordered Windows candidate families for `monospace`.
pub const WINDOWS_MONO_CANDIDATES: &[&str] = &["Cascadia Mono", "Consolas", "Courier New"];
/// Ordered Windows candidate families for `serif`.
pub const WINDOWS_SERIF_CANDIDATES: &[&str] = &["Georgia", "Times New Roman", "Cambria"];

/// Ordered macOS candidate families for `sans-serif` / `system-ui`.
pub const MACOS_SANS_CANDIDATES: &[&str] =
    &["System Font", ".SF NS", "Helvetica Neue", "Helvetica", "Arial"];
/// Ordered macOS candidate families for `monospace`.
pub const MACOS_MONO_CANDIDATES: &[&str] = &["Menlo", "SF Mono", "Monaco", "Courier New"];
/// Ordered macOS candidate families for `serif`.
pub const MACOS_SERIF_CANDIDATES: &[&str] = &["Times", "Times New Roman", "Georgia"];

/// Ordered Android candidate families for `sans-serif`.
pub const ANDROID_SANS_CANDIDATES: &[&str] = &["Roboto", "Noto Sans", "Droid Sans"];
/// Ordered Android candidate families for `monospace`.
pub const ANDROID_MONO_CANDIDATES: &[&str] = &["Droid Sans Mono", "Roboto Mono", "Cutive Mono"];
/// Ordered Android candidate families for `serif`.
pub const ANDROID_SERIF_CANDIDATES: &[&str] = &["Noto Serif", "Droid Serif"];

/// Normalized CJK Han unification region derived from a BCP-47 locale tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CjkLocale { ZhCn, ZhTw, ZhHk, Ja, Ko }

/// Classifies a BCP-47 / POSIX locale tag (`-` or `_`, stripping `.charset`/`@modifier`, stopping
/// at BCP-47 singleton extensions, case-insensitive) into its CJK Han region (0-alloc).
pub(crate) fn classify_cjk_locale(locale: &str) -> CjkLocale {
    let base = locale.trim();
    let base = base.split(['.', '@']).next().unwrap_or(base);
    let mut parts = base.split(['-', '_']).filter(|s| !s.is_empty());
    let Some(lang) = parts.next() else { return CjkLocale::ZhCn; };
    if lang.eq_ignore_ascii_case("ja") || lang.eq_ignore_ascii_case("jpn") { return CjkLocale::Ja; }
    if lang.eq_ignore_ascii_case("ko") || lang.eq_ignore_ascii_case("kor") { return CjkLocale::Ko; }
    let mut is_yue = lang.eq_ignore_ascii_case("yue");
    if is_yue || lang.eq_ignore_ascii_case("zh") || lang.eq_ignore_ascii_case("zho") {
        let mut is_hant = false;
        for sub in parts {
            if sub.len() == 1 { break; }
            if sub.eq_ignore_ascii_case("yue") { is_yue = true; continue; }
            if sub.eq_ignore_ascii_case("hk") || sub.eq_ignore_ascii_case("mo") { return CjkLocale::ZhHk; }
            if sub.eq_ignore_ascii_case("tw") { return CjkLocale::ZhTw; }
            if sub.eq_ignore_ascii_case("hant") { is_hant = true; }
            else if sub.eq_ignore_ascii_case("cn") || sub.eq_ignore_ascii_case("sg") || sub.eq_ignore_ascii_case("hans") {
                return CjkLocale::ZhCn;
            }
        }
        return if is_yue { CjkLocale::ZhHk } else if is_hant { CjkLocale::ZhTw } else { CjkLocale::ZhCn };
    }
    CjkLocale::ZhCn
}

pub(crate) fn han_fallback_for(region: CjkLocale) -> &'static [&'static str] {
    #[cfg(target_os = "macos")]
    match region {
        CjkLocale::Ja => &["Hiragino Sans", "Hiragino Kaku Gothic ProN", "PingFang SC", "Hiragino Sans GB"],
        CjkLocale::Ko => &["Apple SD Gothic Neo", "AppleGothic", "PingFang SC"],
        CjkLocale::ZhHk => &["PingFang HK", "PingFang TC", "Heiti TC", "Songti TC", "Hiragino Sans GB", "PingFang SC"],
        CjkLocale::ZhTw => &["PingFang TC", "Heiti TC", "Songti TC", "Hiragino Sans GB", "PingFang SC"],
        CjkLocale::ZhCn => &["PingFang SC", "Hiragino Sans GB", "Heiti SC", "Songti SC"],
    }
    #[cfg(target_os = "windows")]
    match region {
        CjkLocale::Ja => &["Yu Gothic UI", "Yu Gothic", "Meiryo", "MS Gothic"],
        CjkLocale::Ko => &["Malgun Gothic", "Gulim"],
        CjkLocale::ZhHk => &["Microsoft JhengHei UI", "MingLiU_HKSCS", "Microsoft JhengHei"],
        CjkLocale::ZhTw => &["Microsoft JhengHei UI", "Microsoft JhengHei", "PMingLiU"],
        CjkLocale::ZhCn => &["Microsoft YaHei UI", "Microsoft YaHei", "SimSun"],
    }
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
    match region {
        CjkLocale::Ja => &["Noto Sans CJK JP", "Noto Sans JP", "IPAGothic", "VL Gothic", "Noto Sans CJK SC"],
        CjkLocale::Ko => &["Noto Sans CJK KR", "Noto Sans KR", "UnDotum", "NanumGothic", "Noto Sans CJK SC"],
        CjkLocale::ZhHk => &["Noto Sans CJK HK", "Noto Sans CJK TC", "Noto Sans TC", "Noto Sans CJK SC"],
        CjkLocale::ZhTw => &["Noto Sans CJK TC", "Noto Sans TC", "AR PL UMing TW", "Noto Sans CJK SC"],
        CjkLocale::ZhCn => &["Noto Sans CJK SC", "Noto Sans SC", "WenQuanYi Micro Hei", "Droid Sans Fallback"],
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", all(unix, not(target_os = "android")))))]
    { let _ = region; &[] }
}

/// Cross-OS font fallback extending [`PlatformFallback`] with BCP-47 CJK Han unification
/// (`zh-CN` / `zh-TW` / `zh-HK` / `ja` / `ko`) and multi-candidate Arabic/Hebrew/Devanagari/Thai chains.
#[derive(Debug, Default)]
pub(crate) struct NvPlatformFallback;

impl Fallback for NvPlatformFallback {
    fn common_fallback(&self) -> &[&'static str] { PlatformFallback.common_fallback() }
    fn forbidden_fallback(&self) -> &[&'static str] { PlatformFallback.forbidden_fallback() }

    fn script_fallback(&self, script: Script, locale: &str) -> &[&'static str] {
        match script {
            Script::Han | Script::Bopomofo => han_fallback_for(classify_cjk_locale(locale)),
            Script::Hiragana | Script::Katakana => han_fallback_for(CjkLocale::Ja),
            Script::Hangul => han_fallback_for(CjkLocale::Ko),
            #[cfg(target_os = "macos")]
            Script::Arabic => &["Geeza Pro", "Arial", "Baghdad"],
            #[cfg(target_os = "macos")]
            Script::Hebrew => &["Arial Hebrew", "SF Hebrew", "Arial"],
            #[cfg(target_os = "macos")]
            Script::Devanagari => &["Devanagari Sangam MN", "Kohinoor Devanagari", "ITF Devanagari"],
            #[cfg(target_os = "macos")]
            Script::Thai => &["Thonburi", "Ayuthaya"],
            #[cfg(target_os = "windows")]
            Script::Arabic => &["Segoe UI", "Tahoma", "Arial"],
            #[cfg(target_os = "windows")]
            Script::Hebrew => &["Segoe UI", "Arial", "Tahoma"],
            #[cfg(target_os = "windows")]
            Script::Devanagari => &["Nirmala UI", "Mangal"],
            #[cfg(target_os = "windows")]
            Script::Thai => &["Leelawadee UI", "Tahoma"],
            #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
            Script::Arabic => &["Noto Sans Arabic", "DejaVu Sans"],
            #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
            Script::Hebrew => &["Noto Sans Hebrew", "DejaVu Sans"],
            #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
            Script::Devanagari => &["Noto Sans Devanagari", "Lohit Devanagari"],
            #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
            Script::Thai => &["Noto Sans Thai", "Loma", "Garuda"],
            other => PlatformFallback.script_fallback(other, locale),
        }
    }
}

/// Picks the first family from `candidates` actually present in `db` (ASCII case-insensitive),
/// returning its canonical stored family name. When none of `candidates` are installed, falls
/// back to the first matching face (`prefer_monospaced`), or the first face in `db`.
pub fn select_installed_family(
    db: &fontdb::Database,
    candidates: &[&str],
    prefer_monospaced: bool,
) -> Option<String> {
    for &cand in candidates {
        if let Some(exact) = db.faces().find_map(|f| {
            f.families
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(cand))
                .map(|(n, _)| n.clone())
        }) {
            return Some(exact);
        }
    }
    if prefer_monospaced
        && let Some(mono) = db
            .faces()
            .filter(|f| f.monospaced)
            .find_map(|f| f.families.first().map(|(n, _)| n.clone()))
    {
        return Some(mono);
    }
    if !prefer_monospaced
        && let Some(prop) = db
            .faces()
            .filter(|f| !f.monospaced)
            .find_map(|f| f.families.first().map(|(n, _)| n.clone()))
    {
        return Some(prop);
    }
    db.faces()
        .find_map(|f| f.families.first().map(|(n, _)| n.clone()))
}

/// Binds `db`'s generic `sans-serif`, `monospace`, and `serif` families strictly from families
/// installed in `db` according to ordered candidate preference lists. Never installs a missing
/// family name.
pub fn apply_installed_generic_families(
    db: &mut fontdb::Database,
    sans_candidates: &[&str],
    mono_candidates: &[&str],
    serif_candidates: &[&str],
) {
    if let Some(sans) = select_installed_family(db, sans_candidates, false) {
        db.set_sans_serif_family(sans);
    }
    if let Some(mono) = select_installed_family(db, mono_candidates, true) {
        db.set_monospace_family(mono);
    }
    if let Some(serif) = select_installed_family(db, serif_candidates, false) {
        db.set_serif_family(serif);
    }
}

/// Applies Linux/Unix ordered generic family defaults from the faces installed in `db`.
pub fn apply_linux_generic_families(db: &mut fontdb::Database) {
    apply_installed_generic_families(
        db,
        LINUX_SANS_CANDIDATES,
        LINUX_MONO_CANDIDATES,
        LINUX_SERIF_CANDIDATES,
    );
}

pub(crate) fn apply_default_generic_families(db: &mut fontdb::Database) {
    #[cfg(target_os = "macos")]
    apply_installed_generic_families(
        db,
        MACOS_SANS_CANDIDATES,
        MACOS_MONO_CANDIDATES,
        MACOS_SERIF_CANDIDATES,
    );
    #[cfg(target_os = "windows")]
    apply_installed_generic_families(
        db,
        WINDOWS_SANS_CANDIDATES,
        WINDOWS_MONO_CANDIDATES,
        WINDOWS_SERIF_CANDIDATES,
    );
    #[cfg(target_os = "android")]
    apply_installed_generic_families(
        db,
        ANDROID_SANS_CANDIDATES,
        ANDROID_MONO_CANDIDATES,
        ANDROID_SERIF_CANDIDATES,
    );
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "android")))]
    apply_linux_generic_families(db);
}

static SYSTEM_FONT_SCAN_COUNT: AtomicUsize = AtomicUsize::new(0);

/// Scans OS system fonts directly into a `fontdb::Database` without constructing a throwaway
/// `FontSystem` or retaining a permanent duplicate `fontdb::Database` copy.
///
/// On macOS, seeds only the CoreText default UI sans-serif, monospace, and serif font files (~4
/// files) instead of crawling ~800+ system faces on disk; missing scripts, emoji, and CSS families
/// resolve on demand via CoreText (`apple/mod.rs`).
///
/// On non-macOS platforms, seeds all weights/styles of the core UI font families immediately so
/// cold startup never blocks the main thread on a full `load_system_fonts()` crawl, returning
/// `true` for `needs_async_full_scan` so the caller can complete the full scan in the background.
pub(crate) fn scan_system_locale_and_db() -> (String, fontdb::Database, bool) {
    let locale = sys_locale::get_locale().unwrap_or_else(|| String::from("en-US"));
    #[cfg(target_os = "macos")]
    let (db, needs_async_full_scan) = (crate::apple::seed_macos_core_fonts(), false);
    #[cfg(not(target_os = "macos"))]
    let (db, needs_async_full_scan) = {
        let mut db = fontdb::Database::new();
        // A scan that finishes in the middle of a test changes what it measures.
        let seeded = !cfg!(any(test, feature = "test-hooks")) && seed_non_macos_core_fonts(&mut db);
        if !seeded {
            db.load_system_fonts();
        }
        apply_default_generic_families(&mut db);
        (db, seeded)
    };
    SYSTEM_FONT_SCAN_COUNT.fetch_add(1, Ordering::Release);
    (locale, db, needs_async_full_scan)
}

/// Appends every OS system face that `db` does not already hold (matched by file path and
/// collection index), so upgrading a seeded database never registers a seeded face twice.
pub(crate) fn merge_system_fonts(db: &mut fontdb::Database) {
    fn file_key(face: &fontdb::FaceInfo) -> Option<(&std::path::Path, u32)> {
        match &face.source {
            fontdb::Source::File(p) | fontdb::Source::SharedFile(p, _) => Some((p.as_path(), face.index)),
            fontdb::Source::Binary(_) => None,
        }
    }
    let mut scan = fontdb::Database::new();
    scan.load_system_fonts();
    let existing: std::collections::HashSet<(std::path::PathBuf, u32)> = db
        .faces()
        .filter_map(file_key)
        .map(|(p, i)| (p.to_path_buf(), i))
        .collect();
    for face in scan.faces() {
        if file_key(face).is_none_or(|(p, i)| !existing.contains(&(p.to_path_buf(), i))) {
            db.push_face_info(face.clone());
        }
    }
}

/// Synchronously loads the complete OS font database and applies installed generic family defaults.
pub(crate) fn load_full_system_font_db() -> fontdb::Database {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    apply_default_generic_families(&mut db);
    db
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn seed_non_macos_core_fonts(db: &mut fontdb::Database) -> bool {
    #[cfg(target_os = "windows")]
    const CANDIDATES: &[&str] = &[
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "C:\\Windows\\Fonts\\segoeuib.ttf",
        "C:\\Windows\\Fonts\\segoeuii.ttf",
        "C:\\Windows\\Fonts\\segoeuiz.ttf",
        "C:\\Windows\\Fonts\\seguisb.ttf",
        "C:\\Windows\\Fonts\\seguisbi.ttf",
        "C:\\Windows\\Fonts\\arial.ttf",
        "C:\\Windows\\Fonts\\arialbd.ttf",
        "C:\\Windows\\Fonts\\ariali.ttf",
        "C:\\Windows\\Fonts\\arialbi.ttf",
        "C:\\Windows\\Fonts\\consola.ttf",
        "C:\\Windows\\Fonts\\consolab.ttf",
        "C:\\Windows\\Fonts\\consolai.ttf",
        "C:\\Windows\\Fonts\\consolaz.ttf",
    ];
    #[cfg(target_os = "android")]
    const CANDIDATES: &[&str] = &[
        "/system/fonts/Roboto-Regular.ttf",
        "/system/fonts/Roboto-Medium.ttf",
        "/system/fonts/Roboto-Bold.ttf",
        "/system/fonts/Roboto-Italic.ttf",
        "/system/fonts/Roboto-BoldItalic.ttf",
        "/system/fonts/DroidSansMono.ttf",
    ];
    #[cfg(not(any(target_os = "windows", target_os = "android")))]
    const CANDIDATES: &[&str] = &[
        // Noto Sans (all standard weights & italics)
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Medium.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-SemiBold.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Italic.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-BoldItalic.ttf",
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/noto/NotoSans-Medium.ttf",
        "/usr/share/fonts/noto/NotoSans-SemiBold.ttf",
        "/usr/share/fonts/noto/NotoSans-Bold.ttf",
        // DejaVu Sans (all weights & obliques)
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Oblique.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-BoldOblique.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/TTF/DejaVuSans-Oblique.ttf",
        "/usr/share/fonts/TTF/DejaVuSans-BoldOblique.ttf",
        // Liberation Sans
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Italic.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-BoldItalic.ttf",
        "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/liberation/LiberationSans-Bold.ttf",
        // Ubuntu
        "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
        "/usr/share/fonts/truetype/ubuntu/Ubuntu-M.ttf",
        "/usr/share/fonts/truetype/ubuntu/Ubuntu-B.ttf",
        "/usr/share/fonts/truetype/ubuntu/Ubuntu-RI.ttf",
        "/usr/share/fonts/truetype/ubuntu/Ubuntu-BI.ttf",
        // DejaVu Sans Mono & Liberation Mono
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Oblique.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-BoldOblique.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono-Bold.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationMono-Bold.ttf",
        // DejaVu Serif
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Italic.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif-BoldItalic.ttf",
    ];
    for path in CANDIDATES {
        let p = std::path::Path::new(path);
        if p.is_file() {
            let _ = db.load_font_file(p);
        }
    }
    !db.is_empty()
}

#[inline]
pub(crate) fn system_font_scan_count() -> usize {
    SYSTEM_FONT_SCAN_COUNT.load(Ordering::Acquire)
}

#[inline]
pub(crate) fn make_font_system(locale: String, db: fontdb::Database) -> FontSystem {
    FontSystem::new_with_locale_and_db_and_fallback(locale, db, NvPlatformFallback)
}

/// Wraps `FontSystem` with runtime generic-family overrides and optional macOS CoreText
/// on-demand font resolution state under the same mutex (zero extra lock acquisitions).
pub(crate) struct FontSystemSlot {
    pub(crate) fs: FontSystem,
    pub(crate) variations: crate::variations::Variations,
    pub(crate) generic_overrides: GenericFamilyOverrides,
    pub(crate) face_weights: RefCell<FaceWeights>,
    #[cfg(target_os = "macos")]
    demand: crate::apple::DemandFontState,
}

impl FontSystemSlot {
    pub(crate) fn new(fs: FontSystem, allow_system_demand: bool) -> Self {
        #[cfg(target_os = "macos")]
        let demand = crate::apple::DemandFontState::new(fs.db(), allow_system_demand);
        #[cfg(not(target_os = "macos"))]
        let _ = allow_system_demand;
        Self {
            fs,
            generic_overrides: GenericFamilyOverrides::EMPTY,
            face_weights: RefCell::default(),
            variations: Default::default(),
            #[cfg(target_os = "macos")]
            demand,
        }
    }

    #[inline]
    pub(crate) fn resolve_css_family<'a>(&'a self, raw: &'a str) -> Family<'a> {
        resolve_css_font_family_with_overrides(self.fs.db(), &self.generic_overrides, raw)
    }

    pub(crate) fn apply_generic_override_to_db(&mut self, generic: GenericFamily, name: &str) {
        if name.is_empty() {
            return;
        }
        match generic {
            GenericFamily::SansSerif => self.fs.db_mut().set_sans_serif_family(name),
            GenericFamily::SystemUi => {
                if self.generic_overrides.get(GenericFamily::SansSerif).is_none() {
                    self.fs.db_mut().set_sans_serif_family(name);
                }
            }
            GenericFamily::Serif => self.fs.db_mut().set_serif_family(name),
            GenericFamily::Monospace => self.fs.db_mut().set_monospace_family(name),
            GenericFamily::UiMonospace => {
                if self.generic_overrides.get(GenericFamily::Monospace).is_none() {
                    self.fs.db_mut().set_monospace_family(name);
                }
            }
            GenericFamily::Cursive => self.fs.db_mut().set_cursive_family(name),
            GenericFamily::Fantasy => self.fs.db_mut().set_fantasy_family(name),
        }
    }

    pub(crate) fn reapply_generic_overrides(&mut self) {
        let overrides = self.generic_overrides.clone();
        for g in [
            GenericFamily::SansSerif,
            GenericFamily::SystemUi,
            GenericFamily::Serif,
            GenericFamily::Monospace,
            GenericFamily::UiMonospace,
            GenericFamily::Cursive,
            GenericFamily::Fantasy,
        ] {
            if let Some(name) = overrides.get(g) {
                self.apply_generic_override_to_db(g, name);
            }
        }
    }

    #[inline]
    pub(crate) fn ensure_fonts_for_text(&mut self, text: &str, font_family: &str) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.demand.ensure_for_text_and_family(
                &mut self.fs,
                &self.generic_overrides,
                text,
                font_family,
            )
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (text, font_family);
            false
        }
    }
}

impl std::ops::Deref for FontSystemSlot {
    type Target = FontSystem;
    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.fs
    }
}

impl std::ops::DerefMut for FontSystemSlot {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.fs
    }
}

/// Primes default sans-serif `FontMatchKey` ordering without paging in large color emoji bitmaps.
pub(crate) fn warm_font_system_fallbacks(fs: &mut FontSystem) {
    if fs.db().is_empty() { return; }
    let mut buf = Buffer::new_empty(Metrics::new(16.0, 21.6));
    buf.set_wrap(Wrap::None);
    buf.set_text("Aa", &Attrs::new().family(Family::SansSerif), Shaping::Advanced, None);
    buf.shape_until_scroll(fs, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_system_fonts_never_duplicates_seeded_faces() {
        let mut probe = fontdb::Database::new();
        probe.load_system_fonts();
        let Some(path) = probe.faces().find_map(|f| match &f.source {
            fontdb::Source::File(p) | fontdb::Source::SharedFile(p, _) => Some(p.clone()),
            fontdb::Source::Binary(_) => None,
        }) else {
            return; // Host without file-backed system fonts.
        };
        let mut db = fontdb::Database::new();
        db.load_font_file(&path).expect("seed face");
        let seeded = db.len();
        assert!(seeded > 0);
        merge_system_fonts(&mut db);
        assert_eq!(db.len(), probe.len(), "merged DB must hold each system face exactly once");
        let mut seen = std::collections::HashSet::new();
        for face in db.faces() {
            if let fontdb::Source::File(p) | fontdb::Source::SharedFile(p, _) = &face.source {
                assert!(seen.insert((p.clone(), face.index)), "duplicate face {p:?}#{}", face.index);
            }
        }
    }

    #[test]
    fn classify_cjk_locale_handles_bcp47_regions_scripts_and_separators() {
        for tag in [
            "zh", "zh-CN", "zh_CN", "zh_CN.UTF-8", "zh-Hans", "zh-Hans-CN", "zh-SG",
            "zh-x-hk", "zh-u-ca-tw", "zh-CN-u-rg-hkzzzz", "yue-Hans", "yue-CN", "yue-SG",
            "en-US", "", "  ",
        ] {
            assert_eq!(classify_cjk_locale(tag), CjkLocale::ZhCn, "tag={tag:?}");
        }
        for tag in [
            "zh-TW", "zh_TW", "zh_TW.UTF-8", "zh_TW.UTF-8@euro", "zh-Hant", "zh-Hant-TW",
            "ZH-hant", "zh-Hant-x-cn", "yue-TW", "yue-Hant-TW",
        ] {
            assert_eq!(classify_cjk_locale(tag), CjkLocale::ZhTw, "tag={tag:?}");
        }
        for tag in [
            "zh-HK", "zh_HK", "zh_HK.UTF-8", "zh-Hant-HK", "zh-MO",
            "yue", "yue-HK", "yue_HK.UTF-8", "yue-Hant", "yue-Hant-HK", "zh-yue",
        ] {
            assert_eq!(classify_cjk_locale(tag), CjkLocale::ZhHk, "tag={tag:?}");
        }
        for tag in ["ja", "ja.UTF-8", "ja-JP", "ja_JP", "ja_JP.UTF-8@euro", "JA-Jpan-JP", "jpn"] {
            assert_eq!(classify_cjk_locale(tag), CjkLocale::Ja, "tag={tag:?}");
        }
        for tag in ["ko", "ko@modifier", "ko-KR", "ko_KR", "ko_KR.UTF-8", "KO-Kore-KR", "kor"] {
            assert_eq!(classify_cjk_locale(tag), CjkLocale::Ko, "tag={tag:?}");
        }
    }

    #[test]
    fn script_fallback_returns_non_empty_chains_for_cjk_and_complex_scripts() {
        let fb = NvPlatformFallback;
        for locale in ["zh-CN", "zh-TW", "zh-HK", "ja-JP", "ko-KR"] {
            assert!(!fb.script_fallback(Script::Han, locale).is_empty(), "Han/{locale}");
        }
        for script in [
            Script::Hiragana, Script::Katakana, Script::Hangul,
            Script::Arabic, Script::Hebrew, Script::Devanagari, Script::Thai,
        ] {
            assert!(!fb.script_fallback(script, "en-US").is_empty(), "{script:?}");
        }
    }
}
