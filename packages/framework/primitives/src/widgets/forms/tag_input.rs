//! Unstyled compound TagInput primitive (`tag_input::{Root, Input, TagList, Tag, TagRemove,
//! TagInputContext, TagInputState, use_tag_input}`).
//!
//! Backs tag entry with native `nv.text_input` handling `Enter` / comma commits and
//! `Backspace`-on-empty tag removal.

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{
    provide_context, try_use_context, untrack, Callback, CopyProp, LocalSignal,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, Interaction};
use nativeview_text_input::{TextInput as TextInputTable, TextInputEvent, TextInputValue};
use nativeview_view::{
    component, table_effect, table_value, AnyModifier, AnyView, AriaProps, LeafNode, ModifierList,
    Node, OptProp, OptTextProp, Prop, View,
};

use crate::pressable::Pressable;

/// Pure multi-tag state with duplicate filtering and optional `max_tags`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TagInputState {
    tags: Vec<String>,
    allow_duplicates: bool,
    max_tags: Option<usize>,
}

impl TagInputState {
    /// Creates a new [`TagInputState`].
    #[must_use]
    pub fn new(initial: Vec<String>, allow_duplicates: bool, max_tags: Option<usize>) -> Self {
        Self {
            tags: initial,
            allow_duplicates,
            max_tags,
        }
    }

    /// Current tags slice.
    #[inline]
    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    /// Adds a trimmed tag; returns `true` if inserted.
    pub fn add(&mut self, raw: &str) -> bool {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return false;
        }
        if let Some(max) = self.max_tags
            && self.tags.len() >= max
        {
            return false;
        }
        if !self.allow_duplicates
            && self.tags.iter().any(|t| t.eq_ignore_ascii_case(trimmed))
        {
            return false;
        }
        self.tags.push(trimmed.to_owned());
        true
    }

    /// Removes tag at `index`; returns `true` if removed.
    pub fn remove(&mut self, index: usize) -> bool {
        if index < self.tags.len() {
            self.tags.remove(index);
            true
        } else {
            false
        }
    }

    /// Removes the last tag (for `Backspace` on empty input).
    pub fn pop(&mut self) -> bool {
        self.tags.pop().is_some()
    }

    /// Removes all tags; returns `true` if any were removed.
    pub fn clear(&mut self) -> bool {
        if self.tags.is_empty() {
            false
        } else {
            self.tags.clear();
            true
        }
    }
}

/// Reactive state and mutation handle exposed by [`use_tag_input`].
#[derive(Clone, Copy)]
pub struct TagInputContext {
    state: LocalSignal<TagInputState>,
    draft: LocalSignal<String>,
    draft_gen: LocalSignal<u32>,
    disabled: CopyProp<bool>,
    on_change: Option<Callback<Vec<String>>>,
}

impl TagInputContext {
    /// Returns the current list of tags (subscribing reactively).
    #[must_use]
    pub fn tags(&self) -> Vec<String> {
        self.state.with(|s| s.tags().to_vec())
    }

    /// Returns the current text draft inside [`Input`] (subscribing reactively).
    #[must_use]
    pub fn draft(&self) -> String {
        self.draft.get()
    }

    /// Returns `true` when the enclosing tag input is disabled.
    #[inline]
    pub fn is_disabled(&self) -> bool {
        self.disabled.get()
    }

    /// Attempts to add a trimmed tag, notifying `on_value_change` on insertion.
    pub fn add(&self, raw: &str) -> bool {
        if untrack(|| self.disabled.get()) {
            return false;
        }
        let added = self.state.with_mut(|s| s.add(raw));
        if added {
            self.notify();
        }
        added
    }

    /// Removes the tag at `index`, notifying `on_value_change` if removed.
    pub fn remove(&self, index: usize) -> bool {
        if untrack(|| self.disabled.get()) {
            return false;
        }
        let removed = self.state.with_mut(|s| s.remove(index));
        if removed {
            self.notify();
        }
        removed
    }

