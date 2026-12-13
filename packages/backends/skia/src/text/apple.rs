//! macOS fast system-font seeding (<5 ms) and CoreText on-demand script/family fallback loader.
//!
//! Avoids both `fontdb::Database::load_system_fonts()` (~240 ms crawl of ~800 faces) and cold
//! `fontd` XPC stalls by loading the canonical SIP-protected UI sans/mono/serif font files
//! directly (~4 files, ~10 faces) with CoreText `CTFontCreateUIFontForLanguage` fallback if any
//! file moves on a future macOS release, then resolving CJK/complex scripts, color emoji, and
//! explicit CSS `font-family` names on demand via fast path probes + CoreText.

use std::collections::{HashMap, HashSet};
use std::ffi::{c_void, CStr};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use cosmic_text::{fontdb, Fallback, FontSystem};
use unicode_script::{Script, UnicodeScript};

use super::fallback::{classify_cjk_locale, han_fallback_for, CjkLocale, NvPlatformFallback};

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type CFURLRef = *const c_void;
type CFArrayRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFSetRef = *const c_void;
type CTFontRef = *const c_void;
type CTFontDescriptorRef = *const c_void;

#[repr(C)]
struct CFRange {
    location: isize,
    length: isize,
}

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_CT_FONT_UI_FONT_USER_FIXED_PITCH: u32 = 1;
const K_CT_FONT_UI_FONT_SYSTEM: u32 = 2;
const K_CT_FONT_TRAIT_ITALIC: u32 = 1 << 0;

#[link(name = "CoreText", kind = "framework")]
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCTFontURLAttribute: CFStringRef;
    static kCTFontFamilyNameAttribute: CFStringRef;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;

    fn CFRelease(cf: CFTypeRef);
    fn CFStringCreateWithBytes(alloc: CFTypeRef, bytes: *const u8, num_bytes: isize, encoding: u32, is_ext: bool) -> CFStringRef;
    fn CFStringGetLength(the_string: CFStringRef) -> isize;
    fn CFURLGetFileSystemRepresentation(url: CFURLRef, resolve: bool, buffer: *mut u8, max_buf_len: isize) -> bool;
    fn CFDictionaryCreate(alloc: CFTypeRef, keys: *const CFTypeRef, values: *const CFTypeRef, num_values: isize, key_cb: *const c_void, val_cb: *const c_void) -> *mut c_void;
    fn CFArrayGetCount(the_array: CFArrayRef) -> isize;
    fn CFArrayGetValueAtIndex(the_array: CFArrayRef, idx: isize) -> CFTypeRef;
    fn CTFontCreateUIFontForLanguage(ui_type: u32, size: f64, language: CFStringRef) -> CTFontRef;
    fn CTFontCreateCopyWithSymbolicTraits(font: CTFontRef, size: f64, matrix: *const c_void, val: u32, mask: u32) -> CTFontRef;
    fn CTFontCreateWithName(name: CFStringRef, size: f64, matrix: *const c_void) -> CTFontRef;
    fn CTFontCreateForString(current_font: CTFontRef, string: CFStringRef, range: CFRange) -> CTFontRef;
    fn CTFontCopyAttribute(font: CTFontRef, attribute: CFStringRef) -> CFTypeRef;
    fn CTFontDescriptorCreateWithAttributes(attributes: CFDictionaryRef) -> CTFontDescriptorRef;
    fn CTFontDescriptorCreateMatchingFontDescriptors(descriptor: CTFontDescriptorRef, mandatory: CFSetRef) -> CFArrayRef;
    fn CTFontDescriptorCopyAttribute(descriptor: CTFontDescriptorRef, attribute: CFStringRef) -> CFTypeRef;
}

/// RAII wrapper ensuring every owned CoreFoundation / CoreText object is released once.
struct CfRef(CFTypeRef);

impl CfRef {
    #[inline]
    fn new(ptr: CFTypeRef) -> Option<Self> { (!ptr.is_null()).then_some(Self(ptr)) }
    #[inline]
    fn as_ptr(&self) -> CFTypeRef { self.0 }
}

impl Drop for CfRef {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a non-null owned CF object created/copied via CoreFoundation/CoreText.
        unsafe { CFRelease(self.0) };
    }
}

fn make_cf_string(s: &str) -> Option<CfRef> {
    // SAFETY: `s.as_ptr()` is valid UTF-8 for `s.len()` bytes; CoreFoundation copies the bytes.
    CfRef::new(unsafe {
        CFStringCreateWithBytes(
            std::ptr::null(),
            s.as_ptr(),
            s.len() as isize,
            K_CF_STRING_ENCODING_UTF8,
            false,
        )
    })
}

