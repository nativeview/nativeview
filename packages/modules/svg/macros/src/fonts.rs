//! The fonts `<text>` is drawn with: the `[[web.fonts]]` an app declares in its `nativeview.toml`.
//!
//! Text becomes outlines on the build host, so every platform shows the same glyphs. The fonts of
//! the build machine are never used, because the picture would then depend on where it was built.
//! A family or a character that no declared font has is an error instead of an empty box.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use serde::Deserialize;
use usvg::{Font, FontData, FontFamily, FontKey, FontResolver, FontStyle};

const MANIFEST: &str = "nativeview.toml";

/// The part of `nativeview.toml` that names font files. The CLI validates the whole file.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Manifest {
    web: WebSection,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct WebSection {
    root: Option<PathBuf>,
    fonts: Vec<FontEntry>,
}

#[derive(Deserialize)]
struct FontEntry {
    family: String,
    path: PathBuf,
    weight: Option<String>,
    style: Option<String>,
    unicode_range: Option<String>,
}

struct Face {
    family: String,
    weight: RangeInclusive<u16>,
    italic: bool,
    /// The characters a browser would use this face for, or all.
    unicode_range: Option<Vec<RangeInclusive<u32>>>,
    path: PathBuf,
    data: Arc<[u8]>,
}

impl Face {
    fn load(entry: FontEntry, dir: &Path, web_root: &Path) -> Result<Self, String> {
        let in_root = web_root.join(&entry.path);
        let path = if in_root.is_file() { in_root } else { dir.join(&entry.path) };
        let named = |reason: String| format!("{}: {reason}", path.display());
        let bytes = std::fs::read(&path).map_err(|e| named(e.to_string()))?;
        let data = match bytes.get(..4) {
            Some(b"wOF2") => wuff::decompress_woff2(&bytes),
            Some(b"wOFF") => wuff::decompress_woff1(&bytes),
            _ => Ok(bytes),
        }
        .map_err(|e| named(format!("broken web font: {e:?}")))?;
        ttf_parser::Face::parse(&data, 0).map_err(|e| named(format!("not a font: {e}")))?;
        Ok(Self {
            weight: parse_weight(entry.weight.as_deref().unwrap_or("400")).map_err(named)?,
            italic: entry.style.is_some_and(|s| !s.trim().eq_ignore_ascii_case("normal")),
            unicode_range: entry
                .unicode_range
                .as_deref()
                .map(parse_unicode_range)
                .transpose()
                .map_err(named)?,
            family: entry.family,
            data: data.into(),
            path,
        })
    }

    fn covers(&self, c: char) -> bool {
        self.unicode_range
            .as_ref()
            .is_none_or(|ranges| ranges.iter().any(|r| r.contains(&u32::from(c))))
            && ttf_parser::Face::parse(&self.data, 0).is_ok_and(|f| f.glyph_index(c).is_some())
    }

    /// How far this face is from what `font` asks for. The nearest one is used, as in CSS.
    fn distance(&self, font: &Font) -> (bool, u8, u16) {
        let (step, by) = weight_distance(&self.weight, font.weight());
        (self.italic != (font.style() != FontStyle::Normal), step, by)
    }
}

fn parse_weight(text: &str) -> Result<RangeInclusive<u16>, String> {
    let weights: Option<Vec<u16>> = text
        .split_whitespace()
        .map(|w| match w {
            "normal" => Some(400),
            "bold" => Some(700),
            _ => w.parse().ok().filter(|w| (1..=1000).contains(w)),
        })
        .collect();
    match weights.as_deref() {
        Some(&[w]) => Ok(w..=w),
        Some(&[from, to]) => Ok(from.min(to)..=from.max(to)),
        _ => Err(format!("invalid font weight `{text}`")),
    }
}

