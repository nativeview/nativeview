use super::*;

#[cfg(feature = "ssr")]
#[test]
fn ssr_emits_aria_live_for_off_polite_assertive_and_omits_unset() {
    use nativeview_tables::tables::{Accessibility, AriaLive, AriaRole};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (unset, off, polite, assertive) = {
        let mut tx = store.tx();
        let u = tx.create();
        let o = tx.create();
        let p = tx.create();
        let a = tx.create();
        tx.set_children(NodeId::ROOT, &[u, o, p, a]);
        tx.edit::<Accessibility>(u).live(None);
        tx.edit::<Accessibility>(o).live(Some(AriaLive::Off));
        tx.edit::<Accessibility>(p).live(Some(AriaLive::Polite)).modal(true);
        tx.edit::<Accessibility>(a)
            .role(Some(AriaRole::Alert))
            .live(Some(AriaLive::Assertive));
        tx.commit_into(&mut changes);
        (u, o, p, a)
    };

    let mut backend = WebBackend::new();
    backend.commit(&store, &changes).unwrap();
    let html = backend.render_html(&store);
    let tag_for = |id: NodeId| {
        let needle = format!("data-nv-id=\"{}\"", id.raw());
        html.split('<')
            .find(|seg| seg.contains(&needle))
            .and_then(|seg| seg.split('>').next())
            .unwrap_or_else(|| panic!("missing element for {needle}: {html}"))
            .to_owned()
    };

    assert!(!tag_for(unset).contains("aria-live"));
    assert!(tag_for(off).contains("aria-live=\"off\""));
    assert!(tag_for(polite).contains("aria-live=\"polite\""));
    // `Accessibility::modal` -> `aria-modal`: the focus-trap fallback where `:modal` is unsupported.
    assert!(tag_for(polite).contains("aria-modal=\"true\""));
    assert!(!tag_for(off).contains("aria-modal"));
    let assertive_tag = tag_for(assertive);
    assert!(assertive_tag.contains("role=\"alert\""));
    assert!(assertive_tag.contains("aria-live=\"assertive\""));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn patch_css_emits_single_side_padding_margin_logical_combo_overflow_axes_and_nested_wire_resources() {
    use nativeview_tables::interaction::InteractionState;
    use nativeview_tables::layout_ext::GridTrack;
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::paint::{BackgroundFill, GradientStop};
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::{
        BackgroundFillRes, GridLayout, GridTracks, Layout, Overflow, Responsive, Visual,
    };
    use nativeview_store::wire::{WireDecoder, WireEncoder};
    use nativeview_store::{Length, NodeStore};

    let decls = |patch: &RowPatch, store: Option<&NodeStore>, css: &mut String| {
        let mut words = Vec::new();
        assert!(nativeview_store::FlatResource::write_words(patch, &mut words));
        let view = nativeview_store::RowPatchView::from_words(&words).expect("valid RowPatch words");
        crate::patch_css::write_row_patch_view_decls(view, store, css);
    };

    // 1. Single-side padding & margin are emitted (never silently dropped).
    let mut single_side = RowPatch::new();
    single_side
        .set(Layout::PADDING_TOP, Length::points(12.0))
        .set(Layout::MARGIN_LEFT, Length::points(-4.0));
    let mut css = String::new();
    decls(&single_side, None, &mut css);
    assert!(css.contains("padding-top:12px;"), "got: {css}");
    assert!(css.contains("margin-left:-4px;"), "got: {css}");

    // 2. Combining `.padding(8.0).padding_inline_start(16.0)` preserves top/bottom + logical inline.
    let combo = RowPatch::new()
        .padding(8.0)
        .padding_inline_start(16.0)
        .margin(6.0)
        .margin_inline_end(10.0);
    css.clear();
    decls(&combo, None, &mut css);
    assert!(css.contains("padding-top:8px;"), "got: {css}");
    assert!(css.contains("padding-bottom:8px;"), "got: {css}");
    assert!(css.contains("padding-inline-start:16px;"), "got: {css}");
    assert!(css.contains("margin-top:6px;"), "got: {css}");
    assert!(css.contains("margin-bottom:6px;"), "got: {css}");
    assert!(css.contains("margin-inline-end:10px;"), "got: {css}");

    // 3. Overflow X/Y distinct, single-axis Y, and equal shorthand.
    let mut ov_xy = RowPatch::new();
    ov_xy
        .set(Visual::OVERFLOW_X, Overflow::Hidden)
        .set(Visual::OVERFLOW_Y, Overflow::Auto);
    css.clear();
    decls(&ov_xy, None, &mut css);
    assert!(css.contains("overflow-x:hidden;overflow-y:auto;"), "got: {css}");

    let mut ov_y_only = RowPatch::new();
    ov_y_only.set(Visual::OVERFLOW_Y, Overflow::Scroll);
    css.clear();
    decls(&ov_y_only, None, &mut css);
    assert!(css.contains("overflow-y:scroll;"), "got: {css}");
    assert!(!css.contains("overflow-x:"), "got: {css}");

    // 4. Nested `BackgroundFillRes` inside `StateRules` + nested `GridTracks` inside `ResponsiveRules`
    //    round-tripped over `NV02` wire into a replica `WebBackend` SSR stylesheet!
    let mut prod = NodeStore::new();
    let mut prod_changes = ChangeSet::default();
    let node = {
        let mut tx = prod.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.with_temp_resources(|scope| {
            let grad_id = scope.intern(&BackgroundFillRes(BackgroundFill::linear(
                45.0,
                vec![
                    GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                    GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255)),
                ],
            )));
            let tracks_id = scope.intern(&GridTracks::new(vec![
                GridTrack::Fr(1.0),
                GridTrack::Px(240.0),
            ]));
            let hover_patch = RowPatch::new().background_fill_id(grad_id);
            let media_patch = RowPatch::new().with_res_id(GridLayout::TEMPLATE_COLUMNS, tracks_id);
            scope.tx().edit::<Responsive>(n).style_rules(Some(&StyleRules::new(vec![
                StyleRule::new(RulePredicate::state(InteractionState::HOVER), hover_patch),
                StyleRule::new(RulePredicate::media(MediaQuery::min_width(900)), media_patch),
            ])));
        });
        tx.commit_into(&mut prod_changes);
        n
    };
    let mut wire = Vec::new();
    WireEncoder::default().encode(&prod, &prod_changes, &mut wire);

    let mut replica = NodeStore::replica();
    let mut rep_changes = ChangeSet::default();
    {
        let mut rtx = replica.tx();
        WireDecoder::default().apply(&mut rtx, &wire).unwrap();
        rtx.commit_into(&mut rep_changes);
    }
    let mut web = WebBackend::new();
    web.commit(&replica, &rep_changes).unwrap();
    let (css_out, _) = web.stylesheet().serialize_css();
    assert!(
        css_out.contains("linear-gradient(45deg"),
        "wire replica Web CSS must emit nested StateRules gradient: {css_out}"
    );
    assert!(
        css_out.contains("grid-template-columns:1fr 240px;"),
        "wire replica Web CSS must emit nested ResponsiveRules GridTracks: {css_out}"
    );
    let _ = node;
}

