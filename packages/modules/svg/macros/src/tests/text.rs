//! `<text>` becomes outlines of the fonts that the app declares in its `nativeview.toml`.

use std::path::Path;

use nativeview_svg::{Paint, SvgItem, SvgPicture, VectorPathCmd, VectorShape};
use nativeview_test_support::loader_common::TempDirGuard;

use super::{BakedPicture, bake};

const INTER: &str = "packages/tools/export-fonts/assets/InterVariable.ttf";
const MONO: &str = "packages/tools/export-fonts/assets/JetBrainsMono-Variable.ttf";
/// Weights 400 to 700, without Greek.
const INTER_WOFF2: &str = "examples/nativeview-docs-site/assets/fonts/inter-latin.woff2";
/// Height of an `H` in Inter, in em.
const CAP: f32 = 0.7275;

/// An app with fonts, given as the file and the rest of its `[[web.fonts]]` entry.
struct App(TempDirGuard);

impl App {
    fn new(fonts: &[(&str, &str)]) -> Self {
        let dir = TempDirGuard::new("svg-text");
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..");
        let mut manifest = "[app]\nname = \"Test\"\n".to_owned();
        for (file, entry) in fonts {
            let name = Path::new(file).file_name().unwrap().to_str().unwrap();
            std::fs::copy(repo.join(file), dir.path().join(name)).expect("font fixture");
            manifest += &format!("[[web.fonts]]\npath = \"{name}\"\n{entry}\n");
        }
        std::fs::write(dir.path().join("nativeview.toml"), manifest).unwrap();
        Self(dir)
    }

    fn inter() -> Self {
        Self::new(&[(INTER, "family = \"Inter\"\nweight = \"100 900\"")])
    }

    fn bake(&self, body: &str) -> Result<BakedPicture, String> {
        let path = self.0.path().join("art.svg");
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 100">{body}</svg>"#
        );
        std::fs::write(&path, svg).unwrap();
        bake(&path, self.0.path())
    }

    fn picture(&self, body: &str) -> SvgPicture {
        let baked = self.bake(body).unwrap_or_else(|e| panic!("{body}: {e}"));
        SvgPicture::from_words(&baked.words).expect("canonical picture")
    }

    fn shape(&self, body: &str) -> VectorShape {
        let shapes = self.picture(body).shapes().to_vec();
        assert_eq!(shapes.len(), 1, "{body}");
        shapes.into_iter().next().unwrap()
    }

    fn error(&self, body: &str) -> String {
        self.bake(body).expect_err(body)
    }
}

/// `[left, top, right, bottom]` of all points. Exact for letters whose extremes are on a line.
fn bounds(shape: &VectorShape) -> [f32; 4] {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    let mut add = |x: f32, y: f32| b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    for cmd in shape.path.iter() {
        match *cmd {
            VectorPathCmd::MoveTo(x, y) | VectorPathCmd::LineTo(x, y) => add(x, y),
            VectorPathCmd::QuadTo(a, b, x, y) => {
                add(a, b);
                add(x, y);
            }
            VectorPathCmd::CubicTo(a, b, c, d, x, y) => {
                add(a, b);
                add(c, d);
                add(x, y);
            }
            VectorPathCmd::Close => {}
        }
    }
    b
}

fn near(a: f32, b: f32, by: f32) -> bool {
    (a - b).abs() <= by
}

#[test]
fn text_stands_on_its_baseline_in_its_size_and_color() {
    let shape = App::inter().shape(
        r##"<text x="20" y="80" font-family="Inter" font-size="50" fill="#314ff5">H</text>"##,
    );
    let [left, top, right, bottom] = bounds(&shape);
    assert!(near(bottom, 80., 0.1) && near(top, 80. - 50. * CAP, 0.3), "{top} {bottom}");
    assert!(left > 20. && left < 27. && right > left + 20. && right < 60., "{left} {right}");
    assert_eq!(shape.fill, Some(Paint::Color(nativeview_svg::ColorRgba::rgb(0x31, 0x4f, 0xf5))));
    assert_eq!(shape.stroke, None);
}

