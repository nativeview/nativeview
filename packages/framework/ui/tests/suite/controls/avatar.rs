//! [`Avatar`] and [`AvatarGroup`]: what is drawn, what is said, and what follows a change.

use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

use nativeview_engine::semantics::query::SemanticTree;
use nativeview_reactive::LocalSignal;
use nativeview_tables::tables::{Accessibility, AriaRole};
use nativeview_ui::prelude::*;
use nativeview_ui::{Avatar, AvatarGroup};
use nativeview_view::{AnyView, Node, Text};

use crate::common::UiHarness;

fn hidden(h: &UiHarness, id: &str) -> bool {
    h.surface.store().try_row::<Accessibility>(h.find(id)).is_some_and(|a| a.hidden())
}

fn role(h: &UiHarness, id: &str) -> Option<AriaRole> {
    h.surface.store().try_row::<Accessibility>(h.find(id)).and_then(|a| a.role())
}

fn said(h: &UiHarness, id: &str) -> String {
    SemanticTree::new(h.surface.store()).accessible_name(h.find(id)).to_string()
}

fn names(list: &[&'static str]) -> Vec<Cow<'static, str>> {
    list.iter().map(|name| Cow::Borrowed(*name)).collect()
}

#[test]
fn an_avatar_shows_initials_and_says_the_name() {
    let h = UiHarness::new(|| Avatar::builder().name("Ada Lovelace").size(40.0).test_id("ada").build());
    assert_eq!(h.text_of("ada"), "AL");
    assert_eq!(h.accessible_text_of("ada"), "", "the letters are not spelled out");
    assert_eq!(said(&h, "ada"), "Ada Lovelace");
    assert_eq!(role(&h, "ada"), Some(AriaRole::Image));
    assert_eq!(h.border_radius(h.find("ada")), 20.0);
}

#[test]
fn a_decorative_avatar_says_nothing() {
    let h = UiHarness::new(|| Avatar::builder().name("Ada Lovelace").decorative(true).test_id("ada").build());
    assert_eq!(h.text_of("ada"), "AL");
    assert!(hidden(&h, "ada"));
    assert_ne!(role(&h, "ada"), Some(AriaRole::Image));
}

#[test]
fn a_label_replaces_the_name() {
    let h = UiHarness::new(|| {
        Avatar::builder().name("Ada Lovelace").accessibility_label("Ada, online").test_id("ada").build()
    });
    assert_eq!(said(&h, "ada"), "Ada, online");
}

#[test]
fn initials_and_label_follow_the_name() {
    let slot: Rc<Cell<Option<LocalSignal<&'static str>>>> = Rc::default();
    let out = Rc::clone(&slot);
    let mut h = UiHarness::new(move || {
        let name = LocalSignal::new("Ada Lovelace");
        out.set(Some(name));
        Avatar::builder().name(move || name.get()).test_id("who").build()
    });
    let node = h.find("who");
    let name = slot.get().expect("the view ran");
    h.surface.in_root_scope(|| name.set("Alan Turing"));
    h.render();
    assert_eq!((h.text_of("who"), said(&h, "who")), ("AT".to_owned(), "Alan Turing".to_owned()));
    assert_eq!(h.find("who"), node, "the node stays");
}

#[test]
fn a_picture_lies_over_the_initials() {
    let h = UiHarness::new(|| {
        Avatar::builder()
            .name("Ada Lovelace")
            .picture(AnyView::new(Node::new().test_id("picture").child(Text("picture"))))
            .test_id("ada")
            .build()
    });
    assert!(h.text_of("ada").starts_with("AL"), "the initials stay beneath, for a picture that does not load");
    assert!(h.maybe_find("picture").is_some());
    assert_eq!(h.accessible_text_of("ada"), "");
    assert_eq!(said(&h, "ada"), "Ada Lovelace");
}

#[test]
fn a_group_is_one_name_with_everybody_in_it() {
    let h = UiHarness::new(|| {
        AvatarGroup::builder()
            .names(names(&["Ada Lovelace", "Alan Turing", "Grace Hopper"]))
            .max(2)
            .test_id("here")
            .build()
    });
    assert_eq!(h.text_of("here").split_whitespace().collect::<String>(), "AL+2");
    assert_eq!(h.accessible_text_of("here"), "");
    assert_eq!(said(&h, "here"), "Ada Lovelace, Alan Turing, Grace Hopper", "also those without a circle");
}

#[test]
fn a_group_follows_who_comes_and_goes() {
    let slot: Rc<Cell<Option<LocalSignal<Vec<Cow<'static, str>>>>>> = Rc::default();
    let out = Rc::clone(&slot);
    let mut h = UiHarness::new(move || {
        let here = LocalSignal::new(Vec::new());
        out.set(Some(here));
        AvatarGroup::builder().names(move || here.get()).test_id("here").build()
    });
    assert!(h.maybe_find("here").is_none(), "nobody, no group");
    let here = slot.get().expect("the view ran");

    h.surface.in_root_scope(|| here.set(names(&["Ada Lovelace"])));
    h.render();
    assert_eq!((h.text_of("here"), said(&h, "here")), ("AL".to_owned(), "Ada Lovelace".to_owned()));

    h.surface.in_root_scope(|| here.set(Vec::new()));
    h.render();
    assert!(h.maybe_find("here").is_none());
}