#[test]
fn synchronous_reentrant_commit_during_event_callback_has_no_refcell_borrow_conflict() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use nativeview_abi::{EventBatchBuf, InteractionEvent, SurfaceId, TimestampUs};
    use nativeview_tables::tables::Interaction;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    use crate::events::WebEventState;

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let btn = {
        let mut tx = store.tx();
        let b = tx.create();
        tx.set_children(NodeId::ROOT, &[b]);
        tx.edit::<Interaction>(b).listen(InteractionEvent::Press);
        tx.commit_into(&mut changes);
        b
    };

    let state = Rc::new(RefCell::new(WebEventState::new()));
    let events = Rc::new(RefCell::new(EventBatchBuf::new()));
    state.borrow_mut().sync(&store, &changes, |_, _, _| {});

    // Simulate synchronous `on_event` pumping `WebBackend::commit` -> `state.borrow_mut()` &
    // `events.borrow_mut().clear()` inside click callback.
    let reentrant_commit = |st: &Rc<RefCell<WebEventState>>,
                            ev: &Rc<RefCell<EventBatchBuf>>,
                            s: &NodeStore,
                            c: &ChangeSet| {
        st.borrow_mut().sync(s, c, |_, _, _| {});
        ev.borrow_mut().clear();
    };

    // Click path: drop `st_ref` before `notify_event`.
    let st_ref = state.borrow();
    let click_id = st_ref.listens::<Interaction>(btn, InteractionEvent::Press).then_some(btn);
    drop(st_ref);
    assert_eq!(click_id, Some(btn));
    events.borrow_mut().push_press(SurfaceId::ROOT, btn, TimestampUs(1), 5.0, 5.0);
    reentrant_commit(&state, &events, &store, &changes);
}

