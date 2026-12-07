//! Unit tests of [`super`]: query evaluation, container selection, and `ContainerRules` ingress.

use nativeview_abi::Key64;
use nativeview_store::{FlatResource, ResourceId, RowPatch, ValidatedWords};

use super::*;
use crate::style_ext::StylePatchExt;
use crate::tables::{Display, Visual};

#[test]
fn container_query_half_open_boundaries_and_axes() {
    let narrow = ContainerQuery::max_width(479);
    let wide = ContainerQuery::min_width(480);

    // No ancestor container never matches.
    assert!(!narrow.matches(&ContainerEnv::NONE));
    assert!(!wide.matches(&ContainerEnv::NONE));

    // Adjacent breakpoints partition the real line cleanly at 480.0.
    assert!(narrow.matches(&ContainerEnv::inline_size(479.0)));
    assert!(narrow.matches(&ContainerEnv::inline_size(479.98)));
    assert!(!narrow.matches(&ContainerEnv::inline_size(480.0)));
    assert!(!wide.matches(&ContainerEnv::inline_size(479.99)));
    assert!(wide.matches(&ContainerEnv::inline_size(480.0)));

    // Non-finite dimensions never match.
    assert!(!wide.matches(&ContainerEnv::inline_size(f32::NAN)));
    assert!(!wide.matches(&ContainerEnv::inline_size(f32::INFINITY)));

    // Height query against inline-size container returns false; against size container works.
    let tall = ContainerQuery::min_height(200).and_max_height(400);
    assert!(!tall.matches(&ContainerEnv::inline_size(600.0)));
    assert!(!tall.matches(&ContainerEnv::size(600.0, 199.9)));
    assert!(tall.matches(&ContainerEnv::size(600.0, 200.0)));
    assert!(tall.matches(&ContainerEnv::size(600.0, 400.9)));
    assert!(!tall.matches(&ContainerEnv::size(600.0, 401.0)));

    // An `inline-size` container inside a `size` container: width queries use the nearest
    // (inline) container, height queries skip it for the outer `size` container, and a
    // combined query reads both axes from that `size` container.
    let nested = ContainerEnv::size(900.0, 300.0).nested(ContainerType::InlineSize, 250.0, 0.0);
    assert_eq!(nested.inline_pt, Some(250.0));
    assert!(ContainerQuery::max_width(299).matches(&nested));
    assert!(tall.matches(&nested));
    assert!(ContainerQuery::min_width(800).and_min_height(250).matches(&nested));
    assert!(!ContainerQuery::max_width(299).and_min_height(250).matches(&nested));
    // A `size` container resets both; `normal` is transparent.
    assert_eq!(nested.nested(ContainerType::Size, 10.0, 20.0), ContainerEnv::size(10.0, 20.0));
    assert_eq!(nested.nested(ContainerType::Normal, 10.0, 20.0), nested);

    // Combined width + height query.
    let combo = ContainerQuery::width_range(300, 600).and_min_height(150);
    assert!(combo.matches(&ContainerEnv::size(450.0, 200.0)));
    assert!(!combo.matches(&ContainerEnv::inline_size(450.0)));
    assert!(!combo.matches(&ContainerEnv::size(299.0, 200.0)));
}

