use super::group::{group_layout, room};
use super::*;
use nativeview_style::BoxShape;

#[test]
fn initials_are_the_first_and_the_last_word() {
    for (name, expected) in [
        ("Ada Lovelace", "AL"),
        ("ada maria king of lovelace", "AL"),
        ("Cher", "C"),
        ("  Ada   Lovelace  ", "AL"),
        ("Ada Lovelace (guest)", "AL"),
        ("Élodie Ångström", "ÉÅ"),
        ("ßa Test", "ßT"),
        ("3 Musketeers", "3"),
        ("山田 太郎", "山"),
        ("محمد علي", "م"),
        ("🙂 Ada", "A"),
        ("", ""),
        (" - ", ""),
    ] {
        assert_eq!(initials(name), expected, "{name:?}");
    }
}

#[test]
fn nobody_is_replaced_by_a_number_that_says_one() {
    assert_eq!(room(0, 4), (0, 0));
    assert_eq!(room(4, 4), (4, 0));
    assert_eq!(room(5, 4), (3, 2));
    assert_eq!(room(100, 4), (3, 97));
    assert_eq!(room(3, 1), (0, 3));
    assert_eq!(room(3, 0), (0, 3), "at least the number shows");
    for (count, max) in (0..40).flat_map(|c| (0..8).map(move |m| (c, m))) {
        let (shown, more) = room(count, max);
        assert_eq!(shown + more, count);
        assert_ne!(more, 1, "{count} of {max}");
    }
}

#[test]
fn overlap_cutout_geometry_matches_adjacent_circle_and_mirrors_in_rtl() {
    let size = 40.0_f32;
    assert_eq!(overlap_cutout_shape(0.26, 2.5, false, false), None);
    assert_eq!(overlap_cutout_shape(0.26, 0.0, true, false), None);
    let Some(BoxShape::Circle { cx, cy, radius }) = overlap_cutout_shape(0.26, 2.5, true, false)
    else {
        panic!("expected circle cutout in LTR");
    };
    assert!((cx.resolve(size) - 49.6).abs() < 1e-3);
    assert!((cy.resolve(size) - 20.0).abs() < 1e-3);
    assert!((radius.resolve(size) - 22.5).abs() < 1e-3);
    let Some(BoxShape::Circle {
        cx: rcx,
        cy: rcy,
        radius: rr,
    }) = overlap_cutout_shape(0.26, 2.5, true, true)
    else {
        panic!("expected circle cutout in RTL");
    };
    assert!((rcx.resolve(size) - (-9.6)).abs() < 1e-3);
    assert!((rcy.resolve(size) - 20.0).abs() < 1e-3);
    assert!((rr.resolve(size) - 22.5).abs() < 1e-3);
    assert!(((cx.resolve(size) + rcx.resolve(size)) - size).abs() < 1e-3);
}

#[test]
fn avatar_ring_outer_size_accounts_for_gap_and_width() {
    assert_eq!(AvatarRing::None.outer_size(56.0), 56.0);
    assert_eq!(AvatarRing::accent().outer_size(55.0), 64.5);
    assert_eq!(AvatarRing::dashed().outer_size(55.0), 63.5);
}

#[test]
fn group_layout_keeps_structural_key_stable_across_nonzero_extra_count() {
    assert_eq!(group_layout(0, 4, false), (0, false));
    assert_eq!(group_layout(0, 4, true), (0, true));
    assert_eq!(group_layout(3, 4, false), (3, false));
    assert_eq!(group_layout(3, 4, true), (3, true));
    assert_eq!(group_layout(5, 4, false), (3, true));
    assert_eq!(group_layout(3, 1, true), (0, true));
}

#[test]
fn avatar_item_clone_preserves_picture_factory() {
    let item = AvatarItem::new("Ines").picture(Node::new);
    let cloned = item.clone();
    assert!(item == cloned);
    assert!(cloned.picture.is_some());
}
