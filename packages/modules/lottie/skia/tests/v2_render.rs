//! Headless Skia pixel-level rendering tests for `NVLT` v2 features:
//! (a) color & scalar slot overrides + `tint` + `INHERIT_TEXT_COLOR` (`Typography::color`),
//! (b) linear & radial gradients,
//! (c) dashed strokes leaving unpainted gaps,
//! (d) alpha & inverted-alpha track mattes,
//! (e) RTL directional mirroring,
//! (f) `LottieFiles/generative-icons`-style multi-style JSON with `slots`, `markers`, and `sid`.

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_lottie::{LottieAsset, LottieSlotOverrides, LottieSpec};
use nativeview_lottie_skia::LottieSkiaSystem;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{register_core_tables, Direction, Layout, Typography};

fn render_spec(
    w: u32,
    h: u32,
    setup: impl FnOnce(&mut nativeview_store::Transaction<'_>, NodeId),
) -> PixelBuffer {
    register_core_tables();
    let sys = LottieSkiaSystem::new();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(sys);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: w as f32,
            height: h as f32,
            scale_factor: 1.0,
        },
    );

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(w as f32))
            .height(Length::points(h as f32));
        let node = tx.create();
        tx.edit::<Layout>(node)
            .width(Length::points(w as f32))
            .height(Length::points(h as f32));
        setup(&mut tx, node);
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("commit");

    let mut surface = CpuSkiaSurface::new_with_scale(w, h, 1.0).expect("cpu surface");
    let mut buf = PixelBuffer::new(w, h);
    let (scene, reg) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
        .expect("render");
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    buf
}

