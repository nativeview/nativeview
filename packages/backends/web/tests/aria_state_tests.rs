//! Stateful ARIA attributes (`aria-checked` / `-selected` / `-expanded` / `-pressed` /
//! `-current`) reach the SSR markup, and unset states are absent.

use nve_backend_web::WebBackend;
use nve_components::tables::{Accessibility, AriaCurrent, AriaRole, AriaTriState};
use nve_engine::StoreBackend;
use nve_store::{ChangeSet, NodeId, NodeStore};

fn open_tag(html: &str, id: NodeId) -> String {
    let needle = format!("data-nve-id=\"{}\"", id.raw());
    let tag = html.split('<').find(|seg| seg.contains(&needle)).and_then(|seg| seg.split('>').next());
    assert!(tag.is_some(), "missing element for {needle}: {html}");
    tag.unwrap_or_default().to_owned()
}

#[test]
fn ssr_emits_every_set_aria_state_and_omits_unset_ones() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (checkbox, tab, toggle, link, plain) = {
        let mut tx = store.tx();
        let ids: Vec<NodeId> = (0..5).map(|_| tx.create()).collect();
        tx.set_children(NodeId::ROOT, &ids);
        tx.edit::<Accessibility>(ids[0]).role(AriaRole::Checkbox).checked(AriaTriState::Mixed);
        tx.edit::<Accessibility>(ids[1]).role(AriaRole::Tab).selected(AriaTriState::True).expanded(AriaTriState::False);
        tx.edit::<Accessibility>(ids[2]).role(AriaRole::Button).pressed(AriaTriState::True);
        tx.edit::<Accessibility>(ids[3]).role(AriaRole::Link).current(AriaCurrent::Page);
        tx.edit::<Accessibility>(ids[4]).role(AriaRole::Button);
        tx.commit_into(&mut changes);
        (ids[0], ids[1], ids[2], ids[3], ids[4])
    };
    let mut backend = WebBackend::new();
    backend.commit(&store, &changes).expect("commit");
    let html = backend.render_html(&store);

    assert!(open_tag(&html, checkbox).contains("aria-checked=\"mixed\""));
    let tab = open_tag(&html, tab);
    assert!(tab.contains("aria-selected=\"true\"") && tab.contains("aria-expanded=\"false\""), "{tab}");
    assert!(open_tag(&html, toggle).contains("aria-pressed=\"true\""));
    let link = open_tag(&html, link);
    assert!(link.contains("aria-current=\"page\"") && !link.contains("aria-selected"), "{link}");
    let plain = open_tag(&html, plain);
    for name in nve_components::tables::ARIA_STATE_ATTR_NAMES {
        assert!(!plain.contains(name), "unset {name} must be absent: {plain}");
    }
}

#[test]
fn aria_current_tokens_round_trip_and_reject_unknown_values() {
    for token in ["false", "true", "page", "step", "location", "date", "time"] {
        assert_eq!(AriaCurrent::parse(token).as_aria_str(), Some(token));
    }
    assert_eq!(AriaCurrent::parse("PAGE"), AriaCurrent::Page);
    assert_eq!(AriaCurrent::parse("nope"), AriaCurrent::Unset);
    assert_eq!(AriaCurrent::Unset.as_aria_str(), None);
    assert_eq!(AriaTriState::parse(" mixed "), AriaTriState::Mixed);
}
