use super::*;

const IOS26: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.5 Mobile/15E148 Safari/604.1";
const IOS27: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.2 Mobile/15E148 Safari/604.1";
const DESKTOP26: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.5 Safari/605.1.15";
const CHROME_IOS: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/135.0.0.0 Mobile/15E148 Safari/604.1";

#[allow(clippy::too_many_arguments)]
fn sample(ua: &'static str, w: f32, h: f32, dpr: f32, svh: f32, lvh: f32, vw: f32, vh: f32) -> SafariViewportInput<'static> {
    SafariViewportInput {
        user_agent: ua, screen_width: w, screen_height: h, dpr, max_touch_points: 5,
        portrait: w < h, small_viewport_height: svh, large_viewport_height: lvh,
        viewport_width: vw, viewport_height: vh, visual_viewport_height: vh, ..Default::default()
    }
}

#[test]
fn all_eleven_iphone_portrait_insets_modes_and_footer_math() {
    for (w, h, dpr, origin, tall) in [
        (375.0, 667.0, 2.0, 20.0, false), (375.0, 812.0, 3.0, 50.0, false),
        (390.0, 844.0, 3.0, 47.0, false), (393.0, 852.0, 3.0, 59.0, true),
        (402.0, 874.0, 3.0, 62.0, true), (414.0, 896.0, 2.0, 48.0, false),
        (414.0, 896.0, 3.0, 44.0, false), (420.0, 912.0, 3.0, 68.0, true),
        (428.0, 926.0, 3.0, 47.0, false), (430.0, 932.0, 3.0, 59.0, true),
        (440.0, 956.0, 3.0, 62.0, true),
    ] {
        let lvh = h - origin - 58.0;
        let c = infer_browser_viewport_alignment(sample(IOS26, w, h, dpr, lvh - 40.0, lvh, w, lvh - 40.0));
        assert!(c.can_render_under_toolbar && c.toolbar_mode == SafariToolbarMode::Compact);
        assert_eq!((c.top_inset, c.toolbar_side_inset, c.screen_bottom()), (Some(origin), Some(34.0), Some(h - origin)));
        let delta = if tall { 100.0 } else { 94.0 };
        let b = infer_browser_viewport_alignment(sample(IOS26, w, h, dpr, lvh - delta, lvh, w, lvh - delta));
        assert_eq!((b.toolbar_mode, b.toolbar_side_inset, b.compact_expanded_bottom), (SafariToolbarMode::Bottom, Some(if tall { 30.0 } else { 24.0 }), Some(lvh - 40.0)));
    }
    let b = infer_browser_viewport_alignment(sample(IOS26, 393.0, 852.0, 3.0, 635.0, 735.0, 393.0, 635.0));
    assert_eq!((b.extra_toolbar_height(34.0), b.footer_horizontal_insets(8.0), b.footer_bottom_inset(8.0, 34.0)), (94.0, (22.0, 22.0), 184.0));
    let t = infer_browser_viewport_alignment(sample(IOS26, 393.0, 852.0, 3.0, 641.0, 852.0, 393.0, 749.0));
    assert_eq!((t.toolbar_mode, t.toolbar_side_inset, t.top_inset), (SafariToolbarMode::Top, Some(28.0), Some(103.0)));
}

#[test]
fn disambiguation_desktop_mode_pwa_and_exclusions() {
    let p11 = infer_browser_viewport_alignment(sample(IOS26, 375.0, 812.0, 3.0, 670.0, 710.0, 375.0, 670.0));
    assert_eq!((p11.top_inset, p11.display_corners), (Some(44.0), DisplayCornerRadii::iphone_x()));
    let mini = infer_browser_viewport_alignment(sample(IOS26, 375.0, 812.0, 3.0, 664.0, 704.0, 375.0, 664.0));
    assert_eq!((mini.top_inset, mini.display_corners), (Some(50.0), DisplayCornerRadii::iphone_13_mini()));
    let desk = infer_browser_viewport_alignment(sample(DESKTOP26, 402.0, 874.0, 3.0, 714.0, 754.0, 402.0, 714.0));
    assert!(desk.is_iphone && desk.can_render_under_toolbar && desk.display_corners == DisplayCornerRadii::iphone_16_pro());
    let ipad = infer_browser_viewport_alignment(sample(DESKTOP26, 1024.0, 1366.0, 2.0, 1200.0, 1300.0, 1024.0, 1200.0));
    assert!(!ipad.is_iphone && !ipad.can_render_under_toolbar);
    let chrome = infer_browser_viewport_alignment(sample(CHROME_IOS, 393.0, 852.0, 3.0, 695.0, 735.0, 393.0, 695.0));
    assert!(!chrome.is_safari && chrome.is_iphone && !chrome.can_render_under_toolbar);
    let mut pwa_in = sample(IOS26, 393.0, 852.0, 3.0, 852.0, 852.0, 393.0, 852.0);
    pwa_in.standalone = true;
    let pwa = infer_browser_viewport_alignment(pwa_in);
    assert!(pwa.is_pwa && pwa.can_render_under_toolbar && pwa.toolbar_mode == SafariToolbarMode::NotApplicable && pwa.top_inset == Some(0.0));
}

#[test]
fn duo_foldable_modes_rail_and_gating() {
    let cp = infer_browser_viewport_alignment(sample(IOS27, 466.0, 678.0, 3.0, 580.0, 618.0, 382.0, 580.0));
    assert!(cp.can_render_under_toolbar && cp.foldable_mode == FoldableDisplayMode::CoverPortrait);
    assert_eq!((cp.right_rail, cp.toolbar_side_inset, cp.footer_horizontal_insets(8.0)), (84.0, Some(24.0), (16.0, 100.0)));
    let mut cl_in = sample(IOS27, 678.0, 466.0, 3.0, 368.0, 406.0, 594.0, 368.0);
    cl_in.orientation = ScreenOrientationKind::LandscapePrimary;
    let cl = infer_browser_viewport_alignment(cl_in);
    assert!(!cl.can_render_under_toolbar && cl.foldable_mode == FoldableDisplayMode::CoverLandscape);
    assert_eq!((cl.toolbar_side_inset, cl.display_corners), (Some(172.0), DisplayCornerRadii::iphone_duo_cover(true, true)));
    let mut pwa_in = sample(IOS27, 466.0, 678.0, 3.0, 678.0, 678.0, 466.0, 678.0);
    pwa_in.standalone = true;
    pwa_in.visual_viewport_height = 0.0;
    let pwa = infer_browser_viewport_alignment(pwa_in);
    assert!(pwa.can_render_under_toolbar && pwa.foldable_mode == FoldableDisplayMode::CoverFullWidth);
    assert_eq!((pwa.visible_bottom, pwa.footer_bottom_inset(8.0, 0.0)), (Some(678.0), 24.0));
    let vexp = infer_browser_viewport_alignment(sample(IOS27, 669.0, 951.0, 3.0, 585.0, 620.0, 651.0, 585.0));
    assert!(vexp.can_render_under_toolbar && vexp.foldable_mode == FoldableDisplayMode::InnerLandscape && vexp.toolbar_mode == SafariToolbarMode::VerticalExpanded);
    let split = infer_browser_viewport_alignment(sample(IOS27, 951.0, 669.0, 3.0, 571.0, 609.0, 385.0, 571.0));
    assert!(split.can_render_under_toolbar && split.foldable_mode == FoldableDisplayMode::SplitView && split.display_corners == DisplayCornerRadii::iphone_duo_split_view());
}

#[test]
fn desktop_invariance_rotated_landscape_request_desktop_pwa_and_375_cover_disambiguation() {
    const DESKTOP_CHROME: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/135.0.0.0 Safari/537.36";
    const IOS18: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Mobile/15E148 Safari/604.1";

    // Desktop Chrome stays invariant across 1px resize/scroll -> zero spurious re-renders.
    let mut d1 = sample(DESKTOP_CHROME, 1440.0, 900.0, 2.0, 820.0, 820.0, 1440.0, 820.0);
    d1.max_touch_points = 0;
    let mut d2 = sample(DESKTOP_CHROME, 1440.0, 900.0, 2.0, 819.0, 819.0, 1439.0, 819.0);
    d2.max_touch_points = 0;
    d2.visual_viewport_offset_top = 12.0;
    assert_eq!(infer_browser_viewport_alignment(d1), BrowserViewportAlignment::NONE);
    assert_eq!(infer_browser_viewport_alignment(d1), infer_browser_viewport_alignment(d2));

    // Chrome-on-iOS returns early with ZERO corners and constant geometry.
    let chrome = infer_browser_viewport_alignment(sample(CHROME_IOS, 393.0, 852.0, 3.0, 695.0, 735.0, 393.0, 695.0));
    assert_eq!(chrome.display_corners, DisplayCornerRadii::ZERO);
    assert_eq!((chrome.screen_width, chrome.screen_height, chrome.visible_bottom), (0.0, 0.0, None));

    // iOS 18 Safari and pinch-zoomed iOS 26 Safari cannot render under toolbar.
    let old_ios = infer_browser_viewport_alignment(sample(IOS18, 393.0, 852.0, 3.0, 695.0, 735.0, 393.0, 695.0));
    assert!(!old_ios.can_render_under_toolbar);
    let mut zoomed_in = sample(IOS26, 393.0, 852.0, 3.0, 695.0, 735.0, 393.0, 695.0);
    zoomed_in.visual_scale = 1.5;
    assert!(!infer_browser_viewport_alignment(zoomed_in).can_render_under_toolbar);

    // Rotated non-Duo iPhone where screen.width/height stay portrait (393x852) swaps cleanly.
    let mut rot_in = sample(IOS26, 393.0, 852.0, 3.0, 340.0, 393.0, 852.0, 340.0);
    rot_in.portrait = false;
    let rot = infer_browser_viewport_alignment(rot_in);
    assert!(rot.landscape && rot.screen_width == 852.0 && rot.screen_height == 393.0 && !rot.can_render_under_toolbar);

    // Request Desktop Website + standalone PWA detects iPhone and hardware corners.
    let mut desk_pwa = sample(DESKTOP26, 393.0, 852.0, 3.0, 852.0, 852.0, 393.0, 852.0);
    desk_pwa.standalone = true;
    let dp = infer_browser_viewport_alignment(desk_pwa);
    assert!(dp.is_iphone && dp.is_pwa && dp.can_render_under_toolbar && dp.display_corners == DisplayCornerRadii::iphone_15());

    // 375x812@3 viewport-fit=cover PWA disambiguates mini (50pt -> 44pt) vs X/11 Pro (44pt -> 39pt).
    let mut cover_mini = sample(IOS26, 375.0, 812.0, 3.0, 812.0, 812.0, 375.0, 812.0);
    cover_mini.standalone = true;
    cover_mini.safe_area_top = 50.0;
    assert_eq!(infer_browser_viewport_alignment(cover_mini).display_corners, DisplayCornerRadii::iphone_13_mini());
    let mut cover_x = cover_mini;
    cover_x.safe_area_top = 44.0;
    assert_eq!(infer_browser_viewport_alignment(cover_x).display_corners, DisplayCornerRadii::iphone_x());
}

#[test]
fn landscape_375_cover_pwa_orientation_web_type_ua_prefilter_and_resolve_corners() {
    // Landscape 375x812@3 viewport-fit=cover standalone PWA passes max(top, left, right) in safe_area_top.
    for ua in [IOS26, DESKTOP26] {
        for (sw, sh) in [(812.0, 375.0), (375.0, 812.0)] {
            let mut land_x = sample(ua, sw, sh, 3.0, 375.0, 375.0, 812.0, 375.0);
            land_x.portrait = false;
            land_x.orientation = ScreenOrientationKind::LandscapePrimary;
            land_x.standalone = true;
            land_x.safe_area_top = 44.0;
            let al_x = infer_browser_viewport_alignment(land_x);
            assert!(al_x.is_iphone && al_x.is_pwa && al_x.landscape);
            assert_eq!(al_x.display_corners, DisplayCornerRadii::iphone_x());
            assert_eq!(al_x.resolve_display_corners(sw, sh, 3.0, 44.0, true), DisplayCornerRadii::iphone_x());

            let mut land_mini = land_x;
            land_mini.safe_area_top = 50.0;
            let al_mini = infer_browser_viewport_alignment(land_mini);
            assert_eq!(al_mini.display_corners, DisplayCornerRadii::iphone_13_mini());
            assert_eq!(al_mini.resolve_display_corners(sw, sh, 3.0, 50.0, true), DisplayCornerRadii::iphone_13_mini());
        }
    }

    // W3C screen.orientation.type parsing.
    assert_eq!(ScreenOrientationKind::from_web_type(Some("portrait-primary")), ScreenOrientationKind::PortraitPrimary);
    assert_eq!(ScreenOrientationKind::from_web_type(Some("portrait-secondary")), ScreenOrientationKind::PortraitSecondary);
    assert_eq!(ScreenOrientationKind::from_web_type(Some("landscape-primary")), ScreenOrientationKind::LandscapePrimary);
    assert_eq!(ScreenOrientationKind::from_web_type(Some("landscape-secondary")), ScreenOrientationKind::LandscapeSecondary);
    assert_eq!(ScreenOrientationKind::from_web_type(Some("invalid")), ScreenOrientationKind::Unknown);
    assert_eq!(ScreenOrientationKind::from_web_type(None), ScreenOrientationKind::Unknown);

    // UA pre-filter matches desktop_mode_safari_major_version's `max_touch_points >= 2` threshold.
    assert!(SafariViewportInput::is_potential_iphone_safari_ua(IOS26, 5));
    assert!(SafariViewportInput::is_potential_iphone_safari_ua(DESKTOP26, 2));
    assert!(!SafariViewportInput::is_potential_iphone_safari_ua(DESKTOP26, 1));
    assert!(!SafariViewportInput::is_potential_iphone_safari_ua(DESKTOP26, 0));
    assert!(!SafariViewportInput::is_potential_iphone_safari_ua(CHROME_IOS, 5));

    // resolve_display_corners rejects zero/NaN notch_inset and square iPhone SE even in standalone.
    assert_eq!(BrowserViewportAlignment::NONE.resolve_display_corners(393.0, 852.0, 3.0, 0.0, true), DisplayCornerRadii::ZERO);
    assert_eq!(BrowserViewportAlignment::NONE.resolve_display_corners(393.0, 852.0, 3.0, f32::NAN, true), DisplayCornerRadii::ZERO);
    assert_eq!(BrowserViewportAlignment::NONE.resolve_display_corners(393.0, 852.0, 3.0, 59.0, true), DisplayCornerRadii::iphone_15());
    assert_eq!(BrowserViewportAlignment::NONE.resolve_display_corners(393.0, 852.0, 3.0, 59.0, false), DisplayCornerRadii::ZERO);
    let se = infer_browser_viewport_alignment(sample(IOS26, 375.0, 667.0, 2.0, 549.0, 589.0, 375.0, 549.0));
    assert_eq!(se.resolve_display_corners(375.0, 667.0, 2.0, 59.0, true), DisplayCornerRadii::ZERO);
}
