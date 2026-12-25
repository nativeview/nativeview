//! Comprehensive Skia multi-run inline attributed `text {}` tests:
//! - Skia multi-run pixel rendering (colors, bold, italic,
//!   background highlight, underline, strikethrough, `Visibility::Hidden`).
//! - Multi-run wrapping, `max_lines`, explicit `\n` (`br {}`).
//! - Mixed LTR/RTL BiDi hit-testing (`"See مرحبا docs"`) and trailing-whitespace no-clamp.
//! - Inherited `Typography`, `:hover` `StateRules`, inline `Link` click/cursor/focus ring.

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{
    CursorKind, FocusModality, PixelBuffer, SkiaBackend, FOCUS_RING_COLOR,
};
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    Accessibility, AriaRole, FontStyle, Interaction, Layout, Responsive, TextContent,
    TextDecoration, Typography, Visibility, Visual,
};

fn count_matching_pixels(buf: &PixelBuffer, pred: impl Fn(ColorRgba) -> bool) -> usize {
    buf.pixels()
        .iter()
        .copied()
        .filter(|&px| {
            let r = ((px >> 16) & 0xFF) as u8;
            let g = ((px >> 8) & 0xFF) as u8;
            let b = (px & 0xFF) as u8;
            let a = ((px >> 24) & 0xFF) as u8;
            pred(ColorRgba::rgba(r, g, b, a))
        })
        .count()
}

#[test]
fn multi_run_rich_paragraph_renders_colors_bg_decorations_and_hidden_space() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 520.0,
            height: 120.0,
            scale_factor: 1.0,
        },
    );

    let (para, hidden_span, visible_after) = {
        let mut tx = store.tx();
        let p = tx.create();
        let r_red = tx.create();
        let r_bg_bold = tx.create();
        let r_hidden = tx.create();
        let r_blue_u = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[r_red, r_bg_bold, r_hidden, r_blue_u]);
        tx.edit::<Layout>(p).width(Length::points(500.0));
        tx.edit::<Typography>(p).font_size(18.0).color(Rgba::BLACK);
        tx.edit::<TextContent>(p).text("");

        tx.edit::<Typography>(r_red)
            .color(Rgba::rgb(220, 20, 20))
            .font_style(FontStyle::Italic);
        tx.edit::<TextContent>(r_red).text("Red ");

        tx.edit::<Typography>(r_bg_bold)
            .font_weight(700)
            .text_decoration(TextDecoration::LINE_THROUGH);
        tx.edit::<Visual>(r_bg_bold)
            .background(Rgba::rgb(254, 240, 138));
        tx.edit::<TextContent>(r_bg_bold).text("Code ");

        tx.edit::<Visual>(r_hidden).visibility(Visibility::Hidden);
        tx.edit::<Typography>(r_hidden).color(Rgba::rgb(20, 220, 20));
        tx.edit::<TextContent>(r_hidden).text("SECRET ");

        tx.edit::<Typography>(r_blue_u)
            .color(Rgba::rgb(20, 80, 230))
            .text_decoration(TextDecoration::UNDERLINE);
        tx.edit::<TextContent>(r_blue_u).text("Link");

        tx.commit_into(&mut changes);
        (p, r_hidden, r_blue_u)
    };

    backend.commit(&store, &changes).expect("commit rich para");
    let mut buf = PixelBuffer::new(520, 120);
    backend.rasterize(&mut buf, ColorRgba::WHITE);

    let red_px = count_matching_pixels(&buf, |c| c.r > 180 && c.g < 100 && c.b < 100);
    let yellow_bg_px = count_matching_pixels(&buf, |c| c.r > 240 && c.g > 220 && c.b < 160);
    let blue_px = count_matching_pixels(&buf, |c| c.b > 170 && c.r < 100);
    let hidden_green_px = count_matching_pixels(&buf, |c| c.g > 180 && c.r < 80 && c.b < 80);

    assert!(red_px > 10, "expected red italic run pixels, got {red_px}");
    assert!(
        yellow_bg_px > 20,
        "expected yellow highlight bg pixels, got {yellow_bg_px}"
    );
    assert!(
        blue_px > 10,
        "expected blue underlined run pixels, got {blue_px}"
    );
    assert_eq!(
        hidden_green_px, 0,
        "Visibility::Hidden run must emit zero ink pixels"
    );

    // `Visibility::Hidden` must still reserve horizontal layout advance before `visible_after`.
    if backend.text_engine().has_system_fonts() {
        let hidden_b = backend
            .inline_node_bounds(&store, para, hidden_span)
            .expect("hidden span keeps layout bounds");
        let after_b = backend
            .inline_node_bounds(&store, para, visible_after)
            .expect("following span bounds");
        assert!(hidden_b.width > 10.0, "hidden run must occupy width");
        assert!(
            after_b.x >= hidden_b.x + hidden_b.width - 1.0,
            "following run must sit after hidden run advance: hidden={hidden_b:?}, after={after_b:?}"
        );
    }

    {
        use nativeview_backend_skia::gpu::GpuSurfaceBackend;
        use nativeview_backend_skia::CpuSkiaSurface;
        let mut surface = CpuSkiaSurface::new(520, 120).expect("cpu skia surface");
        surface
            .render_scene_cached_with_plugins(backend.scene(), 1.0, ColorRgba::WHITE, None)
            .expect("render scene with Skia");
        let mut skia_buf = PixelBuffer::new(520, 120);
        surface
            .copy_to_pixel_buffer(&mut skia_buf)
            .expect("readback pixels");
        let sk_red = count_matching_pixels(&skia_buf, |c| c.r > 180 && c.g < 100 && c.b < 100);
        let sk_yellow =
            count_matching_pixels(&skia_buf, |c| c.r > 240 && c.g > 220 && c.b < 160);
        let sk_blue = count_matching_pixels(&skia_buf, |c| c.b > 170 && c.r < 100);
        let sk_green = count_matching_pixels(&skia_buf, |c| c.g > 180 && c.r < 80 && c.b < 80);
        assert!(sk_red > 10, "Skia must paint red run, got {sk_red}");
        assert!(sk_yellow > 20, "Skia must paint yellow bg, got {sk_yellow}");
        assert!(sk_blue > 10, "Skia must paint blue run, got {sk_blue}");
        assert_eq!(sk_green, 0, "Skia must skip Visibility::Hidden ink");
    }
}

