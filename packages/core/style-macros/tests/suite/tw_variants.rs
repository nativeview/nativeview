//! Tests for `tw!` variant stacks: interactive, semantic, group, dark/light/hc, platform,
//! RTL/LTR, viewport `@media`, `@container`, and compound variant stacks.

use nativeview_abi::ColorRgba;
use nativeview_style::{tw, PlatformKind, SemanticColor, StyleEnv, ThemeValues};
use nativeview_tables::container::AnchoredFallbackQuery;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::{MediaEnv, MediaPointer};
use nativeview_tables::tables::{Layout, Visual};

#[test]
fn interactive_semantic_and_group_state_variants_combine_masks() {
    let spec = tw!(
        "bg-card hover:bg-accent/50 focus-visible:ring-2 focus-visible:ring-ring \
         open:border-primary data-[state=open]:opacity-100 checked:bg-primary \
         invalid:border-destructive group-hover:text-primary hover:active:opacity-80"
    );
    let theme = ThemeValues::light();
    let s = spec.resolve(&theme, &StyleEnv::default());
    let rules = s.state_rules();

    assert!(rules.iter().any(|r| r.state == InteractionState::HOVER));
    assert!(rules.iter().any(|r| r.state == InteractionState::FOCUS_VISIBLE));
    assert!(rules.iter().any(|r| r.state == InteractionState::OPEN));
    assert!(rules.iter().any(|r| r.state == InteractionState::CHECKED));
    assert!(rules.iter().any(|r| r.state == InteractionState::INVALID));
    assert!(rules.iter().any(|r| r.state == InteractionState::GROUP_HOVER));
    assert!(
        rules
            .iter()
            .any(|r| r.state == (InteractionState::HOVER | InteractionState::ACTIVE)),
        "compound state stack `hover:active:` must combine InteractionState bits"
    );

    // Adjacent `focus-visible:ring-2 focus-visible:ring-ring` are grouped into one state rule.
    let fv_rules: Vec<_> = rules
        .iter()
        .filter(|r| r.state == InteractionState::FOCUS_VISIBLE)
        .collect();
    assert_eq!(fv_rules.len(), 1);
    assert_eq!(fv_rules[0].patch.patch.get_prop(Visual::OUTLINE_WIDTH), Some(2.0));
}

#[test]
fn polarity_contrast_platform_and_rtl_guards() {
    let spec = tw!(
        "bg-white dark:bg-black hc:border-2 \
         ios:pt-safe android:pt-[8px] desktop:px-[24px] mobile:px-[12px] web:cursor-pointer \
         rtl:pl-[16px] ltr:pr-[16px] start-[6px]"
    );

    let light = ThemeValues::light();
    let hc_dark = ThemeValues::high_contrast_dark();

    let mut ios_env = StyleEnv::new(PlatformKind::Ios);
    ios_env.safe_insets = [44.0, 0.0, 34.0, 0.0];
    ios_env.is_rtl = true;

    let s_ios = spec.resolve(&hc_dark, &ios_env);
    assert_eq!(s_ios.style().background, ColorRgba::BLACK);
    assert_eq!(s_ios.style().border_width, 2.0);
    assert_eq!(s_ios.layout().padding.top, 44.0);
    assert_eq!(s_ios.layout().padding.left, 16.0);
    assert_eq!(s_ios.layout().padding.right, 12.0);
    assert_eq!(
        s_ios.layout_ext().map(|e| e.insets.right),
        Some(nativeview_abi::Dimension::Points(6.0))
    );

    let mac_env = StyleEnv::new(PlatformKind::Macos);
    let s_mac = spec.resolve(&light, &mac_env);
    assert_eq!(s_mac.style().background, ColorRgba::WHITE);
    assert_eq!(s_mac.layout().padding.left, 24.0);
    assert_eq!(s_mac.layout().padding.right, 16.0);
    assert_eq!(
        s_mac.layout_ext().map(|e| e.insets.left),
        Some(nativeview_abi::Dimension::Points(6.0))
    );

    let web_env = StyleEnv::new(PlatformKind::Web);
    let s_web = spec.resolve(&light, &web_env);
    assert_eq!(
        s_web.cursor,
        Some(nativeview_tables::interaction::CursorKind::Pointer)
    );
}

#[test]
fn viewport_media_and_container_queries_have_exact_non_overlapping_bounds() {
    let spec = tw!(
        "md:px-[24px] max-md:px-[8px] min-[500px]:max-[900px]:opacity-90 \
         motion-reduce:opacity-100 pointer-coarse:p-[12px] \
         @md/sidebar:gap-[16px] @max-sm:hidden @anchored-flip-block:opacity-75"
    );
    assert!(!spec.is_theme_dependent());
    let s = spec.resolve(&ThemeValues::light(), &StyleEnv::default());

    let r = s.responsive_rules();
    assert_eq!(r.len(), 5);
    assert_eq!(r[0].query.min_width_opt(), Some(768));
    assert_eq!(r[1].query.max_width_opt(), Some(767));
    // Verify non-overlapping boundary at 767 vs 768
    let env_767 = MediaEnv { width_pt: 767.5, ..MediaEnv::default() };
    let env_768 = MediaEnv { width_pt: 768.0, ..MediaEnv::default() };
    assert!(!r[0].query.matches(&env_767) && r[1].query.matches(&env_767));
    assert!(r[0].query.matches(&env_768) && !r[1].query.matches(&env_768));

    assert_eq!(r[2].query.min_width_opt(), Some(500));
    assert_eq!(r[2].query.max_width_opt(), Some(899));
    assert_eq!(r[3].query.reduced_motion_opt(), Some(true));
    assert_eq!(r[4].query.pointer_opt(), Some(MediaPointer::Coarse));

    let cr = s.container_rules();
    assert_eq!(cr.len(), 3);
    assert_eq!(cr[0].name.as_deref(), Some("sidebar"));
    assert_eq!(cr[0].query.min_width_opt(), Some(448));
    assert_eq!(cr[1].name, None);
    assert_eq!(cr[1].query.max_width_opt(), Some(383));
    assert_eq!(
        cr[2].query.anchored_fallback_opt(),
        Some(AnchoredFallbackQuery::FlipBlock)
    );
}