    /// Removes the last tag, notifying `on_value_change` if removed.
    pub fn pop(&self) -> bool {
        if untrack(|| self.disabled.get()) {
            return false;
        }
        let popped = self.state.with_mut(TagInputState::pop);
        if popped {
            self.notify();
        }
        popped
    }

    /// Clears all tags, notifying `on_value_change` if any were removed.
    pub fn clear(&self) {
        if untrack(|| self.disabled.get()) {
            return;
        }
        if self.state.with_mut(TagInputState::clear) {
            self.notify();
        }
    }

    /// Commits the current text draft as a tag and clears the input on success.
    pub fn commit_draft(&self) -> bool {
        if untrack(|| self.disabled.get()) {
            return false;
        }
        let raw = untrack(|| self.draft.get());
        let added = self.state.with_mut(|s| s.add(&raw));
        if added {
            self.draft.set(String::new());
            self.bump_draft_gen();
            self.notify();
        }
        added
    }

    fn bump_draft_gen(&self) {
        let next = untrack(|| self.draft_gen.get()).wrapping_add(1);
        self.draft_gen.set(next);
    }

    fn notify(&self) {
        if let Some(cb) = self.on_change {
            let next = untrack(|| self.state.with(|s| s.tags().to_vec()));
            let _ = cb.try_call(next);
        }
    }
}

#[derive(Clone, Copy)]
struct TagItemContext {
    index: usize,
}

/// Returns the enclosing [`TagInputContext`], if mounted inside a [`Root`].
#[inline]
pub fn use_tag_input() -> Option<TagInputContext> {
    try_use_context::<TagInputContext>()
}

/// Root provider managing multi-tag state and input draft coordination.
#[component]
pub fn Root(
    #[prop(default)] default_value: Vec<String>,
    #[prop(default = false)] allow_duplicates: bool,
    #[prop(default)] max_tags: Option<usize>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<Vec<String>>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    provide_context(TagInputContext {
        state: LocalSignal::new(TagInputState::new(default_value, allow_duplicates, max_tags)),
        draft: LocalSignal::new(String::new()),
        draft_gen: LocalSignal::new(0),
        disabled: disabled.into_copy(),
        on_change: on_value_change,
    });
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("tag-input-root")
        .aria(AriaProps::new().role(AriaRole::Group).label(accessibility_label))
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Native text input (`nv.text_input`) for entering tags: commits on `Enter` or comma (when
/// `commit_on_comma` is `true`) and pops the last tag on `Backspace` when the draft is empty.
#[component]
pub fn Input(
    #[prop(default = true)] commit_on_comma: bool,
    #[prop(default)] placeholder: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let ctx = use_tag_input();
    let placeholder_copy = placeholder.into_copy();
    let nv_copy = nv_style.into_copy();

    let row_prop = Prop::Derived(Box::new(move || {
        let mut row = TextInputValue::default();
        if let Some(c) = ctx {
            row.value = c.draft.get();
            row.value_gen = c.draft_gen.get();
            row.read_only = c.disabled.get();
        }
        if let Some(ph) = placeholder_copy.get() {
            row.placeholder = ph.into_owned();
        }
        row
    }));

    let mut mods = ModifierList::new();
    let dis_prop = Prop::Derived(Box::new(move || ctx.is_some_and(|c| c.disabled.get())));
    mods.push(AnyModifier::new(table_effect(
        dis_prop,
        move |tx, node, d: &bool| {
            tx.edit::<Interaction>(node)
                .focusable(!*d)
                .disabled(*d)
                .captures_text_keys(true);
        },
    )));
    mods.push(table_value::<TextInputValue, _>(row_prop));
    mods.extend_list(with);

    let mut leaf = LeafNode::new()
        .test_id(test_id)
        .data_slot("tag-input-input")
        .aria(AriaProps::new().role(AriaRole::TextBox).label(accessibility_label))
        .class(class)
        .with(mods);

    if let Some(c) = ctx {
        leaf = leaf
            .on_event::<TextInputTable>(TextInputEvent::Change, move |cx| {
                if untrack(|| c.disabled.get()) {
                    return;
                }
                let text = cx.event().text();
                if commit_on_comma && text.contains(',') {
                    let mut parts = text.split(',').peekable();
                    let mut inserted_any = false;
                    let mut remainder = String::new();
                    while let Some(part) = parts.next() {
                        if parts.peek().is_some() {
                            if c.state.with_mut(|s| s.add(part)) {
                                inserted_any = true;
                            }
                        } else {
                            remainder.push_str(part);
                        }
                    }
                    c.draft.set(remainder);
                    c.bump_draft_gen();
                    if inserted_any {
                        c.notify();
                    }
                } else {
                    c.draft.set(text.to_owned());
                }
            })
            .on_event::<TextInputTable>(TextInputEvent::Submit, move |cx| {
                if untrack(|| c.disabled.get()) {
                    return;
                }
                let raw = cx.event().text();
                if !raw.is_empty() {
                    c.draft.set(raw.to_owned());
                }
                let _ = c.commit_draft();
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if untrack(|| c.disabled.get()) {
                    return;
                }
                match cx.event().key() {
                    "Enter" => {
                        cx.stop_propagation();
                        let _ = c.commit_draft();
                    }
                    "," if commit_on_comma => {
                        cx.stop_propagation();
                        let _ = c.commit_draft();
                    }
                    "Backspace" if untrack(|| c.draft.with(String::is_empty)) => {
                        cx.stop_propagation();
                        let _ = c.pop();
                    }
                    _ => {}
                }
            });
    }

    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        leaf = leaf.style(move || nv_copy.get().unwrap_or_default());
    }
    leaf
}