#[test]
fn bidi_hit_test_returns_exact_visual_run_and_never_clamps_trailing_whitespace() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 500.0,
            height: 100.0,
            scale_factor: 1.0,
        },
    );

    let (para, prefix, rtl_link, suffix_link) = {
        let mut tx = store.tx();
        let p = tx.create();
        let r0 = tx.create();
        let r1 = tx.create();
        let r2 = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[r0, r1, r2]);
        tx.edit::<Layout>(p).width(Length::points(480.0));
        tx.edit::<Typography>(p).font_size(18.0);
        tx.edit::<TextContent>(p).text("");
        tx.edit::<TextContent>(r0).text("See ");
        tx.edit::<Accessibility>(r1).role(Some(AriaRole::Link));
        tx.edit::<Interaction>(r1).cursor(CursorKind::Pointer).focusable(true);
        tx.edit::<TextContent>(r1).text("مرحبا");
        tx.edit::<Accessibility>(r2).role(Some(AriaRole::Link));
        tx.edit::<Interaction>(r2).cursor(CursorKind::Pointer).focusable(true);
        tx.edit::<TextContent>(r2).text(" docs");
        tx.commit_into(&mut changes);
        (p, r0, r1, r2)
    };

    backend.commit(&store, &changes).expect("commit bidi para");
    let para_rect = backend.layout_of(para).expect("paragraph box rect");
    assert!(para_rect.width >= 400.0);

    // Trailing whitespace far past the last glyph MUST NOT clamp to `suffix_link`!
    let trailing_hit = backend.hit_test_interaction(
        &store,
        para_rect.x + para_rect.width - 10.0,
        para_rect.y + para_rect.height * 0.5,
    );
    assert_ne!(
        trailing_hit,
        Some(suffix_link),
        "[INV:bidi-hit-test-no-clamp] trailing whitespace must never clamp to trailing inline link"
    );

    if backend.text_engine().has_system_fonts() {
        let b_rtl = backend
            .inline_node_bounds(&store, para, rtl_link)
            .expect("rtl link bounds");
        let b_docs = backend
            .inline_node_bounds(&store, para, suffix_link)
            .expect("docs link bounds");
        let b_pre = backend
            .inline_node_bounds(&store, para, prefix)
            .expect("prefix bounds");
        assert!(b_rtl.width > 1.0 && b_docs.width > 1.0 && b_pre.width > 1.0);

        assert_eq!(
            backend.hit_test_interaction(
                &store,
                b_rtl.x + b_rtl.width * 0.5,
                b_rtl.y + b_rtl.height * 0.5
            ),
            Some(rtl_link),
            "hitting Arabic RTL link glyphs must return `rtl_link`"
        );
        assert_eq!(
            backend.hit_test_interaction(
                &store,
                b_docs.x + b_docs.width * 0.5,
                b_docs.y + b_docs.height * 0.5
            ),
            Some(suffix_link),
            "hitting trailing English link glyphs must return `suffix_link`"
        );
    }
}