#[test]
fn container_rules_validation_rejects_corrupt_and_empty_queries() {
    assert!(!ContainerQuery::EMPTY.is_valid());
    assert!(!ContainerQuery::EMPTY.matches(&ContainerEnv::size(500.0, 500.0)));
    assert!(!ContainerQuery::width_range(500, 400).is_valid());
    assert!(!ContainerQuery::height_range(300, 200).is_valid());

    // Producer rejects invalid queries without allocating/mutating `out`.
    let mut empty_buf = Vec::new();
    let bad_rules = ContainerRules::new(vec![ContainerRule::new(
        ContainerQuery::EMPTY,
        RowPatch::new().opacity(0.5),
    )]);
    assert!(!bad_rules.write_words(&mut empty_buf));
    assert_eq!(empty_buf.capacity(), 0);

    let inverted = ContainerRules::new(vec![ContainerRule::new(
        ContainerQuery::width_range(600, 300),
        RowPatch::new().opacity(0.5),
    )]);
    assert!(!inverted.write_words(&mut empty_buf));
    assert_eq!(empty_buf.capacity(), 0);

    // Wire validation rejects empty slice, huge count, unknown flags, non-zero pad, empty query, inverted range.
    assert!(!ContainerRules::validate(&[]));
    assert!(!ContainerRules::validate(&[0x7FFF_FFFF]));
    let mut patch_words = Vec::new();
    assert!(RowPatch::new().opacity(0.5).write_words(&mut patch_words));
    let make_raw = |w0: u32, w1: u32, w2: u32| -> Vec<u32> {
        let mut v = vec![1, w0, w1, w2, patch_words.len() as u32];
        v.extend_from_slice(&patch_words);
        v
    };
    assert!(!ContainerRules::validate(&make_raw(0, 0, 0))); // empty query
    assert!(!ContainerRules::validate(&make_raw(0, 0, 1 << 4))); // HAS_NAME with empty query + no name words
    assert!(!ContainerRules::validate(&make_raw(400, 0, u32::from(CONTAINER_FLAG_HAS_MIN_WIDTH) | (1 << 5)))); // unknown flag bit
    assert!(!ContainerRules::validate(&make_raw(
        400,
        0,
        u32::from(CONTAINER_FLAG_HAS_MIN_WIDTH) | (1 << 8),
    ))); // non-zero _pad
    assert!(!ContainerRules::validate(&make_raw(
        500 | (400 << 16),
        0,
        u32::from(CONTAINER_FLAG_HAS_MIN_WIDTH | CONTAINER_FLAG_HAS_MAX_WIDTH),
    ))); // min_w > max_w
    assert!(!ContainerRules::validate(&make_raw(
        0,
        500 | (400 << 16),
        u32::from(CONTAINER_FLAG_HAS_MIN_HEIGHT | CONTAINER_FLAG_HAS_MAX_HEIGHT),
    ))); // min_h > max_h

    // `@container` may not switch a node into `display: contents` (producer and wire).
    let contents = ContainerRules::new(vec![ContainerRule::new(
        ContainerQuery::min_width(1),
        RowPatch::new().display(Display::Contents),
    )]);
    let mut cbuf = Vec::new();
    assert!(!contents.write_words(&mut cbuf));
    assert!(cbuf.is_empty());
    let mut contents_patch = Vec::new();
    assert!(RowPatch::new().display(Display::Contents).write_words(&mut contents_patch));
    let mut raw = vec![1, 1, 0, u32::from(CONTAINER_FLAG_HAS_MIN_WIDTH), contents_patch.len() as u32];
    raw.extend_from_slice(&contents_patch);
    assert!(!ContainerRules::validate(&raw));
    let mut grid = Vec::new();
    assert!(ContainerRules::new(vec![ContainerRule::new(
        ContainerQuery::min_width(1),
        RowPatch::new().display(Display::Grid),
    )])
    .write_words(&mut grid));
    assert!(ContainerRules::validate(&grid));

    // Valid roundtrip + child resource visitation.
    let child_id = ResourceId::new(77, 1);
    let valid = ContainerRules::new(vec![ContainerRule::new(
        ContainerQuery::min_width(400).and_max_height(800),
        RowPatch::new().opacity(0.75).grid_cols_id(child_id),
    )]);
    let mut buf = Vec::new();
    assert!(valid.write_words(&mut buf));
    assert!(ContainerRules::validate(&buf));
    let vw = ValidatedWords::<ContainerRules>::try_new(&buf).unwrap();
    let view = ContainerRules::view(vw);
    assert_eq!(view.len(), 1);
    let (q, pv) = view.iter().next().unwrap();
    assert_eq!(q, ContainerQuery::min_width(400).and_max_height(800));
    assert_eq!(pv.get_prop(Visual::OPACITY), Some(0.75));
    let mut visited = Vec::new();
    ContainerRules::child_resources(&buf, &mut |id| visited.push(id));
    assert_eq!(visited, vec![child_id]);
}

