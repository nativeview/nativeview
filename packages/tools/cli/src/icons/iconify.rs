//! Iconify JSON (`@iconify/json`) and SVG directory → `NVIP` v1 binary pack compiler.
//!
//! All `serde_json` and `roxmltree` SVG markup parsing stays strictly inside this build-time CLI
//! tool; runtime apps only load the resulting validated binary `.nvpack` files or `icon!()` words.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use nativeview_icons::{is_directional_icon_name, is_valid_segment, IconFlags, IconPackBuilder};
use nativeview_svg::SvgPicture;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct IconifyJson {
    pub prefix: String,
    #[serde(default)]
    pub info: Option<IconifyInfo>,
    #[serde(default)]
    pub icons: BTreeMap<String, IconifyIcon>,
    #[serde(default)]
    pub aliases: BTreeMap<String, IconifyAlias>,
    #[serde(default)]
    pub left: Option<f32>,
    #[serde(default)]
    pub top: Option<f32>,
    #[serde(default)]
    pub width: Option<f32>,
    #[serde(default)]
    pub height: Option<f32>,
}

#[derive(Debug, Deserialize)]
pub struct IconifyInfo {
    #[serde(default)]
    pub author: Option<IconifyAuthor>,
    #[serde(default)]
    pub license: Option<IconifyLicense>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub palette: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct IconifyAuthor {
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct IconifyLicense {
    #[serde(default)]
    pub spdx: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct IconifyIcon {
    pub body: String,
    #[serde(default)]
    pub left: Option<f32>,
    #[serde(default)]
    pub top: Option<f32>,
    #[serde(default)]
    pub width: Option<f32>,
    #[serde(default)]
    pub height: Option<f32>,
    #[serde(default)]
    pub rotate: Option<i32>,
    #[serde(default, rename = "hFlip")]
    pub h_flip: Option<bool>,
    #[serde(default, rename = "vFlip")]
    pub v_flip: Option<bool>,
    #[serde(default)]
    pub hidden: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct IconifyAlias {
    pub parent: String,
    #[serde(default)]
    pub left: Option<f32>,
    #[serde(default)]
    pub top: Option<f32>,
    #[serde(default)]
    pub width: Option<f32>,
    #[serde(default)]
    pub height: Option<f32>,
    #[serde(default)]
    pub rotate: Option<i32>,
    #[serde(default, rename = "hFlip")]
    pub h_flip: Option<bool>,
    #[serde(default, rename = "vFlip")]
    pub v_flip: Option<bool>,
    #[serde(default)]
    pub hidden: Option<bool>,
}

/// Options controlling Iconify JSON / SVG directory compilation.
#[derive(Debug, Clone, Default)]
pub struct PackCompileOptions {
    pub prefix_override: Option<String>,
    pub include: Option<HashSet<String>>,
    pub exclude: HashSet<String>,
    pub include_names: bool,
    pub strict: bool,
}

/// Summary report returned by [`compile_iconify_json`] and [`compile_svg_dir`].
#[derive(Debug, Clone)]
pub struct PackCompileReport {
    pub prefix: String,
    pub license_spdx: String,
    pub packed_count: usize,
    pub skipped: Vec<(String, String)>,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
struct ResolvedEntry {
    body: String,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    rotate: u8, // 0, 1, 2, 3 (× 90° clockwise)
    h_flip: bool,
    v_flip: bool,
}

fn lower_owned(mut s: String) -> String {
    s.make_ascii_lowercase();
    s
}

/// Compiles an Iconify JSON document (`@iconify/json` format) into a canonical `NVIP` v1 pack.
pub fn compile_iconify_json(
    json_str: &str,
    opts: &PackCompileOptions,
) -> Result<PackCompileReport, String> {
    let doc: IconifyJson =
        serde_json::from_str(json_str).map_err(|e| format!("failed to parse Iconify JSON: {e}"))?;
    let prefix = lower_owned(
        opts.prefix_override
            .clone()
            .unwrap_or_else(|| doc.prefix.clone()),
    );
    if !is_valid_segment(&prefix) {
        return Err(format!("invalid icon pack prefix {prefix:?}"));
    }

    let def_left = doc.left.unwrap_or(0.0);
    let def_top = doc.top.unwrap_or(0.0);
    let def_w = doc.width.unwrap_or(16.0);
    let def_h = doc.height.unwrap_or(16.0);

    let license_spdx = doc
        .info
        .as_ref()
        .and_then(|i| i.license.as_ref())
        .and_then(|l| l.spdx.clone().or_else(|| l.title.clone()))
        .unwrap_or_default();
    let author = doc
        .info
        .as_ref()
        .and_then(|i| i.author.as_ref())
        .map(|a| a.name.clone())
        .unwrap_or_default();
    let version = doc
        .info
        .as_ref()
        .and_then(|i| i.version.clone())
        .unwrap_or_default();
    let palette = doc
        .info
        .as_ref()
        .and_then(|i| i.palette)
        .unwrap_or(false);

    let mut builder = IconPackBuilder::new(&prefix)
        .license_spdx(&license_spdx)
        .author(&author)
        .version(&version)
        .include_names(opts.include_names);

    let mut skipped = Vec::new();
    let mut all_names: Vec<String> = doc
        .icons
        .keys()
        .chain(doc.aliases.keys())
        .cloned()
        .collect();
    all_names.sort();
    all_names.dedup();

    for raw_name in all_names {
        let name = lower_owned(raw_name.clone());
        if !is_valid_segment(&name) {
            skipped.push((raw_name, "name outside [a-z0-9_.-]".into()));
            continue;
        }
        if let Some(inc) = &opts.include
            && !inc.contains(&name)
        {
            continue;
        }
        if opts.exclude.contains(&name) {
            continue;
        }
        let Some(entry) = resolve_iconify_entry(&doc, &raw_name, def_left, def_top, def_w, def_h)
        else {
            skipped.push((raw_name, "broken or cyclic alias".into()));
            continue;
        };
        let svg_doc = build_svg_document(&entry);
        match SvgPicture::from_markup(&svg_doc) {
            Ok(pic) => {
                let mut flags = IconFlags::NONE;
                if is_directional_icon_name(&name) {
                    flags = flags.union(IconFlags::MIRROR_RTL);
                }
                if palette || !pic.has_current_color() {
                    flags = flags.union(IconFlags::MULTICOLOR);
                }
                if let Err(err) = builder.add_icon(&name, &pic, flags) {
                    skipped.push((name, err.to_string()));
                }
            }
            Err(err) => {
                skipped.push((name, err.to_string()));
            }
        }
    }

    if opts.strict && !skipped.is_empty() {
        let sample: Vec<String> = skipped
            .iter()
            .take(5)
            .map(|(n, r)| format!("{n}: {r}"))
            .collect();
        return Err(format!(
            "--strict rejected {} unsupported icon(s): {}",
            skipped.len(),
            sample.join("; ")
        ));
    }

    let packed_count = builder.len();
    let bytes = builder
        .build()
        .map_err(|e| format!("failed to build NVIP pack: {e}"))?;
    Ok(PackCompileReport {
        prefix,
        license_spdx,
        packed_count,
        skipped,
        bytes,
    })
}

/// Compiles a directory of `<name>.svg` files into a canonical `NVIP` v1 pack.
pub fn compile_svg_dir(
    dir: &Path,
    opts: &PackCompileOptions,
) -> Result<PackCompileReport, String> {
    let prefix = lower_owned(
        opts.prefix_override
            .clone()
            .or_else(|| dir.file_name().and_then(|s| s.to_str()).map(str::to_owned))
            .ok_or("could not infer pack prefix from directory name (pass --prefix)")?,
    );
    if !is_valid_segment(&prefix) {
        return Err(format!("invalid icon pack prefix {prefix:?}"));
    }

    let mut builder = IconPackBuilder::new(&prefix).include_names(opts.include_names);
    let mut skipped = Vec::new();
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("svg") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let name = lower_owned(stem.to_owned());
        if !is_valid_segment(&name) {
            skipped.push((stem.to_owned(), "filename outside [a-z0-9_.-]".into()));
            continue;
        }
        if let Some(inc) = &opts.include
            && !inc.contains(&name)
        {
            continue;
        }
        if opts.exclude.contains(&name) {
            continue;
        }
        let markup = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                skipped.push((name, e.to_string()));
                continue;
            }
        };
        match SvgPicture::from_markup(&markup) {
            Ok(pic) => {
                let mut flags = IconFlags::NONE;
                if is_directional_icon_name(&name) {
                    flags = flags.union(IconFlags::MIRROR_RTL);
                }
                if !pic.has_current_color() {
                    flags = flags.union(IconFlags::MULTICOLOR);
                }
                if let Err(err) = builder.add_icon(&name, &pic, flags) {
                    skipped.push((name, err.to_string()));
                }
            }
            Err(err) => skipped.push((name, err.to_string())),
        }
    }

    if opts.strict && !skipped.is_empty() {
        return Err(format!(
            "--strict rejected {} unsupported SVG file(s) (first: {}: {})",
            skipped.len(),
            skipped[0].0,
            skipped[0].1
        ));
    }

    let packed_count = builder.len();
    let bytes = builder
        .build()
        .map_err(|e| format!("failed to build NVIP pack: {e}"))?;
    Ok(PackCompileReport {
        prefix,
        license_spdx: String::new(),
        packed_count,
        skipped,
        bytes,
    })
}

fn resolve_iconify_entry(
    doc: &IconifyJson,
    name: &str,
    def_left: f32,
    def_top: f32,
    def_w: f32,
    def_h: f32,
) -> Option<ResolvedEntry> {
    if let Some(icon) = doc.icons.get(name) {
        if icon.hidden.unwrap_or(false) {
            return None;
        }
        return Some(ResolvedEntry {
            body: icon.body.clone(),
            left: icon.left.unwrap_or(def_left),
            top: icon.top.unwrap_or(def_top),
            width: icon.width.unwrap_or(def_w),
            height: icon.height.unwrap_or(def_h),
            rotate: icon.rotate.unwrap_or(0).rem_euclid(4) as u8,
            h_flip: icon.h_flip.unwrap_or(false),
            v_flip: icon.v_flip.unwrap_or(false),
        });
    }

    // Resolve alias chain (with cycle protection) applying child overrides over parent.
    let mut chain = Vec::new();
    let mut visited = HashSet::new();
    let mut cur = name;
    while let Some(alias) = doc.aliases.get(cur) {
        if alias.hidden.unwrap_or(false) || !visited.insert(cur) || chain.len() > 16 {
            return None;
        }
        chain.push(alias);
        cur = &alias.parent;
    }
    let base = doc.icons.get(cur)?;
    if base.hidden.unwrap_or(false) {
        return None;
    }

    let mut left = base.left.unwrap_or(def_left);
    let mut top = base.top.unwrap_or(def_top);
    let mut width = base.width.unwrap_or(def_w);
    let mut height = base.height.unwrap_or(def_h);
    let mut rotate = base.rotate.unwrap_or(0).rem_euclid(4) as u8;
    let mut h_flip = base.h_flip.unwrap_or(false);
    let mut v_flip = base.v_flip.unwrap_or(false);

    for alias in chain.into_iter().rev() {
        if let Some(v) = alias.left {
            left = v;
        }
        if let Some(v) = alias.top {
            top = v;
        }
        if let Some(v) = alias.width {
            width = v;
        }
        if let Some(v) = alias.height {
            height = v;
        }
        if let Some(r) = alias.rotate {
            rotate = (rotate + (r.rem_euclid(4) as u8)) % 4;
        }
        if alias.h_flip.unwrap_or(false) {
            h_flip = !h_flip;
        }
        if alias.v_flip.unwrap_or(false) {
            v_flip = !v_flip;
        }
    }

    Some(ResolvedEntry {
        body: base.body.clone(),
        left,
        top,
        width,
        height,
        rotate,
        h_flip,
        v_flip,
    })
}

/// Wraps an Iconify icon body into a self-contained `<svg>` document, baking `hFlip`/`vFlip`/
/// `rotate` into an exact SVG transform group (per Iconify's `iconToSVG` rules).
fn build_svg_document(e: &ResolvedEntry) -> String {
    let (vb_w, vb_h) = if e.rotate % 2 == 1 {
        (e.height, e.width)
    } else {
        (e.width, e.height)
    };
    let mut transforms = Vec::new();
    // Apply flips then clockwise 90° rotations into the output viewBox `(e.left, e.top, vb_w, vb_h)`.
    match e.rotate {
        1 => {
            transforms.push(format!(
                "translate({} {}) rotate(90)",
                e.left + e.height + e.top,
                e.top - e.left
            ));
        }
        2 => {
            transforms.push(format!(
                "rotate(180 {} {})",
                e.left + e.width * 0.5,
                e.top + e.height * 0.5
            ));
        }
        3 => {
            transforms.push(format!(
                "translate({} {}) rotate(270)",
                e.left - e.top,
                e.top + e.width + e.left
            ));
        }
        _ => {}
    }
    if e.h_flip {
        transforms.push(format!("translate({} 0) scale(-1 1)", 2.0 * e.left + e.width));
    }
    if e.v_flip {
        transforms.push(format!("translate(0 {}) scale(1 -1)", 2.0 * e.top + e.height));
    }

    if transforms.is_empty() {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{} {} {} {}">{}</svg>"#,
            e.left, e.top, vb_w, vb_h, e.body
        )
    } else {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{} {} {} {}"><g transform="{}">{}</g></svg>"#,
            e.left,
            e.top,
            vb_w,
            vb_h,
            transforms.join(" "),
            e.body
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_icons::IconPack;
    use nativeview_svg::{StrokeCap, StrokeJoin};

    const SAMPLE_ICONIFY_JSON: &str = r##"{
      "prefix": "lucide",
      "info": {
        "name": "Lucide",
        "author": { "name": "Lucide Contributors" },
        "license": { "spdx": "ISC" },
        "version": "0.460.0",
        "palette": false
      },
      "width": 24,
      "height": 24,
      "icons": {
        "search": {
          "body": "<g fill=\"none\" stroke=\"currentColor\" stroke-linecap=\"round\" stroke-linejoin=\"round\" stroke-width=\"2\"><circle cx=\"11\" cy=\"11\" r=\"8\"/><path d=\"m21 21-4.3-4.3\"/></g>"
        },
        "arrow-right": {
          "body": "<path fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" d=\"M5 12h14m-7-7 7 7-7 7\"/>"
        },
        "sparkle-duotone": {
          "body": "<path fill=\"currentColor\" opacity=\".2\" d=\"M2 2h20v20H2z\"/><path fill=\"currentColor\" d=\"M8 8h8v8H8z\"/>"
        },
        "use-icon": {
          "body": "<defs><path id=\"box\" d=\"M1 1h10v10H1z\" fill=\"currentColor\"/></defs><use href=\"#box\" x=\"2\" y=\"3\"/>"
        }
      },
      "aliases": {
        "magnifying-glass": { "parent": "search" },
        "arrow-left": { "parent": "arrow-right", "hFlip": true },
        "arrow-down": { "parent": "arrow-right", "rotate": 1 }
      }
    }"##;

    #[test]
    fn compiles_iconify_json_with_aliases_transforms_duotone_and_butt_miter() {
        let report = compile_iconify_json(
            SAMPLE_ICONIFY_JSON,
            &PackCompileOptions {
                include_names: true,
                strict: true,
                ..PackCompileOptions::default()
            },
        )
        .expect("compile iconify json");

        assert_eq!(report.prefix, "lucide");
        assert_eq!(report.license_spdx, "ISC");
        assert_eq!(report.packed_count, 7);
        assert!(report.skipped.is_empty());

        let pack = IconPack::parse(&report.bytes).expect("parse compiled pack");
        // Untransformed alias shares the exact same blob slice as its parent.
        let s = pack.lookup_name("search").expect("search");
        let a = pack.lookup_name("magnifying-glass").expect("alias");
        assert_eq!((s.word_offset, s.word_len), (a.word_offset, a.word_len));

        // Transformed aliases have distinct baked geometry and directional RTL flags.
        let ar = pack.get("lucide:arrow-right").expect("arrow-right");
        let al = pack.get("lucide:arrow-left").expect("arrow-left");
        assert!(ar.mirror_rtl() && al.mirror_rtl());
        assert_ne!(ar.picture.content_hash, al.picture.content_hash);
        // SVG default butt/miter preserved cleanly.
        assert_eq!(ar.picture.shapes()[0].stroke_cap, StrokeCap::Butt);
        assert_eq!(ar.picture.shapes()[0].stroke_join, StrokeJoin::Miter);

        // Duotone opacity + `<use href="#id"/>` compiled cleanly.
        assert!(pack.get("lucide:sparkle-duotone").is_some());
        assert!(pack.get("lucide:use-icon").is_some());
        assert!(pack.get("lucide:arrow-down").is_some());
    }
}