#[test]
fn skia_slots_tint_and_inherit_text_color_render_expected_pixels() {
    let json = r#"{
      "v": "5.12.0", "fr": 60, "ip": 0, "op": 60, "w": 100, "h": 100,
      "slots": {
        "color.primary": { "p": { "a": 0, "k": [0.1, 0.1, 0.9, 1] } },
        "fill.opacity": { "p": { "a": 0, "k": 100 } }
      },
      "layers": [{
        "ty": 4, "ind": 1, "ip": 0, "op": 60,
        "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[50,50]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
        "shapes": [{"ty":"gr","it":[
          {"ty":"rc","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[80,80]},"r":{"a":0,"k":0}},
          {"ty":"fl","c":{"sid":"color.primary","a":0,"k":[0,0,0,1]},"o":{"sid":"fill.opacity","a":0,"k":100},"r":1},
          {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
        ]}]
      }]
    }"#;
    let asset = LottieAsset::from_json(json).expect("parse");

    // 1. Default slot value: blue
    let buf_def = render_spec(100, 100, |tx, node| {
        LottieSpec::new(asset.clone()).progress(Some(0.0)).apply_to(tx, node);
    });
    let (r, g, b) = buf_def.get_rgb(50, 50).unwrap();
    assert!(b > 200 && r < 40 && g < 40, "expected blue default, got ({r},{g},{b})");

    // 2. Explicit slot override: bright green + scalar opacity 50%
    let slots = LottieSlotOverrides::new()
        .with_color("color.primary", ColorRgba::rgb(0, 240, 0))
        .with_scalar("fill.opacity", 50.0)
        .build();
    let buf_slot = render_spec(100, 100, |tx, node| {
        LottieSpec::new(asset.clone())
            .progress(Some(0.0))
            .slots(Some(slots))
            .apply_to(tx, node);
    });
    let (r, g, b) = buf_slot.get_rgb(50, 50).unwrap();
    assert!(
        (100..=145).contains(&g) && r < 10 && b < 10,
        "expected ~50% green over black, got ({r},{g},{b})"
    );

    // 3. `inherit_text_color(true)` picks up parent `Typography::color` (bright red)
    let buf_text = render_spec(100, 100, |tx, node| {
        tx.edit::<Typography>(NodeId::ROOT).color(Rgba::rgb(240, 20, 20));
        LottieSpec::new(asset.clone())
            .progress(Some(0.0))
            .inherit_text_color(true)
            .apply_to(tx, node);
    });
    let (r, g, b) = buf_text.get_rgb(50, 50).unwrap();
    assert!(r > 220 && g < 35 && b < 35, "expected inherited red Typography::color, got ({r},{g},{b})");

    // 4. `tint` overrides `inherit_text_color`
    let buf_tint = render_spec(100, 100, |tx, node| {
        tx.edit::<Typography>(NodeId::ROOT).color(Rgba::rgb(240, 20, 20));
        LottieSpec::new(asset)
            .progress(Some(0.0))
            .inherit_text_color(true)
            .tint(Some(Rgba::rgb(250, 220, 0)))
            .apply_to(tx, node);
    });
    let (r, g, b) = buf_tint.get_rgb(50, 50).unwrap();
    assert!(r > 230 && g > 200 && b < 20, "expected yellow tint, got ({r},{g},{b})");
}

#[test]
fn skia_linear_and_radial_gradients_render_color_ramp() {
    let linear_json = r#"{
      "v": "5.12.0", "fr": 60, "ip": 0, "op": 60, "w": 100, "h": 100,
      "layers": [{
        "ty": 4, "ind": 1, "ip": 0, "op": 60,
        "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[50,50]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
        "shapes": [{"ty":"gr","it":[
          {"ty":"rc","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0}},
          {"ty":"gf","t":1,"s":{"a":0,"k":[-50,0]},"e":{"a":0,"k":[50,0]},"o":{"a":0,"k":100},"r":1,"g":{"p":2,"k":{"a":0,"k":[0,1,0,0,1,0,0,1]}}},
          {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
        ]}]
      }]
    }"#;
    let linear_asset = LottieAsset::from_json(linear_json).expect("linear");
    let buf = render_spec(100, 100, |tx, node| {
        LottieSpec::new(linear_asset).progress(Some(0.0)).apply_to(tx, node);
    });
    let left = buf.get_rgb(5, 50).unwrap();
    let mid = buf.get_rgb(50, 50).unwrap();
    let right = buf.get_rgb(95, 50).unwrap();
    assert!(left.0 > 220 && left.2 < 35, "left should be red: {left:?}");
    assert!(mid.0 > 100 && mid.2 > 100, "center should be purple blend: {mid:?}");
    assert!(right.2 > 220 && right.0 < 35, "right should be blue: {right:?}");

    let radial_json = r#"{
      "v": "5.12.0", "fr": 60, "ip": 0, "op": 60, "w": 100, "h": 100,
      "layers": [{
        "ty": 4, "ind": 1, "ip": 0, "op": 60,
        "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[50,50]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
        "shapes": [{"ty":"gr","it":[
          {"ty":"rc","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0}},
          {"ty":"gf","t":2,"s":{"a":0,"k":[0,0]},"e":{"a":0,"k":[50,0]},"h":{"a":0,"k":40},"a":{"a":0,"k":0},"o":{"a":0,"k":100},"r":1,"g":{"p":2,"k":{"a":0,"k":[0,0,1,0,1,0,0,1]}}},
          {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
        ]}]
      }]
    }"#;
    let radial_asset = LottieAsset::from_json(radial_json).expect("radial");
    let rbuf = render_spec(100, 100, |tx, node| {
        LottieSpec::new(radial_asset).progress(Some(0.0)).apply_to(tx, node);
    });
    // Focal point is shifted +20px in X (to x=70, y=50): green peak at focal, blue at corner.
    let focal_px = rbuf.get_rgb(70, 50).unwrap();
    let corner_px = rbuf.get_rgb(4, 4).unwrap();
    assert!(focal_px.1 > 210 && focal_px.2 < 45, "focal should be green: {focal_px:?}");
    assert!(corner_px.2 > 220 && corner_px.1 < 35, "corner should be blue: {corner_px:?}");
}

#[test]
fn skia_dashed_stroke_leaves_unpainted_gaps() {
    let json = r#"{
      "v": "5.12.0", "fr": 60, "ip": 0, "op": 60, "w": 120, "h": 40,
      "layers": [{
        "ty": 4, "ind": 1, "ip": 0, "op": 60,
        "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,20]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
        "shapes": [{"ty":"gr","it":[
          {"ty":"sh","ks":{"a":0,"k":{"v":[[10,0],[110,0]],"i":[[0,0],[0,0]],"o":[[0,0],[0,0]],"c":false}}},
          {"ty":"st","c":{"a":0,"k":[1,1,1,1]},"o":{"a":0,"k":100},"w":{"a":0,"k":10},"lc":1,"lj":1,"ml":4,"d":[{"n":"d","v":{"a":0,"k":20}},{"n":"g","v":{"a":0,"k":20}}]},
          {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
        ]}]
      }]
    }"#;
    let asset = LottieAsset::from_json(json).expect("parse dashed");
    let buf = render_spec(120, 40, |tx, node| {
        LottieSpec::new(asset).progress(Some(0.0)).apply_to(tx, node);
    });
    // Line runs x=10..110 with 20px dash, 20px gap:
    // Dash 1: [10..30], Gap 1: [30..50], Dash 2: [50..70], Gap 2: [70..90], Dash 3: [90..110]
    let d1 = buf.get_rgb(20, 20).unwrap();
    let g1 = buf.get_rgb(40, 20).unwrap();
    let d2 = buf.get_rgb(60, 20).unwrap();
    let g2 = buf.get_rgb(80, 20).unwrap();
    assert!(d1.0 > 220, "dash 1 should be white: {d1:?}");
    assert!(g1.0 < 15, "gap 1 should be black: {g1:?}");
    assert!(d2.0 > 220, "dash 2 should be white: {d2:?}");
    assert!(g2.0 < 15, "gap 2 should be black: {g2:?}");
}

#[test]
fn skia_alpha_and_inverted_alpha_track_mattes_clip_and_punch_holes() {
    let make_matte_json = |tt: u32| {
        format!(
            r#"{{
          "v": "5.12.0", "fr": 60, "ip": 0, "op": 60, "w": 100, "h": 100,
          "layers": [
            {{
              "ty": 4, "ind": 1, "td": 1, "ip": 0, "op": 60,
              "ks": {{"a":{{"a":0,"k":[0,0]}},"p":{{"a":0,"k":[50,50]}},"s":{{"a":0,"k":[100,100]}},"r":{{"a":0,"k":0}},"o":{{"a":0,"k":100}}}},
              "shapes": [{{"ty":"gr","it":[
                {{"ty":"el","p":{{"a":0,"k":[0,0]}},"s":{{"a":0,"k":[44,44]}}}},
                {{"ty":"fl","c":{{"a":0,"k":[1,1,1,1]}},"o":{{"a":0,"k":100}},"r":1}},
                {{"ty":"tr","a":{{"a":0,"k":[0,0]}},"p":{{"a":0,"k":[0,0]}},"s":{{"a":0,"k":[100,100]}},"r":{{"a":0,"k":0}},"o":{{"a":0,"k":100}}}}
              ]}}]
            }},
            {{
              "ty": 4, "ind": 2, "tt": {tt}, "ip": 0, "op": 60,
              "ks": {{"a":{{"a":0,"k":[0,0]}},"p":{{"a":0,"k":[50,50]}},"s":{{"a":0,"k":[100,100]}},"r":{{"a":0,"k":0}},"o":{{"a":0,"k":100}}}},
              "shapes": [{{"ty":"gr","it":[
                {{"ty":"rc","p":{{"a":0,"k":[0,0]}},"s":{{"a":0,"k":[90,90]}},"r":{{"a":0,"k":0}}}},
                {{"ty":"fl","c":{{"a":0,"k":[1,0.1,0.1,1]}},"o":{{"a":0,"k":100}},"r":1}},
                {{"ty":"tr","a":{{"a":0,"k":[0,0]}},"p":{{"a":0,"k":[0,0]}},"s":{{"a":0,"k":[100,100]}},"r":{{"a":0,"k":0}},"o":{{"a":0,"k":100}}}}
              ]}}]
            }}
          ]
        }}"#
        )
    };

    // Alpha matte (tt=1): center inside circle is red; outer corner of square (15, 15) is clipped to black!
    let alpha_asset = LottieAsset::from_json(&make_matte_json(1)).expect("alpha matte");
    let alpha_buf = render_spec(100, 100, |tx, node| {
        LottieSpec::new(alpha_asset).progress(Some(0.0)).apply_to(tx, node);
    });
    let center = alpha_buf.get_rgb(50, 50).unwrap();
    let corner = alpha_buf.get_rgb(15, 15).unwrap();
    assert!(center.0 > 220 && center.1 < 40, "alpha matte center should be red: {center:?}");
    assert!(corner.0 < 15 && corner.1 < 15 && corner.2 < 15, "alpha matte outer corner should be clipped: {corner:?}");

    // Inverted alpha matte (tt=2): center circle is punched out (black); outer corner (15, 15) stays red!
    let inv_asset = LottieAsset::from_json(&make_matte_json(2)).expect("inv matte");
    let inv_buf = render_spec(100, 100, |tx, node| {
        LottieSpec::new(inv_asset).progress(Some(0.0)).apply_to(tx, node);
    });
    let inv_center = inv_buf.get_rgb(50, 50).unwrap();
    let inv_corner = inv_buf.get_rgb(15, 15).unwrap();
    assert!(inv_center.0 < 15 && inv_center.1 < 15, "inverted matte center must be punched out: {inv_center:?}");
    assert!(inv_corner.0 > 220 && inv_corner.1 < 40, "inverted matte outer corner must stay red: {inv_corner:?}");
}

#[test]
fn skia_rtl_mirror_flips_asymmetric_geometry_horizontally() {
    // Asymmetric square on the LEFT side (x=20, w=30 -> covers x=5..35)
    let json = r#"{
      "v": "5.12.0", "fr": 60, "ip": 0, "op": 60, "w": 100, "h": 100,
      "layers": [{
        "ty": 4, "ind": 1, "ip": 0, "op": 60,
        "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[20,50]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
        "shapes": [{"ty":"gr","it":[
          {"ty":"rc","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[30,60]},"r":{"a":0,"k":0}},
          {"ty":"fl","c":{"a":0,"k":[0.2,0.8,1.0,1]},"o":{"a":0,"k":100},"r":1},
          {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
        ]}]
      }]
    }"#;
    let asset = LottieAsset::from_json(json).expect("parse asym");

    let ltr = render_spec(100, 100, |tx, node| {
        LottieSpec::new(asset.clone())
            .progress(Some(0.0))
            .mirror_directional(true)
            .apply_to(tx, node);
    });
    assert!(ltr.get_rgb(20, 50).unwrap().2 > 220, "LTR should paint left");
    assert!(ltr.get_rgb(80, 50).unwrap().2 < 15, "LTR should leave right empty");

    let rtl = render_spec(100, 100, |tx, node| {
        tx.edit::<Layout>(NodeId::ROOT).direction(Direction::Rtl);
        LottieSpec::new(asset)
            .progress(Some(0.0))
            .mirror_directional(true)
            .apply_to(tx, node);
    });
    assert!(rtl.get_rgb(20, 50).unwrap().2 < 15, "RTL mirrored should leave left empty");
    assert!(rtl.get_rgb(80, 50).unwrap().2 > 220, "RTL mirrored should paint right");
}

#[test]
fn skia_generative_icons_style_switching_outline_solid_duotone() {
    // Representative LottieFiles/generative-icons icon structure:
    // - Semantic slots: color.primary, color.secondary, style.solid, style.tint, style.outline, style.outline.width
    // - Markers: idle, action
    let icon_json = r#"{
      "v": "5.12.0", "fr": 60, "ip": 0, "op": 60, "w": 100, "h": 100,
      "markers": [
        { "cm": "idle", "tm": 0, "dr": 1 },
        { "cm": "action", "tm": 0, "dr": 60 }
      ],
      "slots": {
        "color.primary": { "p": { "a": 0, "k": [0.1, 0.5, 1.0, 1] } },
        "color.secondary": { "p": { "a": 0, "k": [1.0, 0.6, 0.1, 1] } },
        "style.solid": { "p": { "a": 0, "k": 0 } },
        "style.tint": { "p": { "a": 0, "k": 0 } },
        "style.outline": { "p": { "a": 0, "k": 100 } },
        "style.outline.width": { "p": { "a": 0, "k": 8 } }
      },
      "layers": [{
        "ty": 4, "ind": 1, "ip": 0, "op": 60,
        "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[50,50]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
        "shapes": [{
          "ty": "gr",
          "it": [
            {"ty":"rc","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[70,70]},"r":{"a":0,"k":12}},
            {"ty":"st","c":{"sid":"color.primary","a":0,"k":[0,0,0,1]},"o":{"sid":"style.outline","a":0,"k":100},"w":{"sid":"style.outline.width","a":0,"k":8},"lc":2,"lj":2,"ml":4},
            {"ty":"fl","c":{"sid":"color.primary","a":0,"k":[0,0,0,1]},"o":{"sid":"style.solid","a":0,"k":0},"r":1},
            {"ty":"fl","c":{"sid":"color.secondary","a":0,"k":[0,0,0,1]},"o":{"sid":"style.tint","a":0,"k":0},"r":1},
            {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
          ]
        }]
      }]
    }"#;

    let asset = LottieAsset::from_json(icon_json).expect("parse generative-icons JSON");
    assert!(asset.marker("action").is_some());
    assert_eq!(asset.header().slot_count, 6);

    // Outline style (default): center (50,50) is empty/black; border (15,50) is primary blue!
    let outline_buf = render_spec(100, 100, |tx, node| {
        LottieSpec::new(asset.clone()).progress(Some(0.0)).apply_to(tx, node);
    });
    assert!(outline_buf.get_rgb(50, 50).unwrap().2 < 15, "outline center must be hollow");
    assert!(outline_buf.get_rgb(15, 50).unwrap().2 > 200, "outline border must be primary blue");

    // Solid style: toggle style.solid=100, style.outline=0, color.primary=purple
    let solid_slots = LottieSlotOverrides::new()
        .with_color("color.primary", ColorRgba::rgb(180, 40, 240))
        .with_scalar("style.solid", 100.0)
        .with_scalar("style.outline", 0.0)
        .build();
    let solid_buf = render_spec(100, 100, |tx, node| {
        LottieSpec::new(asset.clone())
            .progress(Some(0.0))
            .slots(Some(solid_slots))
            .apply_to(tx, node);
    });
    let sc = solid_buf.get_rgb(50, 50).unwrap();
    assert!(sc.0 > 160 && sc.2 > 220 && sc.1 < 55, "solid center must be purple: {sc:?}");

    // Duotone style: outline=100 (primary cyan) + tint=100 (secondary orange)
    let duotone_slots = LottieSlotOverrides::new()
        .with_color("color.primary", ColorRgba::rgb(0, 220, 240))
        .with_color("color.secondary", ColorRgba::rgb(240, 140, 20))
        .with_scalar("style.outline", 100.0)
        .with_scalar("style.solid", 0.0)
        .with_scalar("style.tint", 100.0)
        .build();
    let duo_buf = render_spec(100, 100, |tx, node| {
        LottieSpec::new(asset)
            .progress(Some(0.0))
            .slots(Some(duotone_slots))
            .apply_to(tx, node);
    });
    let dc = duo_buf.get_rgb(50, 50).unwrap();
    let db = duo_buf.get_rgb(15, 50).unwrap();
    assert!(dc.0 > 220 && dc.1 > 120 && dc.2 < 40, "duotone center must be orange: {dc:?}");
    assert!(db.0 < 30 && db.1 > 200 && db.2 > 220, "duotone border must be cyan: {db:?}");
}
