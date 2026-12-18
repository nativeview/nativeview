//! CSS for `nv.image` framing: `object-position` / `object-view-box` where the browser has them,
//! and the declarations that emulate a view box where it lacks `object-view-box`
//! ([`WebCap::ObjectViewBox`](nativeview_backend_web::WebCap::ObjectViewBox)).
//!
//! The emulation paints the whole image as the `<img>`'s background at the shared placement's
//! `image_*` rect and clips it to `dst_*` by turning `dst_*` into the content box (padding), while
//! the replaced content itself is moved out of view. The element, its attributes and its
//! accessible name stay the same in every browser.

use nativeview_backend_web::css::write_pct;
#[cfg(any(target_arch = "wasm32", test))]
use nativeview_backend_web::css::write_px;
use nativeview_backend_web::WebCap;
#[cfg(any(target_arch = "wasm32", test))]
use nativeview_image::compute_placement;
use nativeview_image::{Framing, ObjectPosition};

/// Declarations hiding the `<img>`'s own content in browsers without `object-view-box`, emitted
/// under `@supports not (...)` so the uncropped image never flashes before the emulation runs.
pub(crate) const HIDDEN_CONTENT_DECLS: &str = "object-fit:none;object-position:-100000px -100000px;";

/// `not <condition>` of [`WebCap::ObjectViewBox`]: the same probe the runtime caps use.
pub(crate) fn unsupported_condition() -> String {
    let cond = WebCap::ObjectViewBox.css_condition().unwrap_or("(object-view-box:inset(0))");
    format!("not {cond}")
}

/// Appends `object-position` (when not centered) and `object-view-box` (when not the whole
/// image) for `framing`; `object-fit` is written by the caller.
pub(crate) fn write_framing_css(framing: Framing, out: &mut String) {
    let pos = framing.position.sanitized();
    if pos != ObjectPosition::CENTER {
        out.push_str("object-position:");
        write_pct(pos.x * 100.0, out);
        out.push(' ');
        write_pct(pos.y * 100.0, out);
        out.push(';');
    }
    let vb = framing.view_box;
    if !vb.is_full() {
        out.push_str("object-view-box:xywh(");
        write_pct(vb.x * 100.0, out);
        out.push(' ');
        write_pct(vb.y * 100.0, out);
        out.push(' ');
        write_pct(vb.w.max(0.0) * 100.0, out);
        out.push(' ');
        write_pct(vb.h.max(0.0) * 100.0, out);
        out.push_str(");");
    }
}

/// Measured geometry of an `<img>` for the emulation: border-box size, the author's border and
/// padding widths per side (`top, right, bottom, left`), and the natural size.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Measured {
    pub border_box: (f32, f32),
    pub border: [f32; 4],
    pub padding: [f32; 4],
    pub natural: (f32, f32),
}

/// Properties the emulation sets (and removes again), in [`emulation_values`] order.
#[cfg(target_arch = "wasm32")]
pub(crate) const EMULATION_PROPS: [&str; 10] = [
    "padding-top",
    "padding-right",
    "padding-bottom",
    "padding-left",
    "background-image",
    "background-size",
    "background-position",
    "background-repeat",
    "background-origin",
    "background-clip",
];

