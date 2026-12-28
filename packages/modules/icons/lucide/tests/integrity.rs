//! End-to-end integrity, decode, bounding-box sanity, reproducibility, alias, and metadata tests
//! for `nativeview-icons-lucide`.

use std::collections::HashSet;

use nativeview_icons::{is_directional_icon_name, IconPack, IconRegistry, OwnedIconPack};
use nativeview_icons_lucide::{
    build_pack, build_pack_with_names, get, icon_pack, lookup, mount, pack, IconId, ALIASES, ALL,
    ARROW_DOWN_WIDE_NARROW, ARROW_LEFT, ARROW_RIGHT, ARROW_UP_NARROW_WIDE, AUTHOR, CHECK,
    CHECK_CIRCLE, CHEVRON_DOWN, CIRCLE_CHECK, EDIT, EXTERNAL_LINK, FILTER, FUNNEL, HOME, HOUSE,
    LICENSE_SPDX, PACK, PACK_BYTES, PACK_VERSION, PANEL_LEFT, PREFIX, SEARCH, SIDEBAR, SORT_ASC,
    SORT_DESC, SPARKLES, SQUARE_PEN,
};
use nativeview_svg::{Paint, StrokeCap, StrokeJoin, VectorPathCmd};

fn compute_bounds(cmds: &[VectorPathCmd]) -> Option<(f32, f32, f32, f32)> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut count = 0usize;

    let mut include = |x: f32, y: f32| {
        assert!(x.is_finite() && y.is_finite(), "non-finite path coord ({x}, {y})");
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
        count += 1;
    };

    for &cmd in cmds {
        match cmd {
            VectorPathCmd::MoveTo(x, y) | VectorPathCmd::LineTo(x, y) => include(x, y),
            VectorPathCmd::QuadTo(cx, cy, x, y) => {
                include(cx, cy);
                include(x, y);
            }
            VectorPathCmd::CubicTo(x1, y1, x2, y2, x, y) => {
                include(x1, y1);
                include(x2, y2);
                include(x, y);
            }
            VectorPathCmd::Close => {}
        }
    }

    (count > 0).then_some((min_x, min_y, max_x, max_y))
}

#[test]
fn bundled_pack_reproduces_byte_for_byte_from_catalog() {
    let rebuilt = build_pack().expect("reproducible build_pack");
    assert_eq!(
        rebuilt.as_slice(),
        PACK_BYTES,
        "assets/pack.nvpack drifted from src/catalog/; run `cargo run -p nativeview-icons-lucide --features builder --example rebuild_pack`"
    );

    let compact = build_pack_with_names(false).expect("build without names");
    assert!(
        compact.len() < rebuilt.len(),
        "omitting name table should reduce pack size"
    );
    let compact_pack = IconPack::parse(&compact).expect("parse compact pack");
    assert_eq!(compact_pack.len(), ALL.len());
    assert!(!compact_pack.header().has_names());
}

