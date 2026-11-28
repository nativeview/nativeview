//! Comprehensive Skia multi-run inline attributed `text {}` tests:
//! - Software-vs-Skia (`--features skia`) multi-run pixel rendering (colors, bold, italic,
//!   background highlight, underline, strikethrough, `Visibility::Hidden`).
//! - Multi-run wrapping, `max_lines`, explicit `\n` (`br {}`).
//! - Mixed LTR/RTL BiDi hit-testing (`"See مرحبا docs"`) and trailing-whitespace no-clamp.
//! - Inherited `Typography`, `:hover` `StateRules`, inline `Link` click/cursor/focus ring.

use nve_abi::{ColorRgba, SurfaceId};
use nve_backend_skia::{
    CursorKind, FocusModality, PixelBuffer, SkiaBackend, FOCUS_RING_COLOR,
};
use nve_engine::{StoreBackend, Viewport};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
use nve_tables::interaction::{InteractionState, StateStyleRule};
use nve_tables::tables::{
    FontStyle, Interaction, Layout, Link, StateRules, TextContent, TextDecoration, Typography,
    Visibility, Visual,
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

    #[cfg(feature = "skia")]
    {
        use nve_backend_skia::gpu::GpuSurfaceBackend;
        use nve_backend_skia::CpuSkiaSurface;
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
        tx.edit::<Link>(r1).href("/rtl");
        tx.edit::<TextContent>(r1).text("مرحبا");
        tx.edit::<Link>(r2).href("/docs");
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
        let rules = StateRules::new(vec![StateStyleRule::new(
            InteractionState::HOVER,
            hover_patch,
        )]);

        tx.edit::<Layout>(p_full).width(Length::points(260.0));
        tx.edit::<Typography>(p_full).font_size(16.0);
        tx.edit::<TextContent>(p_full).text("");
        tx.edit::<Link>(a_link).href("/go");
        tx.edit::<Interaction>(a_link)
            .focusable(true)
            .state_rules(Some(rules));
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
        assert!(backend.pointer_move(&store, lx, ly));
        assert_eq!(backend.current_cursor(&store), CursorKind::Pointer);
        assert!(backend.pointer_down(&store, lx, ly));
        let (clicked, _) = backend.pointer_up_clicked(&store, lx, ly);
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
        tx.edit::<Link>(hl).href("/hidden");
        tx.edit::<Visual>(hl).visibility(Visibility::Hidden);
        tx.edit::<TextContent>(hl).text("HiddenLink ");
        tx.edit::<Link>(vl).href("/visible");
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
            .direction(nve_tables::tables::Direction::Rtl);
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