#[cfg(feature = "ssr")]
#[test]
fn ssr_effective_tab_index_emits_tabindex_only_where_needed() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut web = WebBackend::new();

    {
        let mut tx = store.tx();
        let tab = tx.create();
        let btn = tx.create();
        let prog = tx.create();
        tx.set_children(NodeId::ROOT, &[tab, btn, prog]);

        tx.edit::<DebugId>(tab).id("tab-item");
        tx.edit::<Accessibility>(tab).role(Some(AriaRole::Tab));
        tx.edit::<Interaction>(tab).focusable(true);

        tx.edit::<DebugId>(btn).id("native-btn");
        tx.edit::<Accessibility>(btn).role(Some(AriaRole::Button));
        tx.edit::<Interaction>(btn).focusable(true);

        tx.edit::<DebugId>(prog).id("prog-focus");
        tx.edit::<Interaction>(prog)
            .focusable(true)
            .tab_index(Some(-1));

        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    let html = web.render_ssr(&store).html;

    let open_tag = |id: &str| -> String {
        let marker = format!("id=\"{id}\"");
        let idx = html.find(&marker).unwrap_or_else(|| panic!("missing {id} in {html}"));
        let start = html[..idx].rfind('<').unwrap();
        let end = html[idx..].find('>').unwrap() + idx + 1;
        html[start..end].to_owned()
    };

    let tab_tag = open_tag("tab-item");
    assert!(
        tab_tag.starts_with("<div ")
            && tab_tag.contains("role=\"tab\"")
            && tab_tag.contains("tabindex=\"0\""),
        "focusable <div role=\"tab\"> must emit tabindex=0: {tab_tag}"
    );
    let btn_tag = open_tag("native-btn");
    assert!(
        btn_tag.starts_with("<button ") && !btn_tag.contains("tabindex="),
        "natively focusable <button> must not emit redundant tabindex: {btn_tag}"
    );
    let prog_tag = open_tag("prog-focus");
    assert!(
        prog_tag.contains("tabindex=\"-1\""),
        "explicit tab_index(-1) must be preserved: {prog_tag}"
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn state_rules_emit_hover_text_decoration_and_font_style_css() {
    use nativeview_tables::interaction::InteractionState;
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::{
        FontStyle, Responsive, TextContent, TextDecoration, TextTransform, Typography,
    };
    use nativeview_tables::{RowPatch, StylePatchExt};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let _span = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<TextContent>(n).text("Link");
        tx.edit::<Typography>(n).text_transform(TextTransform::Capitalize);
        tx.edit::<Responsive>(n).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::state(InteractionState::HOVER),
                RowPatch::new()
                    .text_decoration(TextDecoration::UNDERLINE)
                    .font_style(FontStyle::Italic)
                    .text_transform(TextTransform::Uppercase),
            ),
            StyleRule::new(
                RulePredicate::state(InteractionState::ACTIVE),
                RowPatch::new()
                    .text_decoration(TextDecoration::EMPTY)
                    .text_transform(TextTransform::None),
            ),
            StyleRule::new(
                RulePredicate::state(InteractionState::FOCUS_VISIBLE),
                RowPatch::new()
                    .text_decoration(TextDecoration::UNDERLINE.union(TextDecoration::LINE_THROUGH)),
            ),
        ])));
        tx.commit_into(&mut changes);
        n
    };

    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let (css, _) = web.stylesheet().serialize_css();
    assert!(css.contains("text-transform:capitalize;"), "Web CSS must emit base text-transform:capitalize: {css}");
    assert!(css.contains(":hover") && css.contains("text-decoration-line:underline;") && css.contains("text-transform:uppercase;"), "Web CSS hover: {css}");
    assert!(css.contains("font-style:italic;"), "Web CSS hover font-style: {css}");
    assert!(css.contains(":active") && css.contains("text-decoration-line:none;") && css.contains("text-transform:none;"), "Web CSS active: {css}");
    assert!(css.contains(":focus-visible") && css.contains("text-decoration-line:underline line-through;"), "Web CSS focus-visible: {css}");
}

