//! `EmojiPicker` catalog, skin tones, search, recent emojis and grid keys.

use std::borrow::Cow;

use nativeview_primitives::emoji_picker::{
    EMOJI_CATALOG, EmojiCategory, EmojiPickerAction, EmojiPickerState, SkinTone, apply_skin_tone,
    find_emoji_by_shortcode, find_emoji_index_by_shortcode, use_emoji_picker,
};
use nativeview_test_support::measure_allocs;

use crate::run_with_disposable_scope;

#[test]
fn emoji_picker_catalog_skin_tone_zwj_and_fe0f_synthesis() {
    assert!(
        EMOJI_CATALOG.len() >= 80,
        "curated catalog must cover all categories"
    );
    for cat in EmojiCategory::BROWSABLE {
        assert!(
            EMOJI_CATALOG.iter().any(|e| e.category == cat),
            "category {cat:?} must contain entries"
        );
    }

    // Default tone returns zero-alloc Cow::Borrowed.
    let thumbs = find_emoji_by_shortcode("thumbs_up").expect("thumbs_up in catalog");
    assert!(thumbs.supports_skin_tone);
    assert!(matches!(
        apply_skin_tone(thumbs, SkinTone::Default),
        Cow::Borrowed(_)
    ));
    let medium = apply_skin_tone(thumbs, SkinTone::Medium);
    assert_eq!(medium.as_ref(), "\u{1F44D}\u{1F3FD}");

    // Non-skin-tone glyph stays borrowed even when tone != Default.
    let fire = find_emoji_by_shortcode("fire").expect("fire in catalog");
    assert!(!fire.supports_skin_tone);
    assert!(matches!(
        apply_skin_tone(fire, SkinTone::Dark),
        Cow::Borrowed("\u{1F525}")
    ));

    // UTS #51: trailing FE0F variation selector stripped before Fitzpatrick modifier.
    let victory = find_emoji_by_shortcode("v").expect("v (victory hand) in catalog");
    let victory_light = apply_skin_tone(victory, SkinTone::Light);
    assert!(!victory_light.contains('\u{FE0F}'));
    assert_eq!(victory_light.as_ref(), "\u{270C}\u{1F3FB}");

    // UTS #51: ZWJ sequence inserts Fitzpatrick modifier on base person before ZWJ.
    let tech =
        find_emoji_by_shortcode("woman_technologist").expect("woman_technologist in catalog");
    let toned = apply_skin_tone(tech, SkinTone::MediumDark);
    assert!(toned.contains('\u{200D}'), "ZWJ joiner must be preserved");
    assert!(
        toned.contains('\u{1F3FE}'),
        "Fitzpatrick modifier must be inserted"
    );
    let zwj_pos = toned.find('\u{200D}').expect("zwj");
    let tone_pos = toned.find('\u{1F3FE}').expect("tone");
    assert!(tone_pos < zwj_pos, "tone must precede ZWJ joiner");
}

