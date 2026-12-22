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
    let rules = s.style_rules();

    assert!(rules.iter().any(|r| r.predicate.state.self_mask == InteractionState::HOVER));
    assert!(rules.iter().any(|r| r.predicate.state.self_mask == InteractionState::FOCUS_VISIBLE));
    assert!(rules.iter().any(|r| r.predicate.state.self_mask == InteractionState::OPEN));
    assert!(rules.iter().any(|r| r.predicate.state.self_mask == InteractionState::CHECKED));
    assert!(rules.iter().any(|r| r.predicate.state.self_mask == InteractionState::INVALID));
    assert!(rules.iter().any(|r| r.predicate.state.self_mask == InteractionState::GROUP_HOVER));
    assert!(
        rules
            .iter()
            .any(|r| r.predicate.state.self_mask == (InteractionState::HOVER | InteractionState::ACTIVE)),
        "compound state stack `hover:active:` must combine InteractionState bits"
    );

    // Adjacent `focus-visible:ring-2 focus-visible:ring-ring` are grouped into one state rule.
    let fv_rules: Vec<_> = rules
        .iter()
        .filter(|r| r.predicate.state.self_mask == InteractionState::FOCUS_VISIBLE)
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

    let r: Vec<_> = s
        .style_rules()
        .iter()
        .filter_map(|rule| rule.predicate.media)
        .collect();
    assert_eq!(r.len(), 5);
    assert_eq!(r[0].min_width_opt(), Some(768));
    assert_eq!(r[1].max_width_opt(), Some(767));
    // Verify non-overlapping boundary at 767 vs 768
    let env_767 = MediaEnv { width_pt: 767.5, ..MediaEnv::default() };
    let env_768 = MediaEnv { width_pt: 768.0, ..MediaEnv::default() };
    assert!(!r[0].matches(&env_767) && r[1].matches(&env_767));
    assert!(r[0].matches(&env_768) && !r[1].matches(&env_768));

    assert_eq!(r[2].min_width_opt(), Some(500));
    assert_eq!(r[2].max_width_opt(), Some(899));
    assert_eq!(r[3].reduced_motion_opt(), Some(true));
    assert_eq!(r[4].pointer_opt(), Some(MediaPointer::Coarse));

    let cr: Vec<_> = s
        .style_rules()
        .iter()
        .filter_map(|rule| rule.predicate.containers.first())
        .collect();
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
    assert_eq!(s_light.style_rules().len(), 1); // only motion-reduce:hover

    // Dark mode: dark:hover + dark:md + dark:@md/sidebar + ios:dark:pt-safe + motion-reduce:hover all emit.
    let s_dark = spec.resolve(&dark, &ios_env);
    assert_eq!(s_dark.layout().padding.top, 50.0);
    assert_eq!(s_dark.layout().padding.left, 0.0);
    let dark_state: Vec<_> = s_dark
        .style_rules()
        .iter()
        .filter(|r| !r.predicate.state.self_mask.is_empty())
        .collect();
    let dark_media: Vec<_> = s_dark
        .style_rules()
        .iter()
        .filter(|r| r.predicate.media.is_some())
        .collect();
    let dark_cont: Vec<_> = s_dark
        .style_rules()
        .iter()
        .filter(|r| !r.predicate.containers.is_empty())
        .collect();
    assert_eq!(dark_state.len(), 2);
    assert_eq!(dark_media.len(), 1);
    assert_eq!(dark_media[0].predicate.media.unwrap().min_width_opt(), Some(768));
    assert_eq!(
        dark_media[0]
            .patch
            .patch
            .get_prop(Layout::PADDING_LEFT),
        Some(nativeview_store::Length::points(24.0))
    );
    assert_eq!(dark_cont.len(), 1);
    assert_eq!(dark_cont[0].predicate.containers[0].name.as_deref(), Some("sidebar"));
    assert_eq!(dark_cont[0].predicate.containers[0].query.min_width_opt(), Some(448));

    let expected_slot = nativeview_store::SemanticColorSlot::role_alpha(
        SemanticColor::Primary.index() as u8,
        0.8,
    );
    assert_eq!(
        dark_state[0]
            .patch
            .patch
            .get_semantic_color(Visual::BACKGROUND),
        Some(expected_slot)
    );
    let expected = expected_slot.resolve(&dark.colors).unwrap();
    assert_eq!(
        dark_state[0]
            .patch
            .patch
            .get_prop_with_palette(Visual::BACKGROUND, Some(&dark.colors)),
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
    // `w-[65ch]` -> 65 * 0.5rem * 16 = 520px; `h-[100svh]` -> true Svh(100.0).
    assert_eq!(s.layout().width, nativeview_abi::Dimension::Points(520.0));
    assert_eq!(s.layout().height, nativeview_abi::Dimension::Svh(100.0));
}