#[test]
fn web_event_state_tracks_keep_focus_count_without_press_listeners() {
    use crate::events::WebEventState;
    use nativeview_tables::tables::Interaction;

    let mut store = NodeStore::new();
    let mut state = WebEventState::new();
    let mut changes = ChangeSet::default();
    let (a, b) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b]);
        // No `Press` or pointer listeners — only `keep_focus_on_press(true)`.
        tx.edit::<Interaction>(a).keep_focus_on_press(true);
        tx.edit::<Interaction>(b).keep_focus_on_press(true);
        tx.commit_into(&mut changes);
        (a, b)
    };
    state.sync(&store, &changes, |_, _, _| {});
    assert_eq!(state.keep_focus_count, 2);

    // Toggle `a` off -> decrements to 1.
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(a).keep_focus_on_press(false);
        tx.commit_into(&mut changes);
    }
    state.sync(&store, &changes, |_, _, _| {});
    assert_eq!(state.keep_focus_count, 1);

    // Toggle `a` back on, then detach `Interaction` from `a` -> 2 -> 1.
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(a).keep_focus_on_press(true);
        tx.commit_into(&mut changes);
    }
    state.sync(&store, &changes, |_, _, _| {});
    assert_eq!(state.keep_focus_count, 2);

    {
        let mut tx = store.tx();
        tx.detach::<Interaction>(a);
        tx.commit_into(&mut changes);
    }
    state.sync(&store, &changes, |_, _, _| {});
    assert_eq!(state.keep_focus_count, 1);

    // Removing `b` drops count back to 0.
    {
        let mut tx = store.tx();
        tx.remove(b);
        tx.commit_into(&mut changes);
    }
    state.sync(&store, &changes, |_, _, _| {});
    assert_eq!(state.keep_focus_count, 0);

    // `reset()` also clears `keep_focus_count`.
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(a).keep_focus_on_press(true);
        tx.commit_into(&mut changes);
    }
    state.sync(&store, &changes, |_, _, _| {});
    assert_eq!(state.keep_focus_count, 1);
    state.reset();
    assert_eq!(state.keep_focus_count, 0);
}