#[test]
fn emoji_picker_search_recents_2d_rtl_grid_ime_and_zero_alloc_idle() {
    let mut st = EmojiPickerState::new().with_columns(4).with_max_recents(3);
    assert_eq!(st.category(), EmojiCategory::Smileys);
    assert!(st.visible_len() >= 6);
    assert_eq!(st.focused_index(), Some(0));

    // LTR 2D grid navigation: ArrowRight -> 1, ArrowDown -> 5, ArrowLeft -> 4, Home -> 4, End -> 7.
    assert_eq!(
        st.handle_grid_key("ArrowRight", false, false),
        EmojiPickerAction::FocusChanged(1)
    );
    assert_eq!(
        st.handle_grid_key("ArrowDown", false, false),
        EmojiPickerAction::FocusChanged(5)
    );
    assert_eq!(
        st.handle_grid_key("ArrowLeft", false, false),
        EmojiPickerAction::FocusChanged(4)
    );
    assert_eq!(
        st.handle_grid_key("End", false, false),
        EmojiPickerAction::FocusChanged(7.min(st.visible_len() - 1))
    );
    assert_eq!(
        st.handle_grid_key("Home", false, false),
        EmojiPickerAction::FocusChanged(4)
    );

    // RTL flips horizontal arrows: ArrowLeft advances forward (+1), ArrowRight moves back (-1).
    assert_eq!(
        st.handle_grid_key("ArrowLeft", true, false),
        EmojiPickerAction::FocusChanged(5)
    );
    assert_eq!(
        st.handle_grid_key("ArrowRight", true, false),
        EmojiPickerAction::FocusChanged(4)
    );

    // IME composition suppresses grid key handling and defers live search filtering.
    assert_eq!(
        st.handle_grid_key("Enter", false, true),
        EmojiPickerAction::None
    );
    st.set_composing(true);
    let len_before = st.visible_len();
    st.set_query("rocket");
    assert_eq!(
        st.visible_len(),
        len_before,
        "composing must not filter prematurely"
    );
    st.finish_composition();
    assert!(st.is_searching());
    let rocket_idx = find_emoji_index_by_shortcode("rocket").expect("rocket");
    assert!(st.visible_indices().contains(&rocket_idx));

    // Bounded MRU recents: deduplicates and evicts oldest past max_recents=3.
    let fire_idx = find_emoji_index_by_shortcode("fire").expect("fire");
    let heart_idx = find_emoji_index_by_shortcode("heart").expect("heart");
    let star_idx = find_emoji_index_by_shortcode("star").expect("star");
    assert!(st.select_catalog(rocket_idx).is_some());
    assert!(st.select_catalog(fire_idx).is_some());
    assert!(st.select_catalog(heart_idx).is_some());
    assert!(st.select_catalog(star_idx).is_some());
    assert_eq!(st.recents(), &[star_idx, heart_idx, fire_idx]);
    // Re-selecting fire promotes it to front without duplicating.
    assert!(st.select_catalog(fire_idx).is_some());
    assert_eq!(st.recents(), &[fire_idx, star_idx, heart_idx]);

    // Idle render reads allocate 0 bytes on default tone.
    st.clear_query();
    st.set_skin_tone(SkinTone::Default);
    let (_, stats) = measure_allocs(|| {
        for &idx in st.visible_indices() {
            let entry = &EMOJI_CATALOG[idx];
            let g = st.render_glyph(entry);
            std::hint::black_box(g.as_ref());
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "idle default-tone emoji render must not allocate"
    );
}

#[test]
fn emoji_picker_escape_bare_colon_recent_focus_and_ime_cancel() {
    let mut st = EmojiPickerState::new().with_columns(4);
    let fire_idx = find_emoji_index_by_shortcode("fire").expect("fire");
    let star_idx = find_emoji_index_by_shortcode("star").expect("star");
    let _ = st.select_catalog(fire_idx);
    let _ = st.select_catalog(star_idx);

    // Bare ":" or ":::" must NOT match every emoji with score 0.
    st.set_query(":");
    assert_eq!(
        st.visible_len(),
        0,
        "bare ':' must produce 0 search matches"
    );
    st.set_query(":::");
    assert_eq!(
        st.visible_len(),
        0,
        "punctuation-only colons must match nothing"
    );

    // Escape clears active search first, then returns Dismiss when already idle.
    assert_eq!(
        st.handle_grid_key("Escape", false, false),
        EmojiPickerAction::QueryCleared
    );
    assert!(!st.is_searching());
    assert_eq!(
        st.handle_grid_key("Escape", false, false),
        EmojiPickerAction::Dismiss
    );

    // IME cancel (`finish_composition`) preserves existing query text rather than wiping it.
    st.set_query("fire");
    st.set_composing(true);
    st.finish_composition();
    assert_eq!(st.query(), "fire");
    assert!(st.visible_indices().contains(&fire_idx));
    st.clear_query();

    // Selecting a non-first entry in EmojiCategory::Recent promotes it to index 0 and resets focus.
    st.set_category(EmojiCategory::Recent);
    assert_eq!(st.visible_indices(), &[star_idx, fire_idx]);
    st.set_focused(1);
    assert_eq!(st.focused_index(), Some(1));
    let _ = st.select_catalog(fire_idx);
    assert_eq!(st.visible_indices(), &[fire_idx, star_idx]);
    assert_eq!(
        st.focused_index(),
        Some(0),
        "promoting a recent item must follow it to focused index 0"
    );
}

#[test]
fn emoji_picker_handle_is_disposed_scope_safe() {
    run_with_disposable_scope(
        || {
            let h = use_emoji_picker();
            assert!(h.is_alive());
            h.set_skin_tone(SkinTone::Light);
            h.set_query("fire");
            assert_eq!(h.skin_tone(), SkinTone::Light);
            assert_eq!(h.query(), "fire");
            h
        },
        |h| {
            assert!(!h.is_alive());
            assert_eq!(h.category(), EmojiCategory::Smileys);
            assert_eq!(h.skin_tone(), SkinTone::Default);
            assert_eq!(h.query(), "");
            assert!(h.select_catalog(0).is_none());
            h.finish_composition();
        },
    );
}
