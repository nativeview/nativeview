//! Where linked passages stand, and how far to scroll so that two of them stand at the same height.
//! Pure arithmetic in logical pixels; nothing here knows a node.

/// Room kept free above and below a passage that is brought into view.
const MARGIN: f32 = 30.0;
/// Where a passage is put that was out of sight, as a share of the surface's height from its top.
const REST: f32 = 0.28;
/// How much of a tall passage has to be in view for it to count as visible.
const HEAD: f32 = 160.0;
/// A connector meets a tall passage beside its first lines, not in the middle of a page.
const CONNECT: f32 = 60.0;

/// A scrolling surface.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SurfaceBox {
    /// Top edge in the window.
    pub top: f32,
    /// Height of the visible part.
    pub height: f32,
    /// How far it is scrolled.
    pub scroll: f32,
}

/// A passage: its top edge in the content of its surface, and its height.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PassageBox {
    /// Distance from the start of the content.
    pub top: f32,
    /// Height of the passage.
    pub height: f32,
}

/// Where a connector meets a passage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Attachment {
    /// Height in the window. Kept inside the surface: a passage out of view is pointed at from the edge behind which
    /// it lies.
    pub y: f32,
    /// Whether any part of the passage is in view.
    pub visible: bool,
}

/// Where a connector meets `passage` on `surface`.
#[must_use]
pub fn attachment(surface: SurfaceBox, passage: PassageBox) -> Attachment {
    let top = passage.top - surface.scroll;
    let y = top + passage.height.min(CONNECT) / 2.0;
    Attachment {
        y: surface.top + y.clamp(0.0, surface.height.max(0.0)),
        visible: top < surface.height && top + passage.height > 0.0,
    }
}

/// Whether a person can read the beginning of `passage` without scrolling.
#[must_use]
pub fn in_sight(surface: SurfaceBox, passage: PassageBox) -> bool {
    let at = passage.top - surface.scroll;
    at >= MARGIN && at + passage.height.min(HEAD) <= surface.height - MARGIN
}

/// Scroll offsets of the surface a person picked from and of the other one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Alignment {
    /// New offset of the surface the passage was picked on; `None` when it stays still.
    pub picked: Option<f32>,
    /// New offset of the other surface.
    pub other: f32,
}

/// Brings the counterpart of a picked passage to the height of the picked one.
///
/// The surface a person picked from stays still, because their eyes are on it. It scrolls only when the passage is not
/// (or hardly) in view, for example after choosing it from a list or with the keyboard.
#[must_use]
pub fn align(
    picked_surface: SurfaceBox,
    picked: PassageBox,
    other_surface: SurfaceBox,
    counterpart: PassageBox,
) -> Alignment {
    let at = picked.top - picked_surface.scroll;
    let (moved, at) = if !in_sight(picked_surface, picked) {
        let offset = (picked.top - picked_surface.height * REST).max(0.0);
        (Some(offset), picked.top - offset)
    } else {
        (None, at)
    };
    // Surfaces may start at different heights; "the same height" is meant in the window.
    let at_other = at + picked_surface.top - other_surface.top;
    Alignment { picked: moved, other: (counterpart.top - at_other).max(0.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn surface(scroll: f32) -> SurfaceBox {
        SurfaceBox { top: 100.0, height: 600.0, scroll }
    }

    fn passage(top: f32, height: f32) -> PassageBox {
        PassageBox { top, height }
    }

    /// Height in the window at which a passage's top edge stands.
    fn stands(surface: SurfaceBox, scroll: f32, p: PassageBox) -> f32 {
        surface.top + p.top - scroll
    }

    #[test]
    fn the_surface_picked_from_stays_and_the_other_comes_to_its_height() {
        let (a, b) = (surface(200.0), surface(0.0));
        let (x, y) = (passage(500.0, 80.0), passage(1400.0, 50.0));
        let result = align(a, x, b, y);
        assert_eq!(result.picked, None);
        assert_eq!(stands(b, result.other, y), stands(a, 200.0, x));
    }

    #[test]
    fn a_passage_out_of_sight_is_brought_into_view_on_both_sides() {
        for scroll in [0.0, 5000.0] {
            let (a, b) = (surface(scroll), surface(0.0));
            let (x, y) = (passage(2500.0, 80.0), passage(1400.0, 50.0));
            let result = align(a, x, b, y);
            let offset = result.picked.expect("the picked surface scrolls");
            let at = x.top - offset;
            assert!((0.0..a.height - x.height).contains(&at));
            assert_eq!(stands(b, result.other, y), stands(a, offset, x));
        }
    }

    #[test]
    fn a_passage_cut_off_at_an_edge_counts_as_out_of_sight() {
        let b = surface(0.0);
        let y = passage(1000.0, 50.0);
        assert!(align(surface(480.0), passage(500.0, 80.0), b, y).picked.is_some(), "cut off above");
        assert!(align(surface(0.0), passage(560.0, 80.0), b, y).picked.is_some(), "cut off below");
        assert!(align(surface(0.0), passage(300.0, 4000.0), b, y).picked.is_none(), "a tall one shows its beginning");
    }

    #[test]
    fn offsets_never_go_below_the_start() {
        let result = align(surface(0.0), passage(400.0, 80.0), surface(300.0), passage(20.0, 50.0));
        assert_eq!(result, Alignment { picked: None, other: 0.0 });
        assert_eq!(align(surface(900.0), passage(10.0, 80.0), surface(0.0), passage(2000.0, 50.0)).picked, Some(0.0));
    }

    #[test]
    fn surfaces_that_start_at_different_heights_align_in_the_window() {
        let a = surface(0.0);
        let b = SurfaceBox { top: 160.0, ..a };
        let (x, y) = (passage(300.0, 40.0), passage(900.0, 40.0));
        assert_eq!(stands(b, align(a, x, b, y).other, y), stands(a, 0.0, x));
    }

    #[test]
    fn a_connector_follows_the_passage_and_waits_at_the_edge() {
        let p = passage(500.0, 40.0);
        assert_eq!(attachment(surface(200.0), p), Attachment { y: 420.0, visible: true });
        assert_eq!(attachment(surface(900.0), p), Attachment { y: 100.0, visible: false });
        assert_eq!(attachment(surface(0.0), passage(2000.0, 40.0)), Attachment { y: 700.0, visible: false });
        // One pixel in view is in view, the edge itself is not.
        assert!(attachment(surface(539.0), p).visible);
        assert!(!attachment(surface(540.0), p).visible);
        // Beside the first lines of a tall passage.
        assert_eq!(attachment(surface(200.0), passage(500.0, 3000.0)).y, 430.0);
    }

    #[test]
    fn a_surface_without_height_does_not_panic() {
        let none = SurfaceBox::default();
        assert_eq!(attachment(none, passage(10.0, 5.0)), Attachment { y: 0.0, visible: false });
        let _ = align(none, PassageBox::default(), none, PassageBox::default());
    }
}