fn cf_url_to_path(url: CFURLRef) -> Option<PathBuf> {
    if url.is_null() { return None; }
    let mut buf = [0u8; 2048];
    // SAFETY: `url` is a valid CFURLRef; `buf` holds up to 2048 NUL-terminated bytes.
    if !unsafe { CFURLGetFileSystemRepresentation(url, true, buf.as_mut_ptr(), buf.len() as isize) } {
        return None;
    }
    let s = CStr::from_bytes_until_nul(&buf).ok()?.to_str().ok()?;
    (!s.is_empty()).then(|| PathBuf::from(s))
}

fn ct_font_path(font: CTFontRef) -> Option<PathBuf> {
    if font.is_null() { return None; }
    // SAFETY: `font` is a valid CTFontRef; `kCTFontURLAttribute` is a CoreText global CFStringRef.
    let url = CfRef::new(unsafe { CTFontCopyAttribute(font, kCTFontURLAttribute) })?;
    cf_url_to_path(url.as_ptr())
}

fn ct_descriptor_path(desc: CTFontDescriptorRef) -> Option<PathBuf> {
    if desc.is_null() { return None; }
    // SAFETY: `desc` is a valid CTFontDescriptorRef.
    let url = CfRef::new(unsafe { CTFontDescriptorCopyAttribute(desc, kCTFontURLAttribute) })?;
    cf_url_to_path(url.as_ptr())
}

/// Well-known SIP-protected macOS system font paths checked before touching `fontd` XPC.
/// If a file is absent on a future macOS release, resolution falls back seamlessly to CoreText.
fn known_system_family_path(family: &str) -> Option<&'static Path> {
    const KNOWN: &[(&str, &str)] = &[
        ("Apple Color Emoji", "/System/Library/Fonts/Apple Color Emoji.ttc"),
        ("PingFang SC", "/System/Library/PrivateFrameworks/FontServices.framework/Resources/Reserved/PingFangUI.ttc"),
        ("PingFang TC", "/System/Library/PrivateFrameworks/FontServices.framework/Resources/Reserved/PingFangUI.ttc"),
        ("PingFang HK", "/System/Library/PrivateFrameworks/FontServices.framework/Resources/Reserved/PingFangUI.ttc"),
        ("Apple SD Gothic Neo", "/System/Library/Fonts/AppleSDGothicNeo.ttc"),
        ("Geeza Pro", "/System/Library/Fonts/GeezaPro.ttc"),
        ("Arial Hebrew", "/System/Library/Fonts/ArialHB.ttc"),
        ("Devanagari Sangam MN", "/System/Library/Fonts/Supplemental/Devanagari Sangam MN.ttc"),
        ("Thonburi", "/System/Library/Fonts/Supplemental/Thonburi.ttc"),
        ("Hiragino Sans GB", "/System/Library/Fonts/Hiragino Sans GB.ttc"),
        ("Helvetica Neue", "/System/Library/Fonts/HelveticaNeue.ttc"),
        ("Helvetica", "/System/Library/Fonts/Helvetica.ttc"),
        ("Menlo", "/System/Library/Fonts/Menlo.ttc"),
        ("Times", "/System/Library/Fonts/Times.ttc"),
    ];
    KNOWN.iter().find_map(|&(name, path)| {
        family.eq_ignore_ascii_case(name).then(|| Path::new(path)).filter(|p| p.exists())
    })
}

/// Resolves all font file paths for a macOS font family name via fast known-path lookup or
/// CoreText descriptor matching, cached process-wide across all `CosmicTextEngine` instances.
pub(crate) fn resolve_family_paths(family: &str) -> Vec<PathBuf> {
    static CACHE: OnceLock<Mutex<HashMap<String, Vec<PathBuf>>>> = OnceLock::new();
    let trimmed = family.trim();
    if trimmed.is_empty() { return Vec::new(); }
    if let Some(p) = known_system_family_path(trimmed) {
        return vec![p.to_path_buf()];
    }
    let key = trimmed.to_ascii_lowercase();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(hit) = guard.get(&key)
    {
        return hit.clone();
    }
    let resolved = query_coretext_family_paths(trimmed);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(key, resolved.clone());
    }
    resolved
}