#[test]
fn state_variant_corner_shapes_inherit_base_radius_and_shape() {
    use nativeview_style::{BoxShape, CornerSpec};

    let resolve = |s: nativeview_style::TypedStyle| {
        let rules = s.style_rules();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].predicate.state.self_mask, InteractionState::HOVER);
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

#[test]
fn semantic_colors_shadows_and_text_res_lower_into_patches() {
    use nativeview_store::{NodeId, NodeStore, Rgba, SemanticColorSlot};
    use nativeview_style::PendingStylePatch;
    use nativeview_tables::rules::StyleRules;
    use nativeview_tables::tables::{BoxShadows, Responsive, Typography};

    let pure_semantic_spec = tw!(
        "bg-surface hover:bg-primary/80 hover:border-border focus-visible:ring-2 \
         focus-visible:ring-ring md:text-muted md:text-overflow-[…_more]"
    );
    assert!(
        pure_semantic_spec.is_pure_semantic(),
        "semantic colors in state/media patches must preserve pure-semantic class identity"
    );

    let spec = tw!(
        "bg-surface hover:bg-primary/80 hover:border-border hover:shadow-md \
         active:shadow-none focus-visible:ring-2 focus-visible:ring-ring \
         md:text-muted md:text-overflow-[…_more]"
    );

    let light = ThemeValues::light();
    let dark = ThemeValues::dark();
    let s = spec.resolve(&light, &StyleEnv::default());

    let hover = s
        .style_rules()
        .iter()
        .find(|r| r.predicate.state.self_mask == InteractionState::HOVER)
        .expect("hover rule");
    let primary_80 = SemanticColorSlot::role_alpha(SemanticColor::Primary.index() as u8, 0.8);
    assert_eq!(hover.patch.patch.get_semantic_color(Visual::BACKGROUND), Some(primary_80));
    assert_eq!(
        hover.patch.patch.get_semantic_color(Visual::BORDER_COLOR),
        Some(SemanticColorSlot::role(SemanticColor::Border.index() as u8))
    );
    assert_eq!(
        hover
            .patch
            .patch
            .get_prop_with_palette(Visual::BACKGROUND, Some(&light.colors)),
        Some(Rgba::from(primary_80.resolve(&light.colors).unwrap()))
    );
    assert_eq!(
        hover
            .patch
            .patch
            .get_prop_with_palette(Visual::BACKGROUND, Some(&dark.colors)),
        Some(Rgba::from(primary_80.resolve(&dark.colors).unwrap()))
    );
    assert!(
        hover.patch.box_shadows.as_deref().is_some_and(|sh| !sh.is_empty()),
        "hover:shadow-md must stage non-empty box_shadows"
    );

    let active = s
        .style_rules()
        .iter()
        .find(|r| r.predicate.state.self_mask == InteractionState::ACTIVE)
        .expect("active rule");
    assert_eq!(
        active.patch.box_shadows.as_deref(),
        Some(&[][..]),
        "active:shadow-none must stage Some(empty) to clear shadows"
    );

    let fv = s
        .style_rules()
        .iter()
        .find(|r| r.predicate.state.self_mask == InteractionState::FOCUS_VISIBLE)
        .expect("focus-visible rule");
    assert_eq!(
        fv.patch.patch.get_semantic_color(Visual::OUTLINE_COLOR),
        Some(SemanticColorSlot::role(SemanticColor::Ring.index() as u8))
    );

    let md = s
        .style_rules()
        .iter()
        .find(|r| r.predicate.media.is_some())
        .expect("md rule");
    assert_eq!(
        md.patch.patch.get_semantic_color(Typography::COLOR),
        Some(SemanticColorSlot::role(SemanticColor::Muted.index() as u8))
    );
    assert_eq!(md.patch.text_overflow_token.as_deref(), Some("… more"));

    // Apply onto NodeStore and verify staged shadows, text_overflow_token, and list_marker intern
    // into `Res<BoxShadows>` and `Res<TextRes>` inside the stored rules.
    let styled = s.on_state(
        InteractionState::OPEN,
        PendingStylePatch::new().list_marker("({n}) "),
    );
    let mut store = NodeStore::new();
    let mut changes = nativeview_store::ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let id = tx.create();
        tx.set_children(NodeId::ROOT, &[id]);
        styled.apply_to_tx(&mut tx, id);
        tx.commit_into(&mut changes);
        id
    };

    let sr_id = store.row::<Responsive>(node).style_rules();
    let sr = store.resource::<StyleRules>(sr_id).expect("style rules");
    let hover_stored = sr
        .iter()
        .find(|rv| rv.predicate.self_mask == InteractionState::HOVER)
        .expect("stored hover")
        .patch;
    let sh_id = hover_stored
        .get_res_id(Visual::BOX_SHADOWS)
        .expect("stored shadow res");
    assert!(!store.resource::<BoxShadows>(sh_id).expect("shadows").is_empty());

    let active_stored = sr
        .iter()
        .find(|rv| rv.predicate.self_mask == InteractionState::ACTIVE)
        .expect("stored active")
        .patch;
    assert_eq!(
        active_stored.get_res_id(Visual::BOX_SHADOWS),
        Some(nativeview_store::ResourceId::NONE)
    );

    let open_stored = sr
        .iter()
        .find(|rv| rv.predicate.self_mask == InteractionState::OPEN)
        .expect("stored open")
        .patch;
    let lm_id = open_stored
        .get_res_id(Typography::LIST_MARKER)
        .expect("stored list_marker");
    assert_eq!(store.text_res(lm_id), "({n}) ");

    let md_stored = sr
        .iter()
        .find(|rv| rv.predicate.media.is_some())
        .expect("stored md rule")
        .patch;
    let tok_id = md_stored
        .get_res_id(Typography::TEXT_OVERFLOW_TOKEN)
        .expect("stored text_overflow_token");
    assert_eq!(store.text_res(tok_id), "… more");
}