#[test]
fn compound_variant_stacks_guard_outer_and_lower_inner() {
    let spec = tw!(
        "dark:hover:bg-primary/80 dark:md:px-6 dark:@md/sidebar:gap-4 \
         ios:dark:pt-safe motion-reduce:hover:opacity-100 rtl:ltr:pl-[99px]"
    );
    let light = ThemeValues::light();
    let dark = ThemeValues::dark();
    let mut ios_env = StyleEnv::new(PlatformKind::Ios);
    ios_env.safe_insets = [50.0, 0.0, 0.0, 0.0];
    ios_env.reduced_motion = true;

    // Light mode: dark:* rules must not emit; contradictory `rtl:ltr:` never emits.
    let s_light = spec.resolve(&light, &ios_env);
    assert_eq!(s_light.layout().padding.top, 0.0);
    assert_eq!(s_light.layout().padding.left, 0.0);
    assert_eq!(s_light.state_rules().len(), 1); // only motion-reduce:hover
    assert!(s_light.responsive_rules().is_empty());
    assert!(s_light.container_rules().is_empty());

    // Dark mode: dark:hover + dark:md + dark:@md/sidebar + ios:dark:pt-safe + motion-reduce:hover all emit.
    let s_dark = spec.resolve(&dark, &ios_env);
    assert_eq!(s_dark.layout().padding.top, 50.0);
    assert_eq!(s_dark.layout().padding.left, 0.0);
    assert_eq!(s_dark.state_rules().len(), 2);
    assert_eq!(s_dark.responsive_rules().len(), 1);
    assert_eq!(s_dark.responsive_rules()[0].query.min_width_opt(), Some(768));
    assert_eq!(
        s_dark.responsive_rules()[0]
            .patch
            .patch
            .get_prop(Layout::PADDING_LEFT),
        Some(nativeview_store::Length::points(24.0))
    );
    assert_eq!(s_dark.container_rules().len(), 1);
    assert_eq!(s_dark.container_rules()[0].name.as_deref(), Some("sidebar"));
    assert_eq!(s_dark.container_rules()[0].query.min_width_opt(), Some(448));

    let expected = nativeview_style::color::scale_alpha(dark.color(SemanticColor::Primary), 0.8);
    assert_eq!(
        s_dark.state_rules()[0].patch.patch.get_prop(Visual::BACKGROUND),
        Some(nativeview_store::Rgba::from(expected))
    );
    let _ = Layout::PADDING_TOP;
}

#[test]
fn font_size_line_height_shorthand_starting_variant_neg_var_and_viewport_units() {
    let spec = tw!(
        "text-sm/6 text-[15px]/[22px] -m-[--gutter] opacity-100 starting:opacity-0 \
         w-[65ch] h-[100svh] uppercase"
    );
    let ov = nativeview_style::ThemeOverride::new()
        .custom_length(nativeview_style::TokenId::of("--gutter"), 12.0);
    let theme = ThemeValues::light().with_override(&ov);
    let s = spec.resolve(&theme, &StyleEnv::default());

    // `text-[15px]/[22px]` overrides `text-sm/6`.
    assert_eq!(s.style().font_size, 15.0);
    assert_eq!(s.line_height, Some(nativeview_store::Length::points(22.0)));
    // `-m-[--gutter]` resolves to negated `-12.0`.
    assert_eq!(s.layout().margin.top, -12.0);
    assert_eq!(s.layout().margin.left, -12.0);
    // `starting:opacity-0` must not clobber resting `opacity-100`.
    assert_eq!(s.style().opacity, 1.0);
    // `w-[65ch]` -> 65 * 0.5rem * 16 = 520px; `h-[100svh]` -> 100%.
    assert_eq!(s.layout().width, nativeview_abi::Dimension::Points(520.0));
    assert_eq!(s.layout().height, nativeview_abi::Dimension::Percent(100.0));
}

#[test]
fn state_variant_corner_shapes_inherit_base_radius_and_shape() {
    use nativeview_style::{BoxShape, CornerSpec};

    let resolve = |s: nativeview_style::TypedStyle| {
        let rules = s.state_rules();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].state, InteractionState::HOVER);
        rules[0].patch.resolved_border_shape(&s)
    };
    let env = StyleEnv::default();
    let theme = ThemeValues::light();

    assert_eq!(
        resolve(tw!("rounded-xl hover:corner-scoop").resolve(&theme, &env)),
        Some(BoxShape::Rect { corners: [CornerSpec::scoop(12.0); 4] })
    );
    assert_eq!(
        resolve(tw!("hover:corner-scoop rounded-xl").resolve(&theme, &env)),
        Some(BoxShape::Rect { corners: [CornerSpec::scoop(12.0); 4] })
    );
    assert_eq!(
        resolve(tw!("rounded-xl corner-scoop hover:rounded-2xl").resolve(&theme, &env)),
        Some(BoxShape::Rect { corners: [CornerSpec::scoop(16.0); 4] })
    );
    assert_eq!(
        resolve(tw!("rounded-xl corner-scoop hover:corner-bevel").resolve(&theme, &env)),
        Some(BoxShape::Rect { corners: [CornerSpec::bevel(12.0); 4] })
    );
    assert_eq!(resolve(tw!("rounded-md hover:rounded-xl").resolve(&theme, &env)), None);
}