#[test]
fn multi_run_wrapping_max_lines_newlines_and_inline_link_focus_click() {
    use core::num::NonZeroU16;
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 300.0,
            height: 300.0,
            scale_factor: 1.0,
        },
    );

    let (para_unbounded, para_clamped, link_node) = {
        let mut tx = store.tx();
        let p_full = tx.create();
        let p_cap = tx.create();
        let a_link = tx.create();
        let br_node = tx.create();
        let after_br = tx.create();
        tx.set_children(NodeId::ROOT, &[p_full, p_cap]);
        tx.set_children(p_full, &[a_link, br_node, after_br]);

        let mut hover_patch = RowPatch::new();
        hover_patch.set(Typography::COLOR, Rgba::rgb(220, 38, 38));
        let rules = StyleRules::new(vec![StyleRule::state(
            InteractionState::HOVER,
            hover_patch,
        )]);

        tx.edit::<Layout>(p_full).width(Length::points(260.0));
        tx.edit::<Typography>(p_full).font_size(16.0);
        tx.edit::<TextContent>(p_full).text("");
        tx.edit::<Accessibility>(a_link).role(Some(AriaRole::Link));
        tx.edit::<Interaction>(a_link)
            .cursor(CursorKind::Pointer)
            .focusable(true);
        tx.edit::<Responsive>(a_link).style_rules(Some(&rules));
        tx.edit::<TextContent>(a_link).text("Line one link");
        tx.edit::<TextContent>(br_node).text("\n");
        tx.edit::<TextContent>(after_br).text("Line two body text");

        tx.edit::<Layout>(p_cap).width(Length::points(260.0));
        tx.edit::<Typography>(p_cap)
            .font_size(16.0)
            .max_lines(NonZeroU16::new(1));
        let c1 = tx.create();
        let c2 = tx.create();
        tx.set_children(p_cap, &[c1, c2]);
        tx.edit::<TextContent>(p_cap).text("");
        tx.edit::<TextContent>(c1).text("First line\n");
        tx.edit::<TextContent>(c2).text("Second line clipped");

        tx.commit_into(&mut changes);
        (p_full, p_cap, a_link)
    };

    backend.commit(&store, &changes).expect("commit wrapping");
    let full_rect = backend.layout_of(para_unbounded).expect("full rect");
    let cap_rect = backend.layout_of(para_clamped).expect("capped rect");
    assert!(
        full_rect.height > cap_rect.height * 1.4,
        "explicit `\\n` must produce >= 2 lines while `max_lines=1` caps height: full={full_rect:?}, cap={cap_rect:?}"
    );

    // Inline link click & keyboard focus ring rendering.
    if backend.text_engine().has_system_fonts() {
        let lb = backend
            .inline_node_bounds(&store, para_unbounded, link_node)
            .expect("link bounds");
        let lx = lb.x + lb.width * 0.5;
        let ly = lb.y + lb.height * 0.5;
        assert!(backend.resolve_mouse(&store, nativeview_abi::InteractionEvent::PointerMove, lx, ly, &mut nativeview_abi::EventBatchBuf::new()).changed);
        assert_eq!(backend.current_cursor(&store), CursorKind::Pointer);
        assert!(backend.resolve_mouse(&store, nativeview_abi::InteractionEvent::PointerDown, lx, ly, &mut nativeview_abi::EventBatchBuf::new()).changed);
        let clicked = backend.resolve_mouse(&store, nativeview_abi::InteractionEvent::PointerUp, lx, ly, &mut nativeview_abi::EventBatchBuf::new()).clicked;
        assert_eq!(clicked, Some(link_node));

        backend.set_focused_node_with_modality(&store, Some(link_node), FocusModality::Keyboard);
        let mut buf = PixelBuffer::new(300, 300);
        backend.rasterize(&mut buf, ColorRgba::WHITE);
        let ring_px = count_matching_pixels(&buf, |c| {
            c.r.abs_diff(FOCUS_RING_COLOR.r) < 15
                && c.g.abs_diff(FOCUS_RING_COLOR.g) < 15
                && c.b.abs_diff(FOCUS_RING_COLOR.b) < 15
        });
        assert!(
            ring_px > 10,
            "keyboard-focused inline link must paint focus ring pixels, got {ring_px}"
        );
    }
}