/// Values of [`EMULATION_PROPS`] showing `framing` of the image at `url` in a box measured as `m`.
/// The padding written is the author's plus the offset of the visible rect, so the content box
/// (and `background-clip: content-box`) is exactly `dst_*`. `None` when nothing of the image is
/// visible (the caller clears the emulation).
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn emulation_values(framing: Framing, m: Measured, url: &str) -> Option<[String; 10]> {
    let (b, padding) = (m.border, m.padding);
    let cw = m.border_box.0 - b[1] - b[3] - padding[1] - padding[3];
    let ch = m.border_box.1 - b[0] - b[2] - padding[0] - padding[2];
    let p = compute_placement(0.0, 0.0, cw, ch, m.natural.0, m.natural.1, framing)?;
    let px = |v: f32| {
        let mut s = String::new();
        write_px(v, &mut s);
        s
    };
    let mut image = String::from("url(\"");
    for c in url.chars() {
        match c {
            '"' | '\\' => {
                image.push('\\');
                image.push(c);
            }
            '\n' | '\r' => image.push_str("\\a "),
            c => image.push(c),
        }
    }
    image.push_str("\")");
    Some([
        px(padding[0] + p.dst_y),
        px(padding[1] + (cw - p.dst_x - p.dst_w)),
        px(padding[2] + (ch - p.dst_y - p.dst_h)),
        px(padding[3] + p.dst_x),
        image,
        format!("{} {}", px(p.image_w), px(p.image_h)),
        format!("{} {}", px(p.image_x - p.dst_x), px(p.image_y - p.dst_y)),
        "no-repeat".to_owned(),
        "content-box".to_owned(),
        "content-box".to_owned(),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ImageWebSystem;
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::StoreBackend;
    use nativeview_image::{Image, ImageFit, ImageSrc, ViewBox};
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    fn css(framing: Framing) -> String {
        let mut out = String::new();
        write_framing_css(framing, &mut out);
        out
    }

    #[test]
    fn framing_css_maps_position_and_view_box() {
        assert_eq!(css(Framing::new(ImageFit::Cover)), "");
        assert_eq!(
            css(Framing::new(ImageFit::Cover).with_position(ObjectPosition::new(0.0, 1.0))),
            "object-position:0% 100%;"
        );
        assert_eq!(
            css(Framing::new(ImageFit::Contain).with_view_box(ViewBox::grid_cell(4, 2, 1, 1))),
            "object-view-box:xywh(25% 50% 25% 50%);"
        );
        // Past the image (negative origin) and fractional percentages survive; empty boxes clamp to 0.
        assert_eq!(
            css(Framing::new(ImageFit::Fill)
                .with_view_box(ViewBox::new(-0.125, 0.0, 1.25, 0.5))
                .with_position(ObjectPosition::new(0.25, 0.5))),
            "object-position:25% 50%;object-view-box:xywh(-12.5% 0% 125% 50%);"
        );
        assert_eq!(
            css(Framing::new(ImageFit::Fill).with_view_box(ViewBox::new(0.0, 0.0, -1.0, 1.0))),
            "object-view-box:xywh(0% 0% 0% 100%);"
        );
        // Non-finite components fall back to the defaults (centered, whole image).
        assert_eq!(
            css(Framing::new(ImageFit::Fill)
                .with_view_box(ViewBox::new(f32::NAN, 0.0, 0.5, 0.5))
                .with_position(ObjectPosition::new(f32::INFINITY, 0.5))),
            ""
        );
    }

    #[test]
    fn unsupported_condition_is_the_runtime_probe() {
        assert_eq!(unsupported_condition(), format!("not {}", WebCap::ObjectViewBox.css_condition().unwrap()));
    }

    fn measured(w: f32, h: f32) -> Measured {
        Measured { border_box: (w, h), border: [0.0; 4], padding: [0.0; 4], natural: (200.0, 100.0) }
    }

    #[test]
    fn emulation_clips_through_padding_and_places_the_whole_image() {
        // Right half of a 200x100 image, contained in 100x100: 100x100 crop -> fills the box.
        let right = Framing::new(ImageFit::Contain).with_view_box(ViewBox::new(0.5, 0.0, 0.5, 1.0));
        let v = emulation_values(right, measured(100.0, 100.0), "a.png").unwrap();
        assert_eq!(&v[..4], ["0", "0", "0", "0"]);
        assert_eq!(v[4], "url(\"a.png\")");
        assert_eq!(v[5], "200px 100px");
        assert_eq!(v[6], "-100px 0");
        assert_eq!(&v[7..], ["no-repeat", "content-box", "content-box"]);

        // Letterboxed crop: padding turns the content box into the visible rect, so pixels
        // outside the view box never paint.
        let strip = Framing::new(ImageFit::Contain).with_view_box(ViewBox::new(0.0, 0.0, 1.0, 0.5));
        let v = emulation_values(strip, measured(100.0, 100.0), "a.png").unwrap();
        assert_eq!(&v[..4], ["37.5px", "0", "37.5px", "0"], "200x50 crop contained as 100x25");
        assert_eq!(v[5], "100px 50px");
        assert_eq!(v[6], "0 0");

        // Author border and padding stay outside the emulated content box.
        let m = Measured { border: [1.0, 2.0, 3.0, 4.0], padding: [5.0, 6.0, 7.0, 8.0], ..measured(120.0, 116.0) };
        let v = emulation_values(strip, m, "a.png").unwrap();
        assert_eq!(&v[..4], ["42.5px", "6px", "44.5px", "8px"], "content box 100x100 inside 1-8 px chrome");

        // Quotes and backslashes in URLs are escaped; nothing visible -> None.
        let v = emulation_values(right, measured(10.0, 10.0), "a\"b\\c.png").unwrap();
        assert_eq!(v[4], "url(\"a\\\"b\\\\c.png\")");
        let beside = Framing::new(ImageFit::Fill).with_view_box(ViewBox::new(1.0, 0.0, 0.5, 1.0));
        assert_eq!(emulation_values(beside, measured(10.0, 10.0), "a.png"), None);
        assert_eq!(emulation_values(right, Measured { natural: (0.0, 0.0), ..measured(10.0, 10.0) }, "a.png"), None);
        assert_eq!(emulation_values(right, measured(0.0, 10.0), "a.png"), None);
    }

    #[test]
    fn ssr_emits_framing_css_and_the_unsupported_rule_only_for_crops() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            let plain = tx.create();
            tx.edit::<Image>(plain).src(Some(&ImageSrc::Url("https://cdn.nv.dev/a.png".into())));
            let aligned = tx.create();
            tx.edit::<Image>(aligned)
                .src(Some(&ImageSrc::Url("https://cdn.nv.dev/b.png".into())))
                .framing(Framing::new(ImageFit::Contain).with_position(ObjectPosition::TOP_LEFT));
            let cropped = tx.create();
            tx.edit::<Image>(cropped)
                .src(Some(&ImageSrc::Url("https://cdn.nv.dev/c.png".into())))
                .framing(Framing::new(ImageFit::Cover).with_view_box(ViewBox::grid_cell(2, 1, 1, 0)));
            tx.set_children(NodeId::ROOT, &[plain, aligned, cropped]);
            tx.commit_into(&mut changes);
        }
        let mut web = WebBackend::new();
        web.register_table_system(ImageWebSystem::new());
        web.commit(&store, &changes).expect("commit");
        let ssr = web.render_ssr(&store);
        let css = &ssr.style_css;
        assert!(css.contains("object-fit:contain;object-position:0% 0%;"), "{css}");
        assert!(css.contains("object-fit:cover;object-view-box:xywh(50% 0% 50% 100%);"), "{css}");
        let rule = format!("@supports {}{{", unsupported_condition());
        assert_eq!(css.matches(rule.as_str()).count(), 1, "one shared rule for the cropped image: {css}");
        assert!(css.contains(HIDDEN_CONTENT_DECLS), "{css}");
        assert_eq!(ssr.html.matches("<img ").count(), 3, "every image stays one <img>: {}", ssr.html);
    }
}