#[test]
fn font_family_utilities_lower_into_state_media_and_container_patches() {
    use nativeview_store::{NodeId, NodeStore};
    use nativeview_tables::rules::StyleRules;
    use nativeview_tables::tables::{Responsive, Typography};

    let theme = ThemeValues::light();
    let s = tw!("font-sans hover:font-mono md:font-serif @md:font-mono")
        .resolve(&theme, &StyleEnv::default());
    assert_eq!(s.font_family_value(), Some(theme.font_sans.as_ref()));

    let hover = s
        .style_rules()
        .iter()
        .find(|r| r.predicate.state.self_mask == InteractionState::HOVER)
        .expect("hover rule");
    assert_eq!(hover.patch.font_family.as_deref(), Some(theme.font_mono.as_ref()));

    let md = s
        .style_rules()
        .iter()
        .find(|r| r.predicate.media.is_some())
        .expect("md rule");
    assert_eq!(md.patch.font_family.as_deref(), Some(theme.font_serif.as_ref()));

    let cq = s
        .style_rules()
        .iter()
        .find(|r| !r.predicate.containers.is_empty())
        .expect("container rule");
    assert_eq!(cq.patch.font_family.as_deref(), Some(theme.font_mono.as_ref()));

    let mut store = NodeStore::new();
    let mut changes = nativeview_store::ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let id = tx.create();
        tx.set_children(NodeId::ROOT, &[id]);
        s.apply_to_tx(&mut tx, id);
        tx.commit_into(&mut changes);
        id
    };
    assert_eq!(store.text_res(store.row::<Typography>(node).font_family()), theme.font_sans.as_ref());

    let rules = store.resource::<StyleRules>(store.row::<Responsive>(node).style_rules()).expect("style rules");
    let hp = rules.iter().find(|rv| rv.predicate.self_mask == InteractionState::HOVER).expect("hover patch").patch;
    assert_eq!(store.text_res(hp.get_res_id(Typography::FONT_FAMILY).expect("hover ff")), theme.font_mono.as_ref());

    let mp = rules.iter().find(|rv| rv.predicate.media.is_some()).expect("md patch").patch;
    assert_eq!(store.text_res(mp.get_res_id(Typography::FONT_FAMILY).expect("md ff")), theme.font_serif.as_ref());

    let cp = rules.iter().find(|rv| rv.predicate.has_containers()).expect("@md patch").patch;
    assert_eq!(store.text_res(cp.get_res_id(Typography::FONT_FAMILY).expect("@md ff")), theme.font_mono.as_ref());
}