/// Container hosting the list of active [`Tag`] items (`role="list"`, `data-slot="tag-input-list"`).
#[component]
pub fn TagList(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("tag-input-list")
        .aria(AriaProps::new().role(AriaRole::List).label(accessibility_label))
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Individual tag item container at `index` inside [`TagList`] (`role="listitem"`,
/// `data-slot="tag-input-tag"`).
#[component]
pub fn Tag(
    index: usize,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    provide_context(TagItemContext { index });
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("tag-input-tag")
        .aria(AriaProps::new().role(AriaRole::ListItem))
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Remove button for a tag; uses explicit `index` or inherits it from the enclosing [`Tag`].
#[component]
pub fn TagRemove(
    #[prop(optional, strip_option)] index: Option<usize>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = use_tag_input();
    let resolved_index = index.or_else(|| try_use_context::<TagItemContext>().map(|t| t.index));
    let disabled = Prop::Derived(Box::new(move || ctx.is_some_and(|c| c.disabled.get())));
    let on_press = ctx.zip(resolved_index).map(|(c, idx)| {
        Callback::new(move |()| {
            let _ = c.remove(idx);
        })
    });
    let mut b = Pressable::builder()
        .disabled(disabled)
        .test_id(test_id)
        .data_slot("tag-input-remove")
        .accessibility_label(accessibility_label)
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children);
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use nativeview_abi::{EventBatchBuf, FrameId, KeyEventInput, SurfaceId, TimestampUs};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_tables::TestIdExt;
    use nativeview_text_input::{TextInput as TextInputTable, TextInputEventBufExt};
    use nativeview_view::{ReactiveSurface, Text};

    use super::*;

    #[test]
    fn tag_input_dedups_and_enforces_max_tags() {
        let mut s = TagInputState::new(vec!["rust".into()], false, Some(2));
        assert!(!s.add("RUST"));
        assert!(s.add("  nativeview  "));
        assert!(!s.add("third"));
        assert_eq!(s.tags(), &["rust", "nativeview"]);
        assert!(s.pop());
        assert_eq!(s.tags(), &["rust"]);
    }

    #[test]
    fn tag_input_headless_enter_comma_backspace_and_tag_remove() {
        let history: Rc<RefCell<Vec<Vec<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let hist_cb = Rc::clone(&history);
        let ctx_slot: Rc<RefCell<Option<TagInputContext>>> = Rc::new(RefCell::new(None));
        let ctx_cap = Rc::clone(&ctx_slot);

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let h = Rc::clone(&hist_cb);
            let cap = Rc::clone(&ctx_cap);
            Root::builder()
                .test_id("ti")
                .default_value(vec!["rust".to_owned()])
                .on_value_change(move |tags| h.borrow_mut().push(tags))
                .children(AnyView::new(nativeview_view::LazyChildren(move || {
                    *cap.borrow_mut() = use_tag_input();
                    (
                        TagList::builder()
                            .test_id("ti-list")
                            .children(AnyView::new(
                                Tag::builder()
                                    .index(0)
                                    .test_id("ti-tag-0")
                                    .children(AnyView::new((
                                        Text("rust"),
                                        TagRemove::builder()
                                            .test_id("ti-rm-0")
                                            .children(AnyView::new(Text("x")))
                                            .build(),
                                    )))
                                    .build(),
                            ))
                            .build(),
                        Input::builder().test_id("ti-in").build(),
                    )
                })))
                .build()
        });

        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();

        let input_node = surface.store().get_by_test_id("ti-in").unwrap();
        let ctx = ctx_slot.borrow().expect("use_tag_input context");
        assert_eq!(surface.run_in_runtime(|| ctx.tags()), vec!["rust"]);

        // 1. Typing + Enter commits tag and clears input draft.
        let mut batch = EventBatchBuf::new();
        batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(1), "skia");
        batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(2), "Enter"));
        surface.dispatch_events(batch.as_validated());
        surface.commit_to(FrameId(2), &mut headless).unwrap();
        assert_eq!(surface.run_in_runtime(|| ctx.tags()), vec!["rust", "skia"]);
        assert_eq!(
            surface.store().try_row::<TextInputTable>(input_node).unwrap().value(),
            ""
        );

        // 2. Comma-delimited paste/typing commits segments before comma and keeps remainder.
        batch.clear();
        batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(3), "web, ios, mac");
        surface.dispatch_events(batch.as_validated());
        surface.commit_to(FrameId(3), &mut headless).unwrap();
        assert_eq!(
            surface.run_in_runtime(|| ctx.tags()),
            vec!["rust", "skia", "web", "ios"]
        );
        assert_eq!(
            surface.store().try_row::<TextInputTable>(input_node).unwrap().value(),
            " mac"
        );

        // 3. Backspace while draft is non-empty does NOT pop tags; clearing draft then Backspace pops.
        batch.clear();
        batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(4), "Backspace"));
        surface.dispatch_events(batch.as_validated());
        assert_eq!(
            surface.run_in_runtime(|| ctx.tags()),
            vec!["rust", "skia", "web", "ios"]
        );

        batch.clear();
        batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(5), "");
        batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(6), "Backspace"));
        surface.dispatch_events(batch.as_validated());
        assert_eq!(
            surface.run_in_runtime(|| ctx.tags()),
            vec!["rust", "skia", "web"]
        );

        // 4. TagRemove inside Tag(index: 0) removes index 0 without needing explicit index prop.
        let rm0 = surface.store().get_by_test_id("ti-rm-0").unwrap();
        batch.clear();
        batch.push_press(SurfaceId::ROOT, rm0, TimestampUs(7), 0.0, 0.0);
        surface.dispatch_events(batch.as_validated());
        assert_eq!(surface.run_in_runtime(|| ctx.tags()), vec!["skia", "web"]);
    }
}