#[test]
fn hidden_inline_link_is_not_hittable_and_padded_bordered_paragraph_aligns_geometry() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 360.0,
            height: 200.0,
            scale_factor: 1.0,
        },
    );

    let (para, hidden_link, visible_link) = {
        let mut tx = store.tx();
        let p = tx.create();
        let hl = tx.create();
        let vl = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[hl, vl]);
        tx.edit::<Layout>(p)
            .width(Length::points(300.0))
            .padding_left(Length::points(24.0))
            .padding_top(Length::points(16.0))
            .padding_right(Length::points(24.0))
            .padding_bottom(Length::points(16.0));
        tx.edit::<Visual>(p)
            .border_width(4.0)
            .border_color(Rgba::rgb(100, 116, 139));
        tx.edit::<Typography>(p).font_size(16.0);
        tx.edit::<TextContent>(p).text("");
        tx.edit::<Accessibility>(hl).role(Some(AriaRole::Link));
        tx.edit::<Interaction>(hl).cursor(CursorKind::Pointer).focusable(true);
        tx.edit::<Visual>(hl).visibility(Visibility::Hidden);
        tx.edit::<TextContent>(hl).text("HiddenLink ");
        tx.edit::<Accessibility>(vl).role(Some(AriaRole::Link));
        tx.edit::<Interaction>(vl).cursor(CursorKind::Pointer).focusable(true);
        tx.edit::<Typography>(vl).color(Rgba::rgb(220, 38, 38));
        tx.edit::<TextContent>(vl).text("VisibleLink");
        tx.commit_into(&mut changes);
        (p, hl, vl)
    };

    backend.commit(&store, &changes).expect("commit padded");
    if !backend.text_engine().has_system_fonts() {
        return;
    }

    let para_rect = backend.layout_of(para).expect("para rect");
    let vis_bounds = backend
        .inline_node_bounds(&store, para, visible_link)
        .expect("visible link bounds");
    let hid_bounds = backend
        .inline_node_bounds(&store, para, hidden_link)
        .expect("hidden link bounds");

    // Both runs must be shifted by padding (24, 16) + border (4, 4) = (28, 20).
    assert!(
        hid_bounds.x >= para_rect.x + 27.5 && hid_bounds.y >= para_rect.y + 19.5,
        "inline bounds must include padding + border inset: para={para_rect:?}, hid={hid_bounds:?}"
    );
    assert!(
        vis_bounds.x > hid_bounds.x + hid_bounds.width - 1.0,
        "visible link must sit right of hidden link: hid={hid_bounds:?}, vis={vis_bounds:?}"
    );

    // Hidden inline link must NOT hit-test (`None` or fallback to box, never `hidden_link`).
    let hit_hid = backend.hit_test_interaction(
        &store,
        hid_bounds.x + hid_bounds.width * 0.5,
        hid_bounds.y + hid_bounds.height * 0.5,
    );
    assert_ne!(
        hit_hid,
        Some(hidden_link),
        "visibility:hidden inline link must not be clickable/hoverable"
    );

    // Visible inline link at its inset bounds MUST hit-test and paint red ink inside those bounds.
    let hit_vis = backend.hit_test_interaction(
        &store,
        vis_bounds.x + vis_bounds.width * 0.5,
        vis_bounds.y + vis_bounds.height * 0.5,
    );
    assert_eq!(hit_vis, Some(visible_link));

    let mut buf = PixelBuffer::new(360, 200);
    backend.rasterize(&mut buf, ColorRgba::WHITE);
    let mut red_in_inset = 0usize;
    let mut red_in_gutter = 0usize;
    for y in 0..200u32 {
        for x in 0..360u32 {
            let px = buf.pixels()[(y * 360 + x) as usize];
            let r = ((px >> 16) & 0xFF) as u8;
            let g = ((px >> 8) & 0xFF) as u8;
            let b = (px & 0xFF) as u8;
            if r > 150 && g < 120 && b < 120 {
                if (x as f32) >= vis_bounds.x - 1.0 && (y as f32) >= para_rect.y + 19.0 {
                    red_in_inset += 1;
                } else {
                    red_in_gutter += 1;
                }
            }
        }
    }
    assert!(red_in_inset > 10, "expected red glyph pixels inside inset bounds");
    assert_eq!(red_in_gutter, 0, "glyph ink must not leak into top/left padding gutter");
}

