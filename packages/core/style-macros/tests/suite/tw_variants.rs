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
    assert_eq!(fv_rules[0].patch.box_borders.expect("ring box_borders").ring_width, 2.0);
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
    assert_eq!(dark_media.len(), 2);
    assert_eq!(dark_media[0].predicate.media.unwrap().min_width_opt(), Some(768));
    assert_eq!(dark_media[1].predicate.media.unwrap().reduced_motion_opt(), Some(true));
    assert_eq!(dark_media[1].predicate.state.self_mask, InteractionState::HOVER);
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
        fv.patch.box_borders.expect("ring box_borders").semantic_slots[nativeview_tables::tables::SEM_SLOT_RING],
        SemanticColorSlot::role(SemanticColor::Ring.index() as u8)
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

#[test]
fn s2_compound_variants_media_group_peer_data_aria_has_and_containers() {
    use nativeview_style::{css_theme, TypedStyle};
    use nativeview_tables::media::{MediaContrast, MediaOrientation};
    use nativeview_tables::rules::AttrMatch;
    use nativeview_tables::tables::Display;
    use nativeview_tables::StylePatchExt;

    let theme = ThemeValues::light();
    let env = StyleEnv::default();

    // Compound variants + container >= @4xl + named @max-[500px]/panel
    let compound = tw!(
        "md:hover:bg-primary/80 @md/card:hover:p-[16px] md:@lg:text-muted \
         @sm/a:@lg/b:opacity-50 @4xl:grid-cols-4 @max-[500px]/panel:hidden \
         @md/card:group-hover/row:text-primary"
    )
    .resolve(&theme, &env);
    let rules = compound.style_rules();
    assert_eq!(rules.len(), 7);

    // md:hover:bg-primary/80
    assert_eq!(rules[0].predicate.media.unwrap().min_width_opt(), Some(768));
    assert_eq!(rules[0].predicate.state.self_mask, InteractionState::HOVER);

    // @md/card:hover:p-[16px]
    assert_eq!(rules[1].predicate.containers.len(), 1);
    assert_eq!(rules[1].predicate.containers[0].name.as_deref(), Some("card"));
    assert_eq!(rules[1].predicate.containers[0].query.min_width_opt(), Some(448));
    assert_eq!(rules[1].predicate.state.self_mask, InteractionState::HOVER);

    // md:@lg:text-muted
    assert_eq!(rules[2].predicate.media.unwrap().min_width_opt(), Some(768));
    assert_eq!(rules[2].predicate.containers[0].query.min_width_opt(), Some(512));

    // @sm/a:@lg/b:opacity-50
    assert_eq!(rules[3].predicate.containers.len(), 2);
    assert_eq!(rules[3].predicate.containers[0].name.as_deref(), Some("a"));
    assert_eq!(rules[3].predicate.containers[0].query.min_width_opt(), Some(384));
    assert_eq!(rules[3].predicate.containers[1].name.as_deref(), Some("b"));
    assert_eq!(rules[3].predicate.containers[1].query.min_width_opt(), Some(512));

    // @4xl:grid-cols-4
    assert_eq!(rules[4].predicate.containers[0].query.min_width_opt(), Some(896));

    // @max-[500px]/panel:hidden
    assert_eq!(rules[5].predicate.containers[0].name.as_deref(), Some("panel"));
    assert_eq!(rules[5].predicate.containers[0].query.max_width_opt(), Some(499));
    assert_eq!(rules[5].patch.patch.get_prop(Layout::DISPLAY), Some(Display::None));

    // @md/card:group-hover/row:text-primary
    assert_eq!(rules[6].predicate.containers[0].name.as_deref(), Some("card"));
    let g = rules[6].predicate.state.group.as_ref().expect("named group");
    assert_eq!(g.name.as_deref(), Some("row"));
    assert_eq!(g.state, InteractionState::HOVER);

    // Extended media features: print, not-print, portrait, landscape, contrast-more/less, forced-colors
    let media_ext = tw!(
        "print:hidden not-print:flex portrait:opacity-80 landscape:opacity-90 \
         contrast-more:border-2 contrast-less:opacity-50 forced-colors:outline-2"
    )
    .resolve(&theme, &env);
    let mrules = media_ext.style_rules();
    assert_eq!(mrules.len(), 7);
    assert!(mrules[0].predicate.media.unwrap().is_print());
    assert!(mrules[1].predicate.media.unwrap().is_not_print());
    assert_eq!(mrules[2].predicate.media.unwrap().orientation_opt(), Some(MediaOrientation::Portrait));
    assert_eq!(mrules[3].predicate.media.unwrap().orientation_opt(), Some(MediaOrientation::Landscape));
    assert_eq!(mrules[4].predicate.media.unwrap().contrast_opt(), Some(MediaContrast::More));
    assert_eq!(mrules[5].predicate.media.unwrap().contrast_opt(), Some(MediaContrast::Less));
    assert_eq!(mrules[6].predicate.media.unwrap().forced_colors_opt(), Some(true));

    // Named group/card + peer/toggle + data-* + aria-* + has-[*]
    let sel = tw!(
        "group/card peer/toggle group-hover/card:text-primary peer-checked/toggle:bg-primary \
         data-[state=open]:border-primary data-[active]:opacity-100 \
         aria-pressed:bg-accent aria-busy:opacity-50 aria-required:border-2 \
         aria-current:opacity-90 aria-haspopup:opacity-80 \
         has-[:checked]:border-primary has-[>_data-state=open]:opacity-100"
    )
    .resolve(&theme, &env);
    let meta = sel.selector_meta().expect("named group & peer populate selector_meta");
    assert_eq!(meta.group_name.as_deref(), Some("card"));
    assert_eq!(meta.peer_name.as_deref(), Some("toggle"));
    let srules = sel.style_rules();
    assert_eq!(srules[0].predicate.state.group.as_ref().unwrap().name.as_deref(), Some("card"));
    assert_eq!(srules[1].predicate.state.peer.as_ref().unwrap().name.as_deref(), Some("toggle"));
    assert_eq!(srules[1].predicate.state.peer.as_ref().unwrap().state, InteractionState::CHECKED);
    assert_eq!(srules[2].predicate.state.attrs, vec![AttrMatch::equals("state", "open")]);
    assert_eq!(srules[3].predicate.state.attrs, vec![AttrMatch::exists("active")]);
    assert_eq!(srules[4].predicate.state.self_mask, InteractionState::PRESSED);
    assert_eq!(srules[5].predicate.state.self_mask, InteractionState::BUSY);
    assert_eq!(srules[6].predicate.state.self_mask, InteractionState::REQUIRED);
    assert_eq!(srules[7].predicate.state.self_mask, InteractionState::CURRENT);
    assert_eq!(srules[8].predicate.state.self_mask, InteractionState::HAS_POPUP);
    let hc0 = srules[9].predicate.state.has_child.as_ref().expect("has-[:checked]");
    assert_eq!(hc0.state, InteractionState::CHECKED);
    assert!(!hc0.direct_only);
    let hc1 = srules[10].predicate.state.has_child.as_ref().expect("has-[> data-state=open]");
    assert!(hc1.direct_only);
    assert_eq!(hc1.attr, Some(AttrMatch::equals("state", "open")));

    // Ergonomic TypedStyle::print_with / not_print_with builders
    let ts = TypedStyle::new()
        .print_with(|p| p.display(Display::None))
        .not_print_with(|p| p.opacity(0.9));
    assert_eq!(ts.style_rules().len(), 2);
    assert!(ts.style_rules()[0].predicate.media.unwrap().is_print());
    assert!(ts.style_rules()[1].predicate.media.unwrap().is_not_print());

    // `@custom-variant` propagated onto `CssThemePack`
    let pack = css_theme!(
        r#"
        @custom-variant active-row (&:where([data-active="true"]));
        :root { --primary: #2563eb; }
        "#
    );
    assert_eq!(pack.custom_variants().len(), 1);
    assert_eq!(pack.custom_variant("active-row").unwrap().condition, "(&:where([data-active=\"true\"]))");
}