/// Parses a CSS `unicode-range`: `U+26`, `U+0-7F`, `U+4??`, separated by commas.
fn parse_unicode_range(text: &str) -> Result<Vec<RangeInclusive<u32>>, String> {
    text.split(',')
        .map(|part| {
            let range = part.trim();
            let range = range.strip_prefix("U+").or_else(|| range.strip_prefix("u+"))?;
            let (from, to) = match range.split_once('-') {
                Some((from, to)) => (from.to_owned(), to.to_owned()),
                None => (range.replace('?', "0"), range.replace('?', "F")),
            };
            let code = |digits: &str| u32::from_str_radix(digits, 16).ok();
            let (from, to) = (code(&from)?, code(&to)?);
            (from <= to).then_some(from..=to)
        })
        .collect::<Option<_>>()
        .ok_or_else(|| format!("invalid unicode-range `{text}`"))
}

/// Font matching of CSS Fonts 4: a face that has the weight, else lighter ones first below 400,
/// heavier ones first above 500, and between the two the way up to 500 before both.
fn weight_distance(has: &RangeInclusive<u16>, wanted: u16) -> (u8, u16) {
    let (from, to) = (*has.start(), *has.end());
    if has.contains(&wanted) {
        (0, 0)
    } else if to < wanted {
        (if wanted > 500 { 2 } else { 1 }, wanted - to)
    } else if (400..=500).contains(&wanted) {
        (if from <= 500 { 0 } else { 2 }, from - wanted)
    } else {
        (if wanted > 500 { 1 } else { 2 }, from - wanted)
    }
}

/// The declared fonts of the app in one directory. They are read when a text first needs them.
pub(crate) struct AppFonts {
    dir: PathBuf,
    faces: OnceLock<Vec<Face>>,
    problems: Mutex<BTreeSet<String>>,
}

impl AppFonts {
    pub(crate) fn of(dir: &Path) -> Self {
        Self {
            dir: dir.to_owned(),
            faces: OnceLock::new(),
            problems: Mutex::default(),
        }
    }

    fn manifest(&self) -> PathBuf {
        self.dir.join(MANIFEST)
    }

    fn faces(&self) -> &[Face] {
        self.faces.get_or_init(|| {
            self.read().unwrap_or_else(|problem| {
                self.report(problem);
                Vec::new()
            })
        })
    }

    fn read(&self) -> Result<Vec<Face>, String> {
        let path = self.manifest();
        let named = |reason: &dyn std::fmt::Display| {
            format!("<text> needs the fonts of {}: {reason}", path.display())
        };
        let text = std::fs::read_to_string(&path).map_err(|e| named(&e))?;
        let web = toml::from_str::<Manifest>(&text).map_err(|e| named(&e))?.web;
        if web.fonts.is_empty() {
            return Err(named(&"no [[web.fonts]] are declared"));
        }
        let web_root = self.dir.join(web.root.unwrap_or_else(|| "web".into()));
        web.fonts
            .into_iter()
            .map(|entry| Face::load(entry, &self.dir, &web_root))
            .collect()
    }

    fn report(&self, problem: String) {
        self.problems
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(problem);
    }

    /// Fails if a text could not be drawn as it is written.
    pub(crate) fn check(&self) -> Result<(), String> {
        let problems = self.problems.lock().unwrap_or_else(PoisonError::into_inner);
        if problems.is_empty() {
            return Ok(());
        }
        Err(problems.iter().map(String::as_str).collect::<Vec<_>>().join("; "))
    }

    /// The files the picture depends on besides the SVG.
    pub(crate) fn sources(&self) -> Vec<PathBuf> {
        self.faces.get().map_or_else(Vec::new, |faces| {
            std::iter::once(self.manifest())
                .chain(faces.iter().map(|face| face.path.clone()))
                .collect()
        })
    }