#[cfg(feature = "ssr")]
#[test]
fn ssr_emits_dir_attr_for_explicit_direction_and_omits_inherit() {
    use nativeview_tables::tables::{DebugId, Direction, Layout};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut web = WebBackend::new();
    {
        let mut tx = store.tx();
        let ltr = tx.create();
        let rtl = tx.create();
        let inh = tx.create();
        tx.set_children(NodeId::ROOT, &[ltr, rtl, inh]);
        tx.edit::<DebugId>(ltr).id("dir-ltr");
        tx.edit::<Layout>(ltr).direction(Direction::Ltr);
        tx.edit::<DebugId>(rtl).id("dir-rtl");
        tx.edit::<Layout>(rtl).direction(Direction::Rtl);
        tx.edit::<DebugId>(inh).id("dir-inh");
        tx.edit::<Layout>(inh).direction(Direction::Inherit);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);
    let open_tag = |id: &str| -> String {
        let marker = format!("id=\"{id}\"");
        let idx = ssr.html.find(&marker).unwrap_or_else(|| panic!("missing {id} in {}", ssr.html));
        let start = ssr.html[..idx].rfind('<').unwrap();
        let end = ssr.html[idx..].find('>').unwrap() + idx + 1;
        ssr.html[start..end].to_owned()
    };
    assert!(open_tag("dir-ltr").contains(" dir=\"ltr\""));
    assert!(open_tag("dir-rtl").contains(" dir=\"rtl\""));
    assert!(!open_tag("dir-inh").contains(" dir="));
    assert!(
        crate::css::NV_BASE_RESET_CSS.contains("[data-nv-mirror=\"directional\"]:dir(rtl){scale:-1 1}"),
        "base CSS must use :dir(rtl) + independent scale property for directional mirroring"
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn typography_emits_letter_spacing_and_font_style_for_base_and_state_rules() {
    use nativeview_tables::interaction::InteractionState;
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::{FontStyle, Responsive, TextContent, Typography};
    use nativeview_tables::{RowPatch, StylePatchExt};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.edit::<TextContent>(a).text("Editorial Eyebrow");
        tx.edit::<Typography>(a)
            .letter_spacing(1.2)
            .font_style(FontStyle::Italic);
        tx.edit::<Responsive>(a).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::state(InteractionState::HOVER),
                RowPatch::new().letter_spacing(1.8),
            ),
        ])));
        tx.edit::<TextContent>(b).text("Display Title");
        tx.edit::<Typography>(b).letter_spacing(-0.5);
        tx.commit_into(&mut changes);
    }

    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let (css, _) = web.stylesheet().serialize_css();
    assert!(
        css.contains("letter-spacing:1.2px;"),
        "Web CSS must emit positive letter-spacing: {css}"
    );
    assert!(
        css.contains("font-style:italic;"),
        "Web CSS must emit font-style:italic: {css}"
    );
    assert!(
        css.contains("letter-spacing:-0.5px;"),
        "Web CSS must emit negative display letter-spacing: {css}"
    );
    assert!(
        css.contains(":hover") && css.contains("letter-spacing:1.8px;"),
        "Web CSS must emit hover letter-spacing: {css}"
    );
}

#[test]
fn compact_naming_inference_ignores_static_nv_pressable_base_class() {
    use crate::StyleSheetCache;
    use crate::css::CssClassNaming;

    assert_eq!(CssClassNaming::infer_from_class("nv-pressable"), None);
    assert_eq!(CssClassNaming::infer_from_class("nv-ch"), None);
    assert_eq!(
        CssClassNaming::infer_from_class("nv-btn-0123abcd"),
        Some(CssClassNaming::Readable)
    );
    assert_eq!(
        CssClassNaming::infer_from_class("nv-c-pointer"),
        Some(CssClassNaming::Readable)
    );
    assert_eq!(
        CssClassNaming::infer_from_class("_p1K9p2a"),
        Some(CssClassNaming::Compact)
    );

    // Simulate a release WASM build (`class_naming = Compact`, `naming_explicit = false`)
    // hydrating a Compact SSR page whose only stylesheet rule is static `nv-pressable`.
    let mut sheet = StyleSheetCache::new();
    sheet.class_naming = CssClassNaming::Compact;
    sheet.naming_explicit = false;
    sheet.seed_ssr_hashes(["nv-pressable"]);
    assert_eq!(
        sheet.class_naming(),
        CssClassNaming::Compact,
        "static nv-pressable must never flip Compact hydration to Readable"
    );
}

