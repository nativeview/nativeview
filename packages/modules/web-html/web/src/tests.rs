use super::*;
use nativeview_backend_web::html::FOSTER_PARENT_TRAP_TAGS;
use nativeview_backend_web::{StreamingError, WebBackend, WebStoreRenderer};
use nativeview_engine::StoreBackend;
use nativeview_store::ChangeSet;
use nativeview_web_html::{FormMethod, HtmlForm, HtmlSemantics, SemanticElement, StreamBoundary};

/// `<select>` without `<option>` children is unusable, so `SemanticElement` deliberately does
/// not offer it; 3P plugins produce it (see [`SelectTagSystem`]).
const PLUGIN_ONLY_TRAP_TAGS: &[&str] = &["select"];

/// Test-only plugin rendering any node carrying `HtmlDataAttrs` as `<select>`.
struct SelectTagSystem;

impl WebTableSystem for SelectTagSystem {
    fn slot(&self) -> TableSlot {
        HtmlDataAttrs::slot()
    }

    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("select")
    }
}

/// Every foster-parenting trap tag `SemanticElement` offers round-trips through `parse` /
/// `as_html_tag`; the rest are exactly the documented plugin-only tags.
#[test]
fn every_foster_parent_trap_tag_round_trips_through_semantic_element() {
    for &tag in FOSTER_PARENT_TRAP_TAGS {
        let el = SemanticElement::parse(tag);
        if PLUGIN_ONLY_TRAP_TAGS.contains(&tag) {
            assert_eq!(el, None, "{tag} must stay plugin-only");
            continue;
        }
        let el = el.unwrap_or_else(|| panic!("{tag} has no SemanticElement"));
        assert_eq!(el.as_html_tag(), tag);
        assert_eq!(SemanticElement::parse(&format!(" {} ", tag.to_uppercase())), Some(el));
    }
    for &el in SemanticElement::ALL {
        let parsed = SemanticElement::parse(el.as_html_tag());
        assert_eq!(parsed, Some(el), "{el:?} must round-trip");
    }
    assert_eq!(SemanticElement::parse("marquee"), None);
}

#[test]
fn stream_slot_directly_inside_semantic_tfoot_or_plugin_select_fails_placement_hygiene() {
    for tag in ["tfoot", "select"] {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            let parent = tx.create();
            let slot = tx.create();
            if tag == "select" {
                tx.edit::<HtmlDataAttrs>(parent).entries(None);
            } else {
                tx.edit::<HtmlSemantics>(parent).element(Some(SemanticElement::Tfoot));
            }
            tx.edit::<StreamBoundary>(slot).stream_slot("rows");
            tx.set_children(parent, &[slot]);
            tx.set_children(NodeId::ROOT, &[parent]);
            tx.commit_into(&mut changes);
        }
        let mut web = WebBackend::new();
        register_web_html_systems(web.table_registry_mut());
        web.table_registry_mut().register(SelectTagSystem);
        web.commit(&store, &changes).unwrap();
        match web.render_ssr_streaming_shell(&store) {
            Err(StreamingError::InvalidSlotPlacement(msg)) => {
                assert!(msg.contains(&format!("<{tag}>")), "{msg}");
            }
            other => panic!("<{tag}> parent must be rejected, got {other:?}"),
        }
    }
}