fn query_coretext_family_paths(family: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let Some(cf_name) = make_cf_string(family) else { return paths; };
    // SAFETY: Valid CFString key/value pair passed to `CFDictionaryCreate` with standard CF callbacks.
    let dict = CfRef::new(unsafe {
        let (keys, vals) = ([kCTFontFamilyNameAttribute], [cf_name.as_ptr()]);
        CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            vals.as_ptr(),
            1,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        )
        .cast_const()
    });
    if let Some(dict) = dict {
        // SAFETY: `dict` is a valid CFDictionaryRef of CTFont attributes; CoreText returns owned
        // descriptor & matching array objects released via `CfRef`.
        let arr = unsafe {
            CfRef::new(CTFontDescriptorCreateWithAttributes(dict.as_ptr())).and_then(|desc| {
                CfRef::new(CTFontDescriptorCreateMatchingFontDescriptors(
                    desc.as_ptr(),
                    std::ptr::null(),
                ))
            })
        };
        if let Some(arr) = arr {
            // SAFETY: `arr` is a valid CFArrayRef of borrowed CTFontDescriptorRef elements.
            let count = unsafe { CFArrayGetCount(arr.as_ptr()) };
            for i in 0..count {
                // SAFETY: `0 <= i < count` for `arr`.
                let item = unsafe { CFArrayGetValueAtIndex(arr.as_ptr(), i) };
                if let Some(p) = ct_descriptor_path(item)
                    && !paths.contains(&p)
                {
                    paths.push(p);
                }
            }
        }
    }
    if paths.is_empty()
        // SAFETY: `cf_name` is a valid CFStringRef.
        && let Some(font) = CfRef::new(unsafe { CTFontCreateWithName(cf_name.as_ptr(), 0.0, std::ptr::null()) })
        && let Some(p) = ct_font_path(font.as_ptr())
    {
        paths.push(p);
    }
    paths
}

fn resolve_char_path_via_coretext(ch: char) -> Option<PathBuf> {
    let mut utf8 = [0u8; 4];
    let cf_str = make_cf_string(ch.encode_utf8(&mut utf8))?;
    // SAFETY: Standard CoreText UI font + string lookup; all returned CF objects are RAII-released.
    let matched = unsafe {
        let base = CfRef::new(CTFontCreateUIFontForLanguage(
            K_CT_FONT_UI_FONT_SYSTEM,
            16.0,
            std::ptr::null(),
        ))?;
        let utf16_len = CFStringGetLength(cf_str.as_ptr());
        CfRef::new(CTFontCreateForString(
            base.as_ptr(),
            cf_str.as_ptr(),
            CFRange { location: 0, length: utf16_len },
        ))?
    };
    ct_font_path(matched.as_ptr())
}

fn load_file_and_primary_family(
    db: &mut fontdb::Database,
    loaded: &mut HashSet<PathBuf>,
    path: &Path,
) -> Option<String> {
    let before = db.len();
    if loaded.insert(path.to_path_buf()) {
        let _ = db.load_font_file(path);
    }
    if db.len() > before {
        return db.faces().skip(before).find_map(|f| f.families.first().map(|(n, _)| n.clone()));
    }
    db.faces().find_map(|f| match &f.source {
        fontdb::Source::File(p) | fontdb::Source::SharedFile(p, _) if p == path => {
            f.families.first().map(|(n, _)| n.clone())
        }
        _ => None,
    })
}

fn load_direct_or_coretext(
    db: &mut fontdb::Database,
    loaded: &mut HashSet<PathBuf>,
    direct_paths: &[&str],
    coretext_fallback: impl FnOnce() -> Vec<PathBuf>,
) -> Option<String> {
    let mut primary = None;
    for &raw in direct_paths {
        let p = Path::new(raw);
        if p.exists() {
            let fam = load_file_and_primary_family(db, loaded, p);
            if primary.is_none() {
                primary = fam;
            }
        }
    }
    if primary.is_some() {
        return primary;
    }
    for p in coretext_fallback() {
        let fam = load_file_and_primary_family(db, loaded, &p);
        if primary.is_none() {
            primary = fam;
        }
    }
    primary
}