#[test]
fn explicit_rtl_base_direction_orders_mixed_latin_and_arabic_in_rtl_order() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 120.0,
            scale_factor: 1.0,
        },
    );

    let (para, latin, arabic) = {
        let mut tx = store.tx();
        let p = tx.create();
        let l = tx.create();
        let a = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[l, a]);
        tx.edit::<Layout>(p)
            .width(Length::points(280.0))
            .direction(nativeview_tables::tables::Direction::Rtl);
        tx.edit::<Typography>(p).font_size(16.0);
        tx.edit::<TextContent>(p).text("");
        tx.edit::<TextContent>(l).text("Hello ");
        tx.edit::<TextContent>(a).text("مرحبا");
        tx.commit_into(&mut changes);
        (p, l, a)
    };

    backend.commit(&store, &changes).expect("commit rtl");
    if !backend.text_engine().has_system_fonts() {
        return;
    }
    let lb = backend.inline_node_bounds(&store, para, latin).expect("latin bounds");
    let ab = backend.inline_node_bounds(&store, para, arabic).expect("arabic bounds");
    // In an explicit RTL paragraph starting with Latin `"Hello "` followed by Arabic `"مرحبا"`,
    // `"Hello "` is visually placed to the RIGHT of `"مرحبا"` (RTL base order).
    assert!(
        lb.x > ab.x,
        "explicit Direction::Rtl must place leading Latin run visually right of trailing Arabic run: latin={lb:?}, arabic={ab:?}"
    );
}

#[test]
fn scroll_into_view_scrolls_ancestor_for_inline_link_and_supports_over_128_focused_runs() {
    use nativeview_tables::tables::{Scroll, ScrollAxes};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 240.0,
            height: 80.0,
            scale_factor: 1.0,
        },
    );

    // 140 inline runs (run 135 is a focusable inline Link placed past y=80 inside a Scroll box,
    // exercising BOTH `scroll_into_view` on inline nodes AND `focused_run_extra` for idx >= 128).
    let (scroller, para, deep_link) = {
        let mut tx = store.tx();
        let sc = tx.create();
        let p = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(240.0))
            .height(Length::points(80.0));
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        tx.edit::<Layout>(p).width(Length::points(220.0));
        tx.edit::<Visual>(p)
            .background(Rgba::rgb(248, 250, 252))
            .border_width(1.0)
            .border_color(Rgba::rgb(203, 213, 225));
        tx.edit::<Typography>(p).font_size(14.0);
        tx.edit::<TextContent>(p).text("");
        let mut children = Vec::with_capacity(140);
        let mut target_link = NodeId::NULL;
        for i in 0..140usize {
            let child = tx.create();
            if i == 135 {
                tx.edit::<Accessibility>(child).role(Some(AriaRole::Link));
                tx.edit::<Interaction>(child)
                    .cursor(CursorKind::Pointer)
                    .focusable(true);
                tx.edit::<Typography>(child).color(Rgba::rgb(37, 99, 235));
                tx.edit::<TextContent>(child).text("DeepLink135 ");
                target_link = child;
            } else {
                tx.edit::<TextContent>(child).text("word ");
            }
            children.push(child);
        }
        tx.set_children(p, &children);
        tx.set_children(sc, &[p]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, p, target_link)
    };

    backend.commit(&store, &changes).expect("commit 140-run scroll");
    if !backend.text_engine().has_system_fonts() {
        return;
    }

    assert_eq!(backend.scroll_offset(scroller).1, 0.0);
    assert!(
        backend.scroll_into_view(&store, deep_link),
        "scroll_into_view must resolve inline Link bounds and scroll ancestor container"
    );
    let sy = backend.scroll_offset(scroller).1;
    assert!(sy > 40.0, "expected scroll_y > 40 to reveal run 135, got {sy}");

    // Focusing run index 135 (>= 128) inside a background+bordered paragraph MUST take the in-place
    // focus update path and paint focus-ring pixels cleanly.
    backend.set_focused_node(&store, Some(deep_link));
    let link_bounds = backend
        .inline_node_bounds(&store, para, deep_link)
        .expect("deep link bounds");
    assert!(
        link_bounds.y >= -4.0 && link_bounds.y < 80.0,
        "after scroll_into_view, deep_link must lie inside 80px viewport: {link_bounds:?}"
    );
    let mut buf = PixelBuffer::new(240, 80);
    backend.rasterize(&mut buf, ColorRgba::WHITE);
    let ring_px = buf
        .pixels()
        .iter()
        .filter(|&&px| {
            let r = ((px >> 16) & 0xFF) as u8;
            let g = ((px >> 8) & 0xFF) as u8;
            let b = (px & 0xFF) as u8;
            b > 180 && r < 140 && g < 180
        })
        .count();
    assert!(
        ring_px > 10,
        "focused inline link at run index 135 (>= 128) must paint focus ring pixels, got {ring_px}"
    );
    // Repeated rasterize renders identical pixels.
    let mut buf2 = PixelBuffer::new(240, 80);
    backend.rasterize(&mut buf2, ColorRgba::WHITE);
    assert_eq!(buf.pixels(), buf2.pixels());
}