#[test]
fn web_html_and_html5_plugins_work_uniformly_on_live_and_ssr() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let html_n;
    let dialog_n;
    let form_n;
    {
        let mut tx = store.tx();
        html_n = tx.create();
        dialog_n = tx.create();
        form_n = tx.create();
        tx.set_children(NodeId::ROOT, &[html_n, dialog_n, form_n]);
        tx.edit::<WebHtml>(html_n)
            .tag("article")
            .html("<h1>Hello</h1><p>World</p>");
        tx.edit::<HtmlSemantics>(dialog_n)
            .element(Some(SemanticElement::Dialog))
            .open(true);
        tx.edit::<HtmlDataAttrs>(dialog_n)
            .entries(Some(&DataAttrList::from_pairs(vec![(
                "data-state".into(),
                "open".into(),
            )])));
        tx.edit::<HtmlForm>(form_n)
            .action("/api/save")
            .method(Some(FormMethod::Post))
            .novalidate(true);
        tx.commit_into(&mut changes);
    }

    // Without plugins registered, WebStoreRenderer has ZERO built-in knowledge of HTML5 tables.
    let mut bare = WebStoreRenderer::new();
    bare.commit(&store, &changes).unwrap();
    assert_eq!(bare.realized(html_n).unwrap().tag, "div");
    assert_eq!(bare.realized(dialog_n).unwrap().tag, "div");
    assert_eq!(bare.realized(form_n).unwrap().tag, "div");
    assert!(bare.plugin_inner_html(html_n).is_none());
    assert!(!bare.render_ssr(&store, NodeId::ROOT).contains("<h1>Hello</h1>"));

    // With uniform plugins registered, BOTH live DOM and SSR emit full HTML5 semantics.
    let mut with_plugins = WebStoreRenderer::new();
    register_web_html_systems(with_plugins.registry_mut());
    with_plugins.commit(&store, &changes).unwrap();
    assert_eq!(with_plugins.realized(html_n).unwrap().tag, "article");
    assert_eq!(with_plugins.realized(dialog_n).unwrap().tag, "dialog");
    assert_eq!(with_plugins.realized(form_n).unwrap().tag, "form");
    assert_eq!(
        with_plugins.plugin_inner_html(html_n),
        Some("<h1>Hello</h1><p>World</p>")
    );
    let ssr = with_plugins.render_ssr(&store, NodeId::ROOT);
    assert!(ssr.contains("<article "));
    assert!(ssr.contains("<h1>Hello</h1><p>World</p></article>"));
    assert!(ssr.contains("<dialog "));
    assert!(ssr.contains(" open"));
    assert!(ssr.contains("data-state=\"open\""));
    assert!(ssr.contains("<form "));
    assert!(ssr.contains("action=\"/api/save\""));
    assert!(ssr.contains("method=\"post\""));
    assert!(ssr.contains(" novalidate"));
}

#[test]
fn html_semantics_watches_overlay_slot_and_matches_ssr_open_state() {
    use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer};
    use nativeview_web_html::PopoverMode;

    assert!(HtmlSemanticsWebSystem.watched_slots().contains(Overlay::slot()));
    assert!(HtmlSemanticsWebSystem.watched_slots().contains(nativeview_tables::tables::Accessibility::slot()));

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (dlg, pop) = {
        let mut tx = store.tx();
        let dlg = tx.create();
        tx.edit::<HtmlSemantics>(dlg)
            .element(Some(SemanticElement::Dialog))
            .open(false);
        tx.edit::<Overlay>(dlg)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::NONE);

        let pop = tx.create();
        tx.edit::<HtmlSemantics>(pop).popover(Some(PopoverMode::Manual));
        tx.edit::<Overlay>(pop)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::NONE);

        tx.set_children(NodeId::ROOT, &[dlg, pop]);
        tx.commit_into(&mut changes);
        (dlg, pop)
    };

    let mut renderer = WebStoreRenderer::new();
    register_web_html_systems(renderer.registry_mut());
    renderer.commit(&store, &changes).unwrap();
    let ssr_closed = renderer.render_ssr(&store, NodeId::ROOT);
    assert!(!ssr_closed.contains(" open>"), "closed dialog must not have open attr: {ssr_closed}");
    assert!(!ssr_closed.contains("data-nv-open=\"true\""));

    // Mutate ONLY Overlay::options (without touching HtmlSemantics!) -> watches_slot must fire!
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(dlg).options(OverlayFlags::OPEN);
        tx.edit::<Overlay>(pop).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).unwrap();
    let ssr_open = renderer.render_ssr(&store, NodeId::ROOT);
    assert!(ssr_open.contains(" open"), "Overlay::OPEN dialog must emit open in SSR: {ssr_open}");
    assert!(
        ssr_open.contains("data-nv-open=\"true\""),
        "Overlay::OPEN popover must emit data-nv-open in SSR: {ssr_open}"
    );
    assert!(
        renderer
            .plugin_attrs(pop)
            .iter()
            .any(|(k, v)| k == "data-nv-open" && v == "true"),
        "Overlay-only mutation must trigger HtmlSemanticsWebSystem::commit_node"
    );

    // Close via Overlay-only mutation -> attrs cleared on both live and SSR.
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(dlg).options(OverlayFlags::NONE);
        tx.edit::<Overlay>(pop).options(OverlayFlags::NONE);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).unwrap();
    let ssr_reclosed = renderer.render_ssr(&store, NodeId::ROOT);
    assert!(!ssr_reclosed.contains("data-nv-open=\"true\""));
    assert!(
        !renderer
            .plugin_attrs(pop)
            .iter()
            .any(|(k, _)| k == "data-nv-open")
    );
}