/// Fast macOS cold font seed (<5 ms): loads only the core UI sans-serif (+ italic), monospace,
/// and serif system font files (direct SIP-protected paths with CoreText fallback).
pub(crate) fn seed_macos_core_fonts() -> fontdb::Database {
    let mut db = fontdb::Database::new();
    let mut loaded = HashSet::new();

    let sans_family = load_direct_or_coretext(
        &mut db,
        &mut loaded,
        &["/System/Library/Fonts/SFNS.ttf", "/System/Library/Fonts/SFNSItalic.ttf"],
        || {
            let mut out = Vec::new();
            // SAFETY: CoreText UI font lookup with NULL language (active OS UI font) + italic copy.
            let (base, ital) = unsafe {
                let base = CfRef::new(CTFontCreateUIFontForLanguage(
                    K_CT_FONT_UI_FONT_SYSTEM,
                    0.0,
                    std::ptr::null(),
                ));
                let ital = base.as_ref().and_then(|f| {
                    CfRef::new(CTFontCreateCopyWithSymbolicTraits(
                        f.as_ptr(),
                        0.0,
                        std::ptr::null(),
                        K_CT_FONT_TRAIT_ITALIC,
                        K_CT_FONT_TRAIT_ITALIC,
                    ))
                });
                (base, ital)
            };
            if let Some(f) = base && let Some(p) = ct_font_path(f.as_ptr()) { out.push(p); }
            if let Some(it) = ital && let Some(p) = ct_font_path(it.as_ptr()) { out.push(p); }
            out
        },
    );

    let mono_family = load_direct_or_coretext(
        &mut db,
        &mut loaded,
        &["/System/Library/Fonts/Menlo.ttc"],
        || {
            // SAFETY: CoreText fixed-pitch UI font lookup.
            CfRef::new(unsafe {
                CTFontCreateUIFontForLanguage(K_CT_FONT_UI_FONT_USER_FIXED_PITCH, 0.0, std::ptr::null())
            })
            .and_then(|f| ct_font_path(f.as_ptr()))
            .into_iter()
            .collect()
        },
    );

    let serif_family = load_direct_or_coretext(
        &mut db,
        &mut loaded,
        &["/System/Library/Fonts/Times.ttc"],
        || {
            make_cf_string("Times")
                // SAFETY: `cf` is a valid CFStringRef.
                .and_then(|cf| CfRef::new(unsafe { CTFontCreateWithName(cf.as_ptr(), 0.0, std::ptr::null()) }))
                .and_then(|f| ct_font_path(f.as_ptr()))
                .into_iter()
                .collect()
        },
    );

    if db.is_empty() {
        db.load_system_fonts();
    }
    db.set_sans_serif_family(sans_family.unwrap_or_else(|| String::from("System Font")));
    db.set_monospace_family(mono_family.unwrap_or_else(|| String::from("Menlo")));
    db.set_serif_family(serif_family.unwrap_or_else(|| String::from("Times")));
    db
}

const BIT_HAN_ZH_CN: u64 = 1 << 0;
const BIT_HAN_ZH_TW: u64 = 1 << 1;
const BIT_HAN_ZH_HK: u64 = 1 << 2;
const BIT_HAN_JA: u64 = 1 << 3;
const BIT_HAN_KO: u64 = 1 << 4;
const BIT_ARABIC: u64 = 1 << 5;
const BIT_HEBREW: u64 = 1 << 6;
const BIT_DEVANAGARI: u64 = 1 << 7;
const BIT_THAI: u64 = 1 << 8;
const BIT_EMOJI: u64 = 1 << 9;

#[inline]
fn cjk_bit(region: CjkLocale) -> u64 {
    match region {
        CjkLocale::ZhCn => BIT_HAN_ZH_CN,
        CjkLocale::ZhTw => BIT_HAN_ZH_TW,
        CjkLocale::ZhHk => BIT_HAN_ZH_HK,
        CjkLocale::Ja => BIT_HAN_JA,
        CjkLocale::Ko => BIT_HAN_KO,
    }
}

#[inline]
fn is_emoji_candidate(ch: char) -> bool {
    matches!(
        ch as u32,
        0x200D | 0x203C | 0x2049 | 0x2122 | 0x2139 | 0x2194..=0x21AA | 0x2300..=0x23FF
            | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0x3030 | 0x303D | 0x3297 | 0x3299
            | 0xFE0E..=0xFE0F | 0x1F000..=0x1FAFF | 0xE0020..=0xE007F
    )
}

#[inline]
fn is_generic_family_token(t: &str) -> bool {
    const GENERICS: &[&str] = &[
        "sans-serif", "system-ui", "-apple-system", "blinkmacsystemfont", "ui-sans-serif",
        "serif", "ui-serif", "monospace", "ui-monospace", "cursive", "fantasy",
    ];
    GENERICS.iter().any(|&g| t.eq_ignore_ascii_case(g))
}

#[inline]
fn unquote_token(raw: &str) -> &str {
    let t = raw.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
    {
        t[1..t.len() - 1].trim()
    } else {
        t
    }
}