#[test]
fn text_is_placed_by_its_anchor_and_transform() {
    let app = App::inter();
    let at = |attributes: &str| {
        bounds(&app.shape(&format!(
            r#"<text x="200" y="80" font-family="Inter" font-size="40" {attributes}>HHH</text>"#
        )))
    };
    let [start, middle, end] =
        ["start", "middle", "end"].map(|a| at(&format!("text-anchor=\"{a}\"")));
    assert!(start[0] > 200. && end[2] < 200.);
    assert!(near((middle[0] + middle[2]) / 2., 200., 0.2), "{middle:?}");
    let moved = at("transform=\"translate(-100 10)\"");
    assert!(near(moved[0], start[0] - 100., 0.01) && near(moved[3], start[3] + 10., 0.01));
}

#[test]
fn a_variable_font_is_drawn_in_the_weight_of_the_text() {
    let app = App::inter();
    let width = |weight: &str| {
        let [left, _, right, _] = bounds(&app.shape(&format!(
            r#"<text x="9" y="80" font-family="Inter" font-size="80" font-weight="{weight}">l</text>"#
        )));
        right - left
    };
    let (thin, regular, bold) = (width("100"), width("normal"), width("bold"));
    assert!(thin < regular && regular < bold, "{thin} {regular} {bold}");
}

#[test]
fn web_fonts_are_unpacked() {
    let app = App::new(&[(INTER_WOFF2, "family = \"Inter\"\nweight = \"400 700\"")]);
    let text = r#"<text x="20" y="80" font-family="Inter" font-size="50">H</text>"#;
    let (packed, plain) = (bounds(&app.shape(text)), bounds(&App::inter().shape(text)));
    assert!(near(packed[1], plain[1], 0.3) && near(packed[3], plain[3], 0.1), "{packed:?} {plain:?}");
}

