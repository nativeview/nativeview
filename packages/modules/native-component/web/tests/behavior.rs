//! `nv.native_component` on the web: registered names realize as their Custom Element, unregistered
//! ones as a styled placeholder (SSR + registry), plus a zero-allocation guard on tag resolution.

use std::hint::black_box;

use nativeview_backend_web::{WebTableRegistry, WebTableSystem};
use nativeview_native_component::{NativeComponent, NativeComponentProps};
use nativeview_native_component_web::{placeholder_css, NativeComponentWebSystem};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

fn store_with(names: &[&str]) -> (NodeStore, Vec<NodeId>) {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let nodes: Vec<NodeId> = names
        .iter()
        .map(|name| {
            let node = tx.create();
            tx.edit::<NativeComponent>(node).component(name).props(Some(&NativeComponentProps(vec![1, 2, 3].into())));
            node
        })
        .collect();
    tx.set_children(NodeId::ROOT, &nodes);
    tx.commit_into(&mut ChangeSet::default());
    (store, nodes)
}

#[test]
fn registered_names_realize_as_their_custom_element_and_others_as_placeholders() {
    let long = "x".repeat(257);
    let (store, nodes) = store_with(&["Switch", "Missing<b>", &long]);
    let system = NativeComponentWebSystem::new().with_element("Switch", "rn-switch");

    assert_eq!(system.tag_name(&store, nodes[0]), Some("rn-switch"));
    let mut attrs = String::new();
    system.write_ssr_attrs(&store, nodes[0], None, &mut attrs);
    assert_eq!(attrs, " data-nv-component=\"Switch\"");
    let mut inner = String::new();
    assert!(!system.write_ssr_inner(&store, nodes[0], None, &mut inner), "registered elements render their own content");
    let mut css = String::new();
    system.write_inline_css(&store, nodes[0], &mut css);
    assert!(css.is_empty());

    for &node in &nodes[1..] {
        assert_eq!(system.tag_name(&store, node), Some("div"));
        let mut attrs = String::new();
        system.write_ssr_attrs(&store, node, None, &mut attrs);
        assert!(attrs.ends_with(" data-nv-unregistered=\"\""), "{attrs}");
        let mut css = String::new();
        system.write_inline_css(&store, node, &mut css);
        assert_eq!(css, placeholder_css());
    }
    let mut inner = String::new();
    assert!(system.write_ssr_inner(&store, nodes[1], None, &mut inner));
    assert_eq!(inner, "Unregistered native component: Missing&lt;b&gt;", "label is escaped");
    let css = placeholder_css();
    assert!(css.contains("rgba(217,70,239,0.149)") && css.contains("dashed rgba(162,28,175,1.000)"));
    assert!(css.contains("align-items:center;justify-content:center;text-align:center;"));
    assert!(css.contains("color:light-dark(#86198f,#f0abfc);"));
}

#[test]
#[should_panic(expected = "not a valid Custom Element name")]
fn registering_an_invalid_custom_element_tag_panics() {
    let _ = NativeComponentWebSystem::new().with_element("Switch", "div");
}

#[test]
fn register_installs_the_system_and_tag_resolution_is_zero_alloc() {
    let mut registry = WebTableRegistry::new();
    nativeview_native_component_web::register(&mut registry, NativeComponentWebSystem::new().with_element("Switch", "rn-switch"));
    assert!(registry.contains(NativeComponent::slot()), "registered");
    assert_eq!(registry.order_slots(), &[NativeComponent::slot()]);

    let (store, nodes) = store_with(&["Switch"]);
    let (found, allocs) = count_allocs(|| {
        (0..64).all(|_| registry.resolve_tag(&store, black_box(nodes[0])) == ("rn-switch", None))
    });
    assert!(found);
    assert_eq!(allocs, 0, "registered tag resolution must make 0 heap allocations");
}

#[test]
fn intrinsic_elements_coexist_with_application_elements() {
    let (store, nodes) = store_with(&["nv-test-widget", "AppButton", "custom-widget", "nv-bad name", "nv-"]);
    let mut registry = WebTableRegistry::new();
    let system = NativeComponentWebSystem::new().with_element("AppButton", "app-button");
    nativeview_native_component_web::register(&mut registry, system);
    nativeview_native_component_web::ensure_registered(&mut registry);
    let tags = ["nv-test-widget", "app-button", "div", "div", "div"];
    for (node, expected) in nodes.into_iter().zip(tags) {
        assert_eq!(registry.resolve_tag(&store, node).0, expected);
    }
}