#[inline]
fn db_has_family(db: &fontdb::Database, family: &str) -> bool {
    db.faces().any(|f| f.families.iter().any(|(n, _)| n.eq_ignore_ascii_case(family)))
}

/// Per-`CosmicTextEngine` on-demand CoreText font loader state (zero allocations on steady-state
/// ASCII or already-ensured scripts/families).
pub(crate) struct DemandFontState {
    enabled: bool,
    ensured_mask: u64,
    ensured_other_scripts: HashSet<Script>,
    loaded_paths: HashSet<PathBuf>,
    checked_families: Vec<String>,
}

impl DemandFontState {
    pub(crate) fn new(db: &fontdb::Database, enabled: bool) -> Self {
        let mut loaded_paths = HashSet::new();
        if enabled {
            for face in db.faces() {
                if let fontdb::Source::File(p) | fontdb::Source::SharedFile(p, _) = &face.source {
                    loaded_paths.insert(p.clone());
                }
            }
        }
        Self {
            enabled,
            ensured_mask: 0,
            ensured_other_scripts: HashSet::new(),
            loaded_paths,
            checked_families: Vec::new(),
        }
    }

    fn load_path_if_new(&mut self, fs: &mut FontSystem, path: PathBuf) -> bool {
        if !self.loaded_paths.insert(path.clone()) {
            return false;
        }
        let before = fs.db().len();
        let _ = fs.db_mut().load_font_file(&path);
        fs.db().len() > before
    }

    fn load_family_into_db(&mut self, fs: &mut FontSystem, family: &str) -> bool {
        let mut added = false;
        for path in resolve_family_paths(family) {
            added |= self.load_path_if_new(fs, path);
        }
        added
    }

    fn load_first_available_family(&mut self, fs: &mut FontSystem, candidates: &[&str]) -> bool {
        let mut added = false;
        for &fam in candidates {
            let paths = resolve_family_paths(fam);
            if paths.is_empty() { continue; }
            for path in paths {
                added |= self.load_path_if_new(fs, path);
            }
            if db_has_family(fs.db(), fam) {
                return added;
            }
        }
        added
    }

    pub(crate) fn ensure_css_family(&mut self, fs: &mut FontSystem, font_family: &str) -> bool {
        if !self.enabled || font_family.is_empty() { return false; }
        let mut added = false;
        for token in font_family.split(',').map(unquote_token).filter(|s| !s.is_empty()) {
            if is_generic_family_token(token) || db_has_family(fs.db(), token) {
                break;
            }
            if self.checked_families.iter().any(|s| s.eq_ignore_ascii_case(token)) {
                continue;
            }
            let loaded_any = self.load_family_into_db(fs, token);
            added |= loaded_any;
            self.checked_families.push(token.to_owned());
            if loaded_any && db_has_family(fs.db(), token) {
                break;
            }
        }
        added
    }