#[test]
fn every_icon_decodes_cleanly_with_valid_stroke_bounds_and_flags() {
    let parsed = icon_pack().expect("parse PACK_BYTES");
    assert_eq!(parsed.prefix(), PREFIX);
    assert_eq!(parsed.info().license_spdx, LICENSE_SPDX);
    assert_eq!(parsed.info().author, AUTHOR);
    assert_eq!(parsed.info().version, PACK_VERSION);
    assert_eq!(parsed.len(), ALL.len());
    assert_eq!(PACK.len(), ALL.len());
    assert_eq!(pack().len(), ALL.len());
    assert!(parsed.header().has_names());

    let owned = OwnedIconPack::from_bytes(PACK_BYTES).expect("owned pack");
    let registry = IconRegistry::new();
    mount(&registry);

    let mut seen_hashes = HashSet::with_capacity(ALL.len());
    let mut seen_names = HashSet::with_capacity(ALL.len());

    for &icon_id in ALL {
        assert!(seen_names.insert(icon_id.name()), "duplicate name {}", icon_id.name());
        assert_eq!(
            icon_id.mirror_rtl(),
            is_directional_icon_name(icon_id.name()),
            "RTL flag mismatch for {}",
            icon_id.name()
        );
        assert_eq!(IconId::by_name(icon_id.name()), Some(icon_id));
        assert_eq!(IconId::by_name(icon_id.id()), Some(icon_id));

        let static_resolved = icon_id
            .resolve()
            .unwrap_or_else(|| panic!("static resolve failed for {}", icon_id.id()));
        assert_eq!(get(icon_id), Some(static_resolved.clone()));
        assert_eq!(lookup(icon_id.name()), Some(static_resolved.clone()));
        assert_eq!(lookup(icon_id.id()), Some(static_resolved.clone()));
        assert!(
            static_resolved.picture.as_static_words().is_some(),
            "{} must borrow &'static [u32] words",
            icon_id.id()
        );

        let borrowed_resolved = parsed
            .get(icon_id.id())
            .unwrap_or_else(|| panic!("IconPack::get failed for {}", icon_id.id()));
        let owned_resolved = owned
            .get_name(icon_id.name())
            .unwrap_or_else(|| panic!("OwnedIconPack::get_name failed for {}", icon_id.id()));
        let reg_resolved = registry
            .resolve(icon_id.id())
            .unwrap_or_else(|| panic!("IconRegistry::resolve failed for {}", icon_id.id()));

        assert_eq!(static_resolved.flags, icon_id.flags());
        assert_eq!(borrowed_resolved.flags, icon_id.flags());
        assert_eq!(owned_resolved.flags, icon_id.flags());
        assert_eq!(reg_resolved.flags, icon_id.flags());
        assert_eq!(
            static_resolved.picture.content_hash,
            borrowed_resolved.picture.content_hash
        );
        assert_eq!(
            static_resolved.picture.content_hash,
            owned_resolved.picture.content_hash
        );
        assert_eq!(
            static_resolved.picture.content_hash,
            reg_resolved.picture.content_hash
        );

        assert!(
            seen_hashes.insert(static_resolved.picture.content_hash),
            "duplicate geometry content_hash detected on {}",
            icon_id.id()
        );

        let pic = &static_resolved.picture;
        assert_eq!(pic.view_box, (0.0, 0.0, 24.0, 24.0), "viewBox for {}", icon_id.id());
        assert!(pic.has_current_color(), "expected currentColor on {}", icon_id.id());
        assert!(!static_resolved.flags.multicolor(), "unexpected multicolor on {}", icon_id.id());

        let shapes = pic.shapes();
        assert!(!shapes.is_empty(), "empty shapes for {}", icon_id.id());

        let mut icon_min_x = f32::INFINITY;
        let mut icon_min_y = f32::INFINITY;
        let mut icon_max_x = f32::NEG_INFINITY;
        let mut icon_max_y = f32::NEG_INFINITY;

        for shape in shapes.iter() {
            assert_eq!(shape.fill, None, "unexpected fill on {}", icon_id.id());
            assert_eq!(
                shape.stroke,
                Some(Paint::CURRENT_COLOR),
                "expected currentColor stroke on {}",
                icon_id.id()
            );
            assert_eq!(shape.stroke_width, 2.0, "stroke_width on {}", icon_id.id());
            assert_eq!(shape.stroke_cap, StrokeCap::Round, "stroke_cap on {}", icon_id.id());
            assert_eq!(shape.stroke_join, StrokeJoin::Round, "stroke_join on {}", icon_id.id());

            let (sx0, sy0, sx1, sy1) = compute_bounds(&shape.path)
                .unwrap_or_else(|| panic!("empty path commands on {}", icon_id.id()));
            icon_min_x = icon_min_x.min(sx0);
            icon_min_y = icon_min_y.min(sy0);
            icon_max_x = icon_max_x.max(sx1);
            icon_max_y = icon_max_y.max(sy1);
        }

        // Allow slight cubic-arc control-point overhang while keeping all strokes inside the
        // 24x24 viewBox neighborhood and rejecting degenerate/collapsed paths.
        assert!(
            icon_min_x >= -1.0 && icon_max_x <= 25.0 && icon_min_y >= -1.0 && icon_max_y <= 25.0,
            "bounding box out of 24x24 bounds for {}: ({icon_min_x}, {icon_min_y})..({icon_max_x}, {icon_max_y})",
            icon_id.id()
        );
        let width = icon_max_x - icon_min_x;
        let height = icon_max_y - icon_min_y;
        assert!(
            width >= 4.0 || height >= 4.0,
            "degenerate tiny bounds for {}: {width}x{height}",
            icon_id.id()
        );
    }

    // Embedded name table matches ALL 1-to-1.
    let pack_names: HashSet<&str> = parsed.iter_names().map(|(name, _)| name).collect();
    assert_eq!(pack_names, seen_names);
}