#[test]
fn in_place_paragraph_fast_path_handles_shadow_removal_concurrent_transform_and_clip_radius() {
    use nativeview_tables::tables::{BoxShadow, BoxShadows, Overflow, Transform};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 240.0,
            height: 120.0,
            scale_factor: 1.0,
        },
    );

    let (para, child) = {
        let mut tx = store.tx();
        let p = tx.create();
        let c = tx.create();
        tx.edit::<Layout>(p)
            .width(Length::points(120.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(p)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden)
            .border_radius(0.0);
        tx.set_resource(
            p,
            Visual::BOX_SHADOWS,
            Some(&BoxShadows::new([BoxShadow {
                offset_x: 0.0,
                offset_y: 12.0,
                blur_radius: 0.0,
                spread_radius: 0.0,
                color: Rgba::rgb(220, 38, 38),
                inset: false,
            }])),
        );
        tx.edit::<Transform>(p).translate_x(10.0);
        tx.edit::<Typography>(p).font_size(16.0);
        tx.edit::<TextContent>(p).text("");
        tx.edit::<Typography>(c).color(Rgba::rgb(15, 23, 42));
        tx.edit::<TextContent>(c).text("ShadowPara");
        tx.set_children(p, &[c]);
        tx.set_children(NodeId::ROOT, &[p]);
        tx.commit_into(&mut changes);
        (p, c)
    };
    backend.commit(&store, &changes).expect("initial shadow/transform commit");
    if !backend.text_engine().has_system_fonts() {
        return;
    }

    // Frame 1 paints red outer shadow below the 40px box (`y in 42..50`, `x in 14..120`).
    let mut f1 = PixelBuffer::new(240, 120);
    backend.rasterize(&mut f1, ColorRgba::WHITE);
    let count_red_below = |buf: &PixelBuffer| {
        let mut n = 0usize;
        for y in 42..50usize {
            for x in 14..120usize {
                let px = buf.pixels()[y * 240 + x];
                let r = ((px >> 16) & 0xFF) as u8;
                let g = ((px >> 8) & 0xFF) as u8;
                let b = (px & 0xFF) as u8;
                if r > 180 && g < 80 && b < 80 {
                    n += 1;
                }
            }
        }
        n
    };
    assert!(count_red_below(&f1) > 100, "Frame 1 must paint red outer shadow");

    // Frame 2 (PaintOnly): detach `Visual::BOX_SHADOWS` AND update inline child color ->
    // `try_update_paragraphs_in_place` MUST bail on `meta.shadow_len > 0` so zero stale red shadow stays.
    {
        let mut tx = store.tx();
        tx.set_resource(para, Visual::BOX_SHADOWS, None);
        tx.edit::<Typography>(child).color(Rgba::rgb(37, 99, 235));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("detach shadow commit");
    let mut f2 = PixelBuffer::new(240, 120);
    backend.rasterize(&mut f2, ColorRgba::WHITE);
    assert_eq!(
        count_red_below(&f2),
        0,
        "detaching BOX_SHADOWS with paragraph edit must clear stale outer shadow"
    );

    // Frame 3: mutate `Transform` (translate_x 10 -> 90) AND inline child color in one transaction ->
    // new transform MUST apply (blue text ink moves right to x >= 90, leaving x < 80 blank).
    {
        let mut tx = store.tx();
        tx.edit::<Transform>(para).translate_x(90.0);
        tx.edit::<Typography>(child).color(Rgba::rgb(29, 78, 216));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("concurrent transform + text commit");
    let mut f3 = PixelBuffer::new(240, 120);
    backend.rasterize(&mut f3, ColorRgba::WHITE);
    let mut left_ink = 0usize;
    let mut right_ink = 0usize;
    for y in 0..40usize {
        for x in 0..240usize {
            let px = f3.pixels()[y * 240 + x];
            let r = ((px >> 16) & 0xFF) as u8;
            let b = (px & 0xFF) as u8;
            if b > 160 && r < 100 {
                if x < 80 {
                    left_ink += 1;
                } else if x >= 90 {
                    right_ink += 1;
                }
            }
        }
    }
    assert_eq!(left_ink, 0, "old translate_x=10 position must be blank");
    assert!(right_ink > 10, "new translate_x=90 position must paint text, got {right_ink}");

    // Frame 4: borderless/backgroundless clipping paragraph updates `border_radius` 0 -> 18 alongside
    // an inline text edit -> `ClipNode.radius` MUST update to 18.0!
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(para).border_radius(18.0);
        tx.edit::<Typography>(child).color(Rgba::rgb(22, 163, 74));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("borderless clip radius commit");
    let clip = backend
        .scene()
        .clip_for_node(para)
        .expect("paragraph ClipNode present");
    assert!(
        clip.clips_children && (clip.radius - 18.0).abs() < 0.01,
        "borderless clipping paragraph border_radius update must update ClipNode.radius to 18.0, got {clip:?}"
    );
}

#[test]
fn scroll_into_view_on_inline_target_uses_paragraph_box_as_transform_origin() {
    use nativeview_tables::tables::{FlexDirection, Overflow, Scroll, ScrollAxes, Transform};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 240.0,
            height: 100.0,
            scale_factor: 1.0,
        },
    );

    // Tall paragraph (height 200, scaled 2x around its box center y=100) inside a 100px viewport
    // with a trailing 300px spacer so scroll_y is never clamped at 100.
    // An inline target on the last line near y=154..173 maps under scale(2) around y=100 to
    // `100 + 2 * (54..73) = 208..246`, requiring `sy > 130` (vs `sy < 95` with wrong target origin).
    let (scroller, bottom_link) = {
        let mut tx = store.tx();
        let sc = tx.create();
        let p = tx.create();
        let pre = tx.create();
        let lnk = tx.create();
        let spacer = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(240.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(sc)
            .width(Length::points(240.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        tx.edit::<Visual>(sc).overflow_y(Overflow::Scroll);
        tx.edit::<Layout>(p)
            .width(Length::points(220.0))
            .height(Length::points(200.0))
            .flex_shrink(0.0);
        tx.edit::<Transform>(p).scale_x(2.0).scale_y(2.0);
        tx.edit::<Typography>(p).font_size(16.0);
        tx.edit::<TextContent>(p).text("");
        tx.edit::<TextContent>(pre).text("L1\nL2\nL3\nL4\nL5\nL6\nL7\nL8\n");
        tx.edit::<Accessibility>(lnk).role(Some(AriaRole::Link));
        tx.edit::<Interaction>(lnk).cursor(CursorKind::Pointer).focusable(true);
        tx.edit::<TextContent>(lnk).text("BottomTarget");
        tx.edit::<Layout>(spacer)
            .width(Length::points(220.0))
            .height(Length::points(300.0))
            .flex_shrink(0.0);
        tx.set_children(p, &[pre, lnk]);
        tx.set_children(sc, &[p, spacer]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, lnk)
    };
    backend.commit(&store, &changes).expect("commit scaled inline scroll");
    if !backend.text_engine().has_system_fonts() {
        return;
    }

    assert!(backend.scroll_into_view(&store, bottom_link));
    let sy = backend.scroll_offset(scroller).1;
    // Unscaled bottom line ends around ~170..190 (requiring sy <= 90); scaled 2x around paragraph
    // center y=100 pushes the bottom line past y=240 (requiring sy > 130).
    assert!(
        sy > 130.0,
        "scaled paragraph transform origin must map bottom inline line past y=240 (expected sy > 130, got {sy})"
    );
}

#[test]
fn in_place_paragraph_z_index_change_resorts_stacking_context_without_dropping_resort() {
    use nativeview_tables::tables::Position;

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 160.0,
            height: 60.0,
            scale_factor: 1.0,
        },
    );

    let (para, span) = {
        let mut tx = store.tx();
        let p = tx.create();
        let s = tx.create();
        let cover = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(160.0))
            .height(Length::points(60.0));
        tx.edit::<Layout>(p)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(160.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(p).z_index(Some(1));
        tx.edit::<Typography>(p).font_size(20.0);
        tx.edit::<TextContent>(p).text("");
        tx.edit::<Typography>(s).color(Rgba::rgb(37, 99, 235));
        tx.edit::<TextContent>(s).text("ZOrderText");
        tx.set_children(p, &[s]);

        tx.edit::<Layout>(cover)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(160.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(cover)
            .background(Rgba::rgb(220, 38, 38))
            .z_index(Some(2));

        tx.set_children(NodeId::ROOT, &[p, cover]);
        tx.commit_into(&mut changes);
        (p, s)
    };

    backend.commit(&store, &changes).expect("initial z-order commit");
    if !backend.text_engine().has_system_fonts() {
        return;
    }

    let count_blue = |buf: &PixelBuffer| {
        count_matching_pixels(buf, |c| c.b > 160 && c.r < 120 && c.g < 140)
    };

    // Frame 1: `cover` (z=2) fully occludes `para` (z=1) -> 0 blue glyph pixels.
    let mut f1 = PixelBuffer::new(160, 60);
    backend.rasterize(&mut f1, ColorRgba::WHITE);
    assert_eq!(count_blue(&f1), 0, "z=2 sibling cover must initially occlude z=1 paragraph");

    // Frame 2 (PaintOnly): raise `para` above `cover` (z=1 -> z=5) + recolor inline child.
    // `try_update_paragraphs_in_place` must bail out read-only so `reemit_dirty_nodes_with_inheritance`
    // sees the z-index delta and resorts the parent stacking scope.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(para).z_index(Some(5));
        tx.edit::<Typography>(span).color(Rgba::rgb(29, 78, 216));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("raise paragraph z-index commit");
    let mut f2 = PixelBuffer::new(160, 60);
    backend.rasterize(&mut f2, ColorRgba::WHITE);
    let raised_blue = count_blue(&f2);
    assert!(
        raised_blue > 20,
        "raising paragraph z_index from 1 to 5 in a PaintOnly commit must resort stacking order and paint text above z=2 cover, got {raised_blue} blue pixels"
    );

    // Frame 3 (PaintOnly): lower `para` back below `cover` (z=5 -> z=0) + recolor inline child.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(para).z_index(Some(0));
        tx.edit::<Typography>(span).color(Rgba::rgb(37, 99, 235));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("lower paragraph z-index commit");
    let mut f3 = PixelBuffer::new(160, 60);
    backend.rasterize(&mut f3, ColorRgba::WHITE);
    assert_eq!(
        count_blue(&f3),
        0,
        "lowering paragraph z_index from 5 to 0 in a PaintOnly commit must resort stacking order behind z=2 cover"
    );
}

/// Layout measures a paragraph and paint shapes it again: at every width both must break the same
/// lines, or the box ends before its text and a scroll container cannot reach the last ones.
#[test]
fn the_box_of_a_paragraph_holds_all_of_its_lines_at_every_width() {
    let mut store = NodeStore::new();
    let (para, last) = {
        let mut tx = store.tx();
        let p = tx.create();
        tx.edit::<Visual>(p).border_width(1.0).border_color(Rgba::BLACK);
        tx.edit::<Typography>(p).font_size(14.0);
        tx.edit::<TextContent>(p).text("");
        let children: Vec<_> = (0..60)
            .map(|_| {
                let child = tx.create();
                tx.edit::<TextContent>(child).text("word ");
                child
            })
            .collect();
        tx.set_children(p, &children);
        tx.set_children(NodeId::ROOT, &[p]);
        tx.commit_into(&mut ChangeSet::default());
        (p, children[59])
    };

    // The space between the last line and the end of the box.
    let mut spare_at = |width: f32| -> Option<(f32, f32, LayoutRect, f32)> {
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(para).width(Length::points(width));
            tx.commit_into(&mut changes);
        }
        let mut backend = SkiaBackend::new();
        backend.set_viewport(SurfaceId::ROOT, Viewport { width: 300.0, height: 900.0, scale_factor: 1.0 });
        changes.created = vec![NodeId::ROOT, para];
        changes.created.extend_from_slice(store.children(para));
        backend.commit(&store, &changes).expect("commit");
        if !backend.text_engine().has_system_fonts() {
            return None;
        }
        let bounds = backend.layout_of(para).expect("paragraph");
        let line = backend.inline_node_bounds(&store, para, last).expect("last word");
        // What the engine measures at the width of the content, asked directly.
        let paragraphs = backend.layout_tree().scene().paragraphs().expect("paragraphs");
        let view = paragraphs.layout_paragraph_view(&store, para).expect("view");
        let (_, asked) = backend.text_engine().measure_paragraph_view(&view, Some(bounds.width - 2.0));
        Some((width, bounds.y + bounds.height - (line.y + line.height), line, asked - bounds.height + 2.0))
    };
    let mut wrong = Vec::new();
    for tenths in (1200..2400).step_by(7) {
        let Some(at) = spare_at(tenths as f32 / 10.0) else {
            return;
        };
        if !(-1.0..=2.0).contains(&at.1) {
            wrong.push(at);
        }
    }
    if let Some(&(width, ..)) = wrong.first() {
        let near: Vec<_> = (-10..=10).filter_map(|i| spare_at(width + i as f32 * 0.02)).map(|(w, spare, _, asked)| (w, spare, asked)).collect();
        panic!("(width, space below the last line, last word, height missing against the text engine): {wrong:?}\naround the first: {near:?}");
    }
}