#[test]
fn container_name_validation_and_named_rule_wire_roundtrip() {
    for valid in ["sidebar", "card-1", "_panel", "-webkit-box", "A_Z-09"] {
        assert!(is_valid_container_name(valid), "{valid:?} should be valid");
        assert_ne!(container_name_key(valid).0, 0);
    }
    for invalid in [
        "",
        "none",
        "NONE",
        "and",
        "Not",
        "OR",
        "initial",
        "INITIAL",
        "inherit",
        "unset",
        "revert",
        "revert-layer",
        "REVERT-LAYER",
        "default",
        "Default",
        "1card",
        "-1card",
        "--custom",
        "-",
        "foo bar",
        "foo;color:red",
        "foo{x}",
        "foo(1)",
        "card\nbody",
        &"a".repeat(MAX_CONTAINER_NAME_BYTES + 1),
    ] {
        assert!(!is_valid_container_name(invalid), "{invalid:?} must be rejected");
        assert_eq!(container_name_key(invalid), Key64(0));
    }

    // Producer rejects invalid names without mutating `out`.
    let mut bad_buf = Vec::new();
    let bad = ContainerRules::new(vec![ContainerRule::named(
        "foo;color:red",
        ContainerQuery::min_width(400),
        RowPatch::new().opacity(0.5),
    )]);
    assert!(!bad.write_words(&mut bad_buf));
    assert_eq!(bad_buf.capacity(), 0);

    // Mixed named + unnamed roundtrip through flat words.
    let child_id = ResourceId::new(88, 2);
    let rules = ContainerRules::new(vec![
        ContainerRule::named(
            "sidebar",
            ContainerQuery::min_width(480),
            RowPatch::new().opacity(0.6).grid_cols_id(child_id),
        ),
        ContainerRule::new(ContainerQuery::max_width(300), RowPatch::new().opacity(0.4)),
    ]);
    let mut buf = Vec::new();
    assert!(rules.write_words(&mut buf));
    assert!(ContainerRules::validate(&buf));
    let vw = ValidatedWords::<ContainerRules>::try_new(&buf).unwrap();
    let view = ContainerRules::view(vw);
    assert_eq!(view.len(), 2);
    let items: Vec<_> = view.iter_named().collect();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].name.as_ref().map(ContainerNameBuf::as_str), Some("sidebar"));
    assert_eq!(items[0].name_key, container_name_key("sidebar"));
    assert!(items[0].query.has_name());
    assert_eq!(items[0].patch.get_prop(Visual::OPACITY), Some(0.6));
    assert_eq!(items[1].name, None);
    assert_eq!(items[1].name_key, Key64(0));
    assert!(!items[1].query.has_name());
    assert_eq!(items[1].patch.get_prop(Visual::OPACITY), Some(0.4));

    let mut visited = Vec::new();
    ContainerRules::child_resources(&buf, &mut |id| visited.push(id));
    assert_eq!(visited, vec![child_id]);

    // Corrupting hash, pad byte, or name byte fails wire validation.
    let mut bad_hash = buf.clone();
    bad_hash[4] ^= 1;
    assert!(!ContainerRules::validate(&bad_hash));

    let mut bad_pad = buf.clone();
    // "sidebar" is 7 bytes -> 2 words at indices 7, 8; top byte of word 8 is a pad byte.
    bad_pad[8] |= 0xFF00_0000;
    assert!(!ContainerRules::validate(&bad_pad));

    let mut truncated = buf[..6].to_vec();
    assert!(!ContainerRules::validate(&truncated));
    truncated.clear();
}