#[test]
fn aliases_lookup_edge_cases_suggestions_and_rtl_semantics() {
    assert_eq!(CHECK.name(), "check");
    assert_eq!(CHECK.id(), "lucide:check");
    assert_eq!(CHECK.to_string(), "lucide:check");
    assert_eq!(CHECK.as_ref(), "lucide:check");

    // Canonical 0.511.0 constants and ergonomic aliases are identical values.
    assert_eq!(EDIT, SQUARE_PEN);
    assert_eq!(FILTER, FUNNEL);
    assert_eq!(HOME, HOUSE);
    assert_eq!(CHECK_CIRCLE, CIRCLE_CHECK);
    assert_eq!(SIDEBAR, PANEL_LEFT);
    assert_eq!(SORT_ASC, ARROW_UP_NARROW_WIDE);
    assert_eq!(SORT_DESC, ARROW_DOWN_WIDE_NARROW);

    for &(alias, target) in ALIASES {
        assert_eq!(IconId::by_name(alias), Some(target), "alias {alias}");
        assert_eq!(
            IconId::by_name(&format!("lucide:{alias}")),
            Some(target),
            "prefixed alias lucide:{alias}"
        );
        assert_eq!(lookup(alias), target.resolve(), "lookup({alias})");
        assert_eq!(
            lookup(&format!("lucide:{alias}")),
            target.resolve(),
            "lookup(lucide:{alias})"
        );
    }

    assert!(ARROW_LEFT.mirror_rtl());
    assert!(ARROW_RIGHT.mirror_rtl());
    assert!(EXTERNAL_LINK.mirror_rtl());
    assert!(PANEL_LEFT.mirror_rtl());
    assert!(SIDEBAR.mirror_rtl());
    assert!(!CHECK.mirror_rtl());
    assert!(!CHEVRON_DOWN.mirror_rtl());
    assert!(!SEARCH.mirror_rtl());
    assert!(!SPARKLES.mirror_rtl());

    // Unknown names and wrong prefixes return None cleanly without panicking.
    assert_eq!(IconId::by_name(""), None);
    assert_eq!(IconId::by_name("lucide:"), None);
    assert_eq!(IconId::by_name("mdi:search"), None);
    assert_eq!(IconId::by_name("mdi:edit"), None);
    assert_eq!(IconId::by_name("does-not-exist"), None);
    assert_eq!(lookup(""), None);
    assert_eq!(lookup("mdi:search"), None);
    assert_eq!(lookup("mdi:edit"), None);
    assert_eq!(lookup("lucide:does-not-exist"), None);

    // Fuzzy typo suggestions work over the bundled pack.
    let parsed = IconPack::parse(PACK_BYTES).expect("parse");
    assert_eq!(parsed.suggest("serch", 1), vec!["search"]);
    assert!(parsed.suggest("chevon-down", 3).contains(&"chevron-down"));
}