#[cfg(feature = "ssr")]
#[test]
fn state_rules_emit_focus_within_semantic_and_group_css() {
    use nativeview_abi::ColorRgba;
    use nativeview_tables::interaction::InteractionState;
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::{Interaction, Responsive};
    use nativeview_tables::{RowPatch, StylePatchExt};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let grp = tx.create();
        let child = tx.create();
        tx.set_children(grp, &[child]);
        tx.set_children(NodeId::ROOT, &[grp]);
        tx.edit::<Interaction>(grp).is_group(true);
        tx.edit::<Responsive>(grp)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::FOCUS_WITHIN),
                RowPatch::new().border_color(ColorRgba::rgb(37, 99, 235)),
            )])));
        tx.edit::<Responsive>(child).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::state(InteractionState::GROUP_HOVER),
                RowPatch::new().opacity(0.8),
            ),
            StyleRule::new(
                RulePredicate::state(InteractionState::GROUP_OPEN),
                RowPatch::new().opacity(0.6),
            ),
            StyleRule::new(
                RulePredicate::state(InteractionState::CHECKED | InteractionState::INVALID),
                RowPatch::new().border_color(ColorRgba::rgb(220, 38, 38)),
            ),
        ])));
        tx.commit_into(&mut changes);
    }

    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);
    assert!(ssr.html.contains("nv-grp"), "group node must emit .nv-grp class: {}", ssr.html);
    assert!(
        ssr.style_css.contains(":where(:focus-within){"),
        "must emit :where(:focus-within) rule: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("@media (hover:hover){:where(.nv-grp:hover) .nv-s-"),
        "group-hover must wrap in @media (hover:hover) with :where(.nv-grp:hover) prefix: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains(":where(.nv-grp[aria-expanded=\"true\"]) .nv-s-"),
        "group-open must emit :where(.nv-grp[aria-expanded=\"true\"]) prefix: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains(":is(:checked,[aria-checked=\"true\"]):is(:invalid,[aria-invalid=\"true\"])"),
        "semantic checked + invalid selectors must emit cleanly: {}",
        ssr.style_css
    );
}

#[cfg(feature = "ssr")]
#[test]
fn compact_group_compound_disabled_open_and_nine_state_tiers() {
    use crate::css::stylesheet::StyleSheetCache;
    use crate::css::{CssClassNaming, NV_BASE_RESET_CSS};
    use nativeview_tables::interaction::InteractionState as IS;
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::{Interaction, Responsive};
    use nativeview_tables::{RowPatch, StylePatchExt};

    for t in 0..9 {
        assert!(NV_BASE_RESET_CSS.contains(&format!("nv-st{t}")));
    }
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (grp, child) = {
        let mut tx = store.tx();
        let (grp, child) = (tx.create(), tx.create());
        tx.set_children(grp, &[child]);
        tx.set_children(NodeId::ROOT, &[grp]);
        tx.edit::<Interaction>(grp).is_group(true);
        tx.edit::<Responsive>(child).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::state(IS::DISABLED | IS::GROUP_HOVER), RowPatch::new().opacity(0.4)),
            StyleRule::new(RulePredicate::state(IS::GROUP_DISABLED | IS::DISABLED), RowPatch::new().opacity(0.3)),
            StyleRule::new(RulePredicate::state(IS::GROUP_OPEN | IS::OPEN), RowPatch::new().opacity(0.9)),
        ])));
        tx.commit_into(&mut changes);
        (grp, child)
    };
    let mut web = WebBackend::new().with_css_class_naming(CssClassNaming::Compact);
    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);
    assert!(ssr.html.contains(" _g\""), "compact group emits ._g: {}", ssr.html);
    assert!(
        ssr.style_css.contains("@media (hover:hover){:where(._g:hover) ._s")
            && ssr.style_css.contains(":where(:disabled,[aria-disabled=\"true\"]){opacity:0.4;}}"),
        "DISABLED|GROUP_HOVER: {}", ssr.style_css
    );
    assert!(
        ssr.style_css.contains(":where(._g:is(:disabled,[aria-disabled=\"true\"])) ._s")
            && ssr.style_css.contains(":where(:disabled,[aria-disabled=\"true\"]){opacity:0.3;}"),
        "GROUP_DISABLED|DISABLED: {}", ssr.style_css
    );
    assert!(
        ssr.style_css.contains(":where(._g[aria-expanded=\"true\"]) ._s")
            && ssr.style_css.contains(":where([aria-expanded=\"true\"]){opacity:0.9;}"),
        "GROUP_OPEN|OPEN: {}", ssr.style_css
    );
    let mut sheet = StyleSheetCache::new().with_class_naming(CssClassNaming::Compact);
    let reg = crate::table::WebTableRegistry::new();
    let _ = sheet.resolve_node(&store, grp, &reg);
    let mark = sheet.watermark();
    let _ = sheet.resolve_node(&store, child, &reg);
    let (delta_css, _) = sheet.serialize_css_since(mark);
    assert!(delta_css.contains("@layer nv-st1{") && delta_css.contains("@layer nv-st8{"));
}