#[test]
fn the_first_declared_family_of_the_list_is_used() {
    let app = App::new(&[
        (INTER, "family = \"Inter\"\nweight = \"100 900\""),
        (MONO, "family = \"JetBrains Mono\"\nweight = \"100 800\""),
    ]);
    // Only in a monospaced font are both as wide.
    let mono = |family: &str| {
        let width = |text: &str| {
            let [left, _, right, _] = bounds(&app.shape(&format!(
                r#"<text x="0" y="80" {family} font-size="40">H{text}H</text>"#
            )));
            right - left
        };
        near(width("iiii"), width("mmmm"), 0.1)
    };
    assert!(!mono(r#"font-family="Inter, 'JetBrains Mono'""#));
    assert!(mono(r#"font-family="'JetBrains Mono', Inter""#));
    assert!(mono(r#"font-family="Menlo, 'jetbrains mono', monospace""#));
    assert!(!mono(""), "text without a family uses the first font of the app");
}

#[test]
fn other_declared_fonts_supply_missing_characters() {
    let latin = (INTER_WOFF2, "family = \"Inter\"\nweight = \"400 700\"");
    let text = r#"<text y="80" font-family="Inter" font-size="50">aαb</text>"#;
    let problem = App::new(&[latin]).error(text);
    assert!(problem.contains("`α` (U+03B1)") && problem.contains("art.svg"), "{problem}");

    let greek = "family = \"Symbols\"\nweight = \"100 800\"\nunicode_range = \"U+370-3FF\"";
    let shape = App::new(&[latin, (MONO, greek)]).shape(text);
    let contours = |s: &VectorShape| {
        s.path.iter().filter(|c| matches!(c, VectorPathCmd::MoveTo(..))).count()
    };
    let without = App::new(&[latin]).shape(&text.replace('α', ""));
    assert!(contours(&shape) > contours(&without));

    // A font is not used for characters outside its `unicode_range`, as in a browser.
    let arrows = greek.replace("U+370-3FF", "U+2190-21FF");
    let problem = App::new(&[latin, (MONO, &arrows)]).error(text);
    assert!(problem.contains("`α` (U+03B1)"), "{problem}");
}

#[test]
fn unusable_fonts_are_named() {
    let app = App::inter();
    let problem = app.error(r#"<text font-family="Menlo, monospace">x</text>"#);
    assert!(problem.contains("`\"Menlo\", monospace`") && problem.contains("declares Inter"), "{problem}");

    let text = r#"<text font-family="Inter">x</text>"#;
    let manifest = app.0.path().join("nativeview.toml");
    let entry = "[[web.fonts]]\nfamily = \"Inter\"\npath = \"font.ttf\"\n";
    std::fs::write(app.0.path().join("font.ttf"), "no font").unwrap();
    for (toml, reason) in [
        ("", "no [[web.fonts]] are declared"),
        ("[web", "nativeview.toml"),
        ("[[web.fonts]]\nfamily = \"Inter\"\npath = \"gone.ttf\"\n", "gone.ttf"),
        (entry, "not a font"),
    ] {
        std::fs::write(&manifest, toml).unwrap();
        let problem = app.error(text);
        assert!(problem.contains(reason), "{toml}: {problem}");
    }
    std::fs::write(app.0.path().join("font.ttf"), b"wOF2 and nothing else").unwrap();
    assert!(app.error(text).contains("broken web font"));
    std::fs::copy(app.0.path().join("InterVariable.ttf"), app.0.path().join("font.ttf")).unwrap();
    std::fs::write(&manifest, format!("{entry}weight = \"thin\"\n")).unwrap();
    assert!(app.error(text).contains("invalid font weight `thin`"));
    std::fs::write(&manifest, format!("{entry}unicode_range = \"latin\"\n")).unwrap();
    assert!(app.error(text).contains("invalid unicode-range `latin`"));
    std::fs::remove_file(&manifest).unwrap();
    assert!(app.error(text).contains("<text> needs the fonts of"));
}

#[test]
fn text_takes_the_tint_styles_and_strokes_of_the_picture() {
    let app = App::inter();
    let tinted = app.shape(
        r#"<style>text { fill: currentColor; font: 40px Inter; }</style><text y="80">x</text>"#,
    );
    assert_eq!(tinted.fill, Some(Paint::CurrentColor { alpha: 255 }));
    let outlined = app.shape(
        r#"<text y="80" font-family="Inter" fill="none" stroke="red" stroke-width="2">x</text>"#,
    );
    assert_eq!((outlined.fill, outlined.stroke_width), (None, 2.));
    assert!(outlined.stroke.is_some());
}

#[test]
fn spans_and_text_on_a_path_are_drawn() {
    let app = App::inter();
    let spans = app.picture(
        r##"<text y="80" font-family="Inter">a<tspan fill="#f00" dy="-8">b</tspan></text>"##,
    );
    assert_eq!(spans.shape_count(), 2);
    let curved = app.shape(
        r##"<defs><path id="p" d="M50 90V10"/></defs>
        <text font-family="Inter" font-size="20"><textPath href="#p">HHH</textPath></text>"##,
    );
    let [left, top, right, bottom] = bounds(&curved);
    assert!(bottom - top > 2. * (right - left), "it runs upwards: {left} {top} {right} {bottom}");
    let external = app.error(
        r#"<text font-family="Inter"><textPath href="other.svg#p">x</textPath></text>"#,
    );
    assert!(external.contains("external SVG reference on <textPath>"), "{external}");
}

#[test]
fn text_can_clip() {
    let picture = App::inter().picture(
        r##"<clipPath id="c"><text x="20" y="80" font-family="Inter" font-size="50">H</text></clipPath>
        <rect width="400" height="100" fill="#f00" clip-path="url(#c)"/>"##,
    );
    let items = picture.items();
    let [SvgItem::Clip { path, children, .. }] = &items[..] else {
        panic!("{items:?}");
    };
    assert!(path.len() > 8 && children.len() == 1);
}

#[test]
fn a_change_of_the_fonts_rebuilds_only_pictures_with_text() {
    let app = App::inter();
    let names = |body: &str| -> Vec<String> {
        let sources = app.bake(body).unwrap().sources;
        sources.iter().map(|s| s.rsplit(['/', '\\']).next().unwrap().to_owned()).collect()
    };
    assert_eq!(
        names(r#"<text font-family="Inter">x</text>"#),
        ["art.svg", "nativeview.toml", "InterVariable.ttf"]
    );
    assert_eq!(names(r#"<rect width="9" height="9"/>"#), ["art.svg"]);
    // Also when `usvg` lowers it for another reason.
    assert_eq!(names(r#"<style>rect { fill: red }</style><rect width="9" height="9"/>"#), ["art.svg"]);
}