    pub(crate) fn ensure_text_scripts(&mut self, fs: &mut FontSystem, text: &str) -> bool {
        if !self.enabled || text.is_ascii() { return false; }
        let (mut needed, mut extra_len, mut han_region) = (0u64, 0usize, None);
        let mut extra_chars = [(Script::Unknown, '\0'); 4];

        for ch in text.chars() {
            if ch.is_ascii() { continue; }
            if is_emoji_candidate(ch) {
                needed |= BIT_EMOJI;
                continue;
            }
            match ch.script() {
                Script::Latin | Script::Common | Script::Inherited => {}
                Script::Han | Script::Bopomofo => {
                    let r = *han_region.get_or_insert_with(|| classify_cjk_locale(fs.locale()));
                    needed |= cjk_bit(r);
                }
                Script::Hiragana | Script::Katakana => needed |= BIT_HAN_JA,
                Script::Hangul => needed |= BIT_HAN_KO,
                Script::Arabic => needed |= BIT_ARABIC,
                Script::Hebrew => needed |= BIT_HEBREW,
                Script::Devanagari => needed |= BIT_DEVANAGARI,
                Script::Thai => needed |= BIT_THAI,
                other => {
                    if !self.ensured_other_scripts.contains(&other)
                        && extra_len < extra_chars.len()
                        && !extra_chars[..extra_len].iter().any(|(s, _)| *s == other)
                    {
                        extra_chars[extra_len] = (other, ch);
                        extra_len += 1;
                    }
                }
            }
        }

        let missing = needed & !self.ensured_mask;
        if missing == 0 && extra_len == 0 { return false; }

        let (mut added, fb) = (false, NvPlatformFallback);
        let jobs: [(u64, &[&str]); 10] = [
            (BIT_HAN_ZH_CN, han_fallback_for(CjkLocale::ZhCn)),
            (BIT_HAN_ZH_TW, han_fallback_for(CjkLocale::ZhTw)),
            (BIT_HAN_ZH_HK, han_fallback_for(CjkLocale::ZhHk)),
            (BIT_HAN_JA, han_fallback_for(CjkLocale::Ja)),
            (BIT_HAN_KO, han_fallback_for(CjkLocale::Ko)),
            (BIT_ARABIC, fb.script_fallback(Script::Arabic, "en-US")),
            (BIT_HEBREW, fb.script_fallback(Script::Hebrew, "en-US")),
            (BIT_DEVANAGARI, fb.script_fallback(Script::Devanagari, "en-US")),
            (BIT_THAI, fb.script_fallback(Script::Thai, "en-US")),
            (BIT_EMOJI, &["Apple Color Emoji"]),
        ];
        for (bit, candidates) in jobs {
            if missing & bit != 0 {
                added |= self.load_first_available_family(fs, candidates);
                self.ensured_mask |= bit;
            }
        }
        for &(script, ch) in &extra_chars[..extra_len] {
            if !self.ensured_other_scripts.insert(script) { continue; }
            let candidates = fb.script_fallback(script, fs.locale());
            if !candidates.is_empty() && self.load_first_available_family(fs, candidates) {
                added = true;
            } else if let Some(path) = resolve_char_path_via_coretext(ch) {
                added |= self.load_path_if_new(fs, path);
            }
        }
        added
    }

    #[inline]
    pub(crate) fn ensure_for_text_and_family(
        &mut self,
        fs: &mut FontSystem,
        text: &str,
        font_family: &str,
    ) -> bool {
        self.ensure_css_family(fs, font_family) | self.ensure_text_scripts(fs, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn macos_core_font_seed_is_fast_and_minimal() {
        let t0 = Instant::now();
        let db = seed_macos_core_fonts();
        let t_seed = t0.elapsed();
        let face_count = db.len();
        let mut fs = crate::text::fallback::make_font_system("en-US".to_string(), db);
        let t1 = Instant::now();
        crate::text::fallback::warm_font_system_fallbacks(&mut fs);
        let t_warm = t1.elapsed();
        eprintln!(
            "[apple-seed] seed={t_seed:?} warm={t_warm:?} faces={face_count} sans={:?} mono={:?} serif={:?}",
            fs.db().family_name(&fontdb::Family::SansSerif),
            fs.db().family_name(&fontdb::Family::Monospace),
            fs.db().family_name(&fontdb::Family::Serif),
        );
        assert!(face_count > 0 && face_count < 30, "expected minimal core seed (<30 faces), got {face_count}");
    }

    #[test]
    fn on_demand_coretext_resolves_css_families_and_rare_scripts() {
        use crate::text::{CosmicTextEngine, SkiaShapedRuns, TextAlign};
        use crate::text_cache::TextLayoutParams;

        let engine = CosmicTextEngine::new();
        let initial_faces = engine.loaded_font_count();
        assert!(initial_faces < 30, "fresh engine should start with minimal core seed, got {initial_faces}");

        // Explicit CSS font-family not in the core seed loads via CoreText on demand.
        let mut runs = SkiaShapedRuns::default();
        let params = TextLayoutParams::new(18.0, 400, TextAlign::Left, None, 0.0);
        assert!(engine.shape_for_skia_runs_with_family("Editorial", params, "Georgia, serif", &mut runs));
        assert!(!runs.glyphs.is_empty());
        assert!(runs.glyphs.iter().all(|g| g.glyph_id != 0));
        let fam = engine.face_family_name(runs.glyphs[0].font_id).unwrap_or_default();
        assert!(fam.eq_ignore_ascii_case("Georgia"), "expected Georgia on-demand via CoreText, got {fam:?}");

        // Rare script not in known_system_family_path resolves via CoreText CTFontCreateForString.
        assert!(engine.shape_for_skia_runs("Հայերեն ქართული", 18.0, 400, TextAlign::Left, None, 0.0, &mut runs));
        assert!(!runs.glyphs.is_empty());
        assert!(runs.glyphs.iter().all(|g| g.glyph_id != 0), "rare scripts must resolve without tofu");
        assert!(engine.loaded_font_count() > initial_faces);
    }
}
