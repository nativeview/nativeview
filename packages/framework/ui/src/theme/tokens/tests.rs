use super::*;
use crate::theme::{PlatformLook, Polarity, Skin, Theme};

#[test]
fn radius_concentric_math_and_edge_cases() {
    const INNER_C: f32 = Radius::inner(10.0, 2.0);
    const INNER_MIN_C: f32 = Radius::inner_min(6.0, 5.0, 2.0);
    const OUTER_C: f32 = Radius::outer(6.0, 4.0);
    assert_eq!((INNER_C, INNER_MIN_C, OUTER_C), (8.0, 2.0, 10.0));
    assert_eq!(Radius::inner(6.0, 6.0), 0.0);
    assert_eq!(Radius::inner(6.0, 10.0), 0.0);
    assert_eq!(Radius::inner(Radius::outer(6.0, 4.0), 4.0), 6.0);
    assert_eq!(Radius::inner_min(10.0, 2.0, 2.0), 8.0);
    assert_eq!(Radius::inner_min(4.0, 3.0, 8.0), 4.0);
    assert_eq!(Radius::outer(995.0, 10.0), 999.0);
    assert_eq!(Radius::outer(10.0, f32::MAX), 999.0);
    for pill in [999.0, 9999.0] {
        assert_eq!(Radius::inner(pill, 4.0), pill);
        assert_eq!(Radius::inner_min(pill, 4.0, 2.0), pill);
        assert_eq!(Radius::outer(pill, 4.0), pill);
    }
    for sharp in [0.0, -4.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(Radius::inner(sharp, 2.0), 0.0);
        assert_eq!(Radius::inner_min(sharp, 2.0, 4.0), 0.0);
        assert_eq!(Radius::outer(sharp, 2.0), 0.0);
    }
    for bad_inset in [0.0, -2.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(Radius::inner(10.0, bad_inset), 10.0);
        assert_eq!(Radius::inner_min(10.0, bad_inset, 2.0), 10.0);
        assert_eq!(Radius::outer(10.0, bad_inset), 10.0);
    }
    for bad_floor in [0.0, -3.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(Radius::inner_min(6.0, 8.0, bad_floor), 0.0);
    }
}

#[test]
fn radius_concentric_across_themes() {
    let default = Theme::LIGHT;
    let apple = Theme::LIGHT.with_platform_look(PlatformLook::Apple);
    let fluent = Theme::LIGHT.with_platform_look(PlatformLook::Fluent);
    let soft = Theme::preset(Polarity::Light, Skin::Soft);
    let terminal = Theme::DARK.with_platform_look(PlatformLook::Terminal);
    assert_eq!(
        (
            Radius::inner(default.radius.md, 2.0),
            Radius::inner(default.radius.lg, 4.0)
        ),
        (4.0, default.radius.md)
    );
    assert_eq!(
        (
            Radius::inner(apple.radius.md, 2.0),
            Radius::inner(apple.radius.lg, 4.0)
        ),
        (8.0, apple.radius.md)
    );
    assert_eq!(
        (
            Radius::inner(fluent.radius.md, 2.0),
            Radius::inner(fluent.radius.lg, 4.0)
        ),
        (2.0, fluent.radius.md)
    );
    assert_eq!(Radius::inner(soft.radius.md, 2.0), 10.0);
    assert_eq!(
        (
            Radius::inner(terminal.radius.md, 2.0),
            Radius::inner_min(terminal.radius.md, 2.0, 4.0)
        ),
        (0.0, 0.0)
    );
}