#[test]
fn anchored_fallback_query_classification_matching_and_wire_roundtrip() {
    use crate::tables::{AnchorFallbackKind, OverlayPlacement, ResolvedAnchorFallback, Side};

    // Placement -> AnchorFallbackKind classification across vertical, horizontal, corner, and cross-axis flips.
    assert_eq!(
        AnchorFallbackKind::classify(OverlayPlacement::Top, OverlayPlacement::Top),
        AnchorFallbackKind::None
    );
    assert_eq!(
        AnchorFallbackKind::classify(OverlayPlacement::Top, OverlayPlacement::Bottom),
        AnchorFallbackKind::FlipBlock
    );
    assert_eq!(
        AnchorFallbackKind::classify(OverlayPlacement::TopStart, OverlayPlacement::TopEnd),
        AnchorFallbackKind::FlipInline
    );
    assert_eq!(
        AnchorFallbackKind::classify(
            OverlayPlacement::TopStart,
            OverlayPlacement::BottomEnd
        ),
        AnchorFallbackKind::FlipBoth
    );
    assert_eq!(
        AnchorFallbackKind::classify(OverlayPlacement::Left, OverlayPlacement::Right),
        AnchorFallbackKind::FlipInline
    );
    assert_eq!(
        AnchorFallbackKind::classify(OverlayPlacement::LeftStart, OverlayPlacement::LeftEnd),
        AnchorFallbackKind::FlipBlock
    );
    assert_eq!(
        AnchorFallbackKind::classify(
            OverlayPlacement::LeftStart,
            OverlayPlacement::RightEnd
        ),
        AnchorFallbackKind::FlipBoth
    );
    assert_eq!(
        AnchorFallbackKind::classify(OverlayPlacement::Top, OverlayPlacement::Right),
        AnchorFallbackKind::FlipBoth
    );

    let fb_flip_block = ResolvedAnchorFallback::from_placements(
        OverlayPlacement::Bottom,
        OverlayPlacement::Top,
    );
    assert_eq!(fb_flip_block.kind, AnchorFallbackKind::FlipBlock);
    assert_eq!(fb_flip_block.side, Some(Side::Top));

    // Inset fallback has `side: None` and never matches any `Side*` predicate.
    let fb_inset = ResolvedAnchorFallback::inset();
    assert_eq!(fb_inset.kind, AnchorFallbackKind::None);
    assert_eq!(fb_inset.side, None);
    let env_inset = ContainerEnv::anchored(fb_inset);
    assert!(ContainerQuery::anchored_fallback(AnchoredFallbackQuery::None).matches(&env_inset));
    for side in [Side::Top, Side::Bottom, Side::Left, Side::Right] {
        assert!(!ContainerQuery::anchored_side(side).matches(&env_inset));
    }

    let env_anchored = ContainerEnv::anchored(fb_flip_block);
    assert!(!env_anchored.is_none());
    assert!(ContainerQuery::anchored_fallback(AnchoredFallbackQuery::FlipBlock).matches(&env_anchored));
    assert!(ContainerQuery::anchored_fallback(AnchoredFallbackQuery::Any).matches(&env_anchored));
    assert!(ContainerQuery::anchored_side(Side::Top).matches(&env_anchored));
    assert!(!ContainerQuery::anchored_fallback(AnchoredFallbackQuery::None).matches(&env_anchored));
    assert!(!ContainerQuery::anchored_fallback(AnchoredFallbackQuery::FlipInline).matches(&env_anchored));
    assert!(!ContainerQuery::anchored_side(Side::Bottom).matches(&env_anchored));
    assert!(!ContainerQuery::anchored_fallback(AnchoredFallbackQuery::FlipBlock).matches(&ContainerEnv::NONE));

    // Combined size + anchored-fallback query requires BOTH conditions.
    let combined = ContainerQuery::min_width(200)
        .and_anchored_fallback(AnchoredFallbackQuery::FlipBlock);
    assert!(combined.is_valid());
    assert!(!combined.matches(&env_anchored));
    let env_both = ContainerEnv::inline_size(240.0).with_anchored_fallback(fb_flip_block);
    assert!(combined.matches(&env_both));
    let env_narrow = ContainerEnv::inline_size(180.0).with_anchored_fallback(fb_flip_block);
    assert!(!combined.matches(&env_narrow));

    // Invalid anchored_fallback encodings rejected by is_valid() and wire validator.
    let mut bad_zero = ContainerQuery::anchored_fallback(AnchoredFallbackQuery::FlipBlock);
    bad_zero.anchored_fallback = 0;
    assert!(!bad_zero.is_valid());
    bad_zero.anchored_fallback = 99;
    assert!(!bad_zero.is_valid());
    let mut stray_payload = ContainerQuery::min_width(100);
    stray_payload.anchored_fallback = AnchoredFallbackQuery::FlipBlock as u8;
    assert!(!stray_payload.is_valid());

    // Wire roundtrip through ContainerRules.
    let rules = ContainerRules::new(vec![
        ContainerRule::new(
            ContainerQuery::anchored_fallback(AnchoredFallbackQuery::FlipBlock),
            RowPatch::new().opacity(0.5),
        ),
        ContainerRule::new(
            ContainerQuery::anchored_side(Side::Top),
            RowPatch::new().opacity(0.75),
        ),
    ]);
    let mut words = Vec::new();
    assert!(rules.write_words(&mut words));
    assert!(ContainerRules::validate(&words));
    let vw = ValidatedWords::<ContainerRules>::try_new(&words).unwrap();
    let decoded: Vec<_> = ContainerRules::view(vw).iter().collect();
    assert_eq!(decoded.len(), 2);
    assert_eq!(
        decoded[0].0.anchored_fallback_opt(),
        Some(AnchoredFallbackQuery::FlipBlock)
    );
    assert_eq!(
        decoded[1].0.anchored_fallback_opt(),
        Some(AnchoredFallbackQuery::SideTop)
    );

    // Corrupting anchored_fallback discriminant to out-of-range value fails validate().
    let mut corrupted = words.clone();
    corrupted[3] = (corrupted[3] & !0x0000_FF00) | (42u32 << 8);
    assert!(!ContainerRules::validate(&corrupted));
}