    /// The nearest face, where `rank` puts the ones it accepts in an order of preference.
    fn nearest<R: Ord>(
        &self,
        font: &Font,
        rank: impl Fn(usize, &Face) -> Option<R>,
    ) -> Option<FontKey> {
        self.faces()
            .iter()
            .enumerate()
            .filter_map(|(i, face)| Some((rank(i, face)?, face.distance(font), i)))
            .min()
            .map(|(.., i)| FontKey(i as u64))
    }
}

/// The place of the face in the `font-family` list of the text.
fn family_rank(face: &Face, font: &Font) -> Option<usize> {
    font.families().iter().position(
        |family| matches!(family, FontFamily::Named(name) if name.eq_ignore_ascii_case(&face.family)),
    )
}

impl FontResolver for AppFonts {
    fn select_font(&self, font: &Font) -> Option<FontKey> {
        // Text without a `font-family` uses the first font of the app.
        if matches!(font.families(), [FontFamily::Named(name)] if name.is_empty()) {
            let first = self.faces().first()?.family.as_str();
            return self.nearest(font, |_, face| (face.family == first).then_some(()));
        }
        let found = self.nearest(font, |_, face| family_rank(face, font));
        if found.is_none() && !self.faces().is_empty() {
            let wanted: Vec<_> = font.families().iter().map(ToString::to_string).collect();
            let declared: BTreeSet<_> = self.faces().iter().map(|f| f.family.as_str()).collect();
            self.report(format!(
                "no declared font for font-family `{}` ({MANIFEST} declares {})",
                wanted.join(", "),
                declared.into_iter().collect::<Vec<_>>().join(", ")
            ));
        }
        found
    }

    fn select_fallback(&self, c: char, font: &Font, used: &[FontKey]) -> Option<FontKey> {
        let found = self.nearest(font, |i, face| {
            (!used.contains(&FontKey(i as u64)) && face.covers(c))
                .then(|| family_rank(face, font).unwrap_or(usize::MAX))
        });
        if found.is_none() {
            self.report(format!("no declared font has `{c}` (U+{:04X})", u32::from(c)));
        }
        found
    }

    fn load(&self, key: FontKey) -> Option<FontData> {
        let face = self.faces().get(usize::try_from(key.0).ok()?)?;
        Some(FontData::new(Arc::clone(&face.data), 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_are_matched_as_in_css() {
        // Wanted weight, and the faces of a family from the best to the worst.
        for (wanted, order) in [
            (400, [400, 500, 300, 100, 600, 900]),
            (450, [500, 400, 300, 100, 600, 900]),
            (500, [500, 400, 300, 100, 600, 900]),
            (300, [300, 100, 400, 500, 600, 900]),
            (700, [900, 600, 500, 400, 300, 100]),
        ] {
            let mut faces = order;
            faces.sort_unstable();
            faces.sort_by_key(|&w| weight_distance(&(w..=w), wanted));
            assert_eq!(faces, order, "{wanted}");
        }
        assert_eq!(weight_distance(&(100..=900), 600), (0, 0));
        assert!(weight_distance(&(400..=700), 900) > weight_distance(&(900..=900), 900));
    }

    #[test]
    fn descriptors_are_read_as_in_css() {
        assert_eq!(parse_weight("400"), Ok(400..=400));
        assert_eq!(parse_weight(" 100  900 "), Ok(100..=900));
        assert_eq!(parse_weight("900 100"), Ok(100..=900));
        assert_eq!(parse_weight("normal bold"), Ok(400..=700));
        for bad in ["", "0", "1001", "thin", "1 2 3", "-400"] {
            assert!(parse_weight(bad).is_err(), "{bad}");
        }
        assert_eq!(
            parse_unicode_range("U+26, u+0-7F,U+4??"),
            Ok(vec![0x26..=0x26, 0..=0x7F, 0x400..=0x4FF])
        );
        for bad in ["", "26", "U+", "U+7F-0", "U+XY", "U+0-7F,", "U+123456789"] {
            assert!(parse_unicode_range(bad).is_err(), "{bad}");
        }
    }
}
