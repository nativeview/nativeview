//! Unstyled compound TagInput primitive (`tag_input::{Root, TagList, Tag, TagRemove, TagInputState}`).

use nativeview_reactive::{provide_context, try_use_context, untrack, Callback, CopyProp, LocalSignal};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, View,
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
}

#[derive(Clone)]
struct TagInputContext {
    state: LocalSignal<TagInputState>,
    disabled: CopyProp<bool>,
    on_change: Option<Callback<Vec<String>>>,
}

impl TagInputContext {
    fn notify(&self) {
        if let Some(cb) = self.on_change {
            let next = untrack(|| self.state.with(|s| s.tags().to_vec()));
            let _ = cb.try_call(next);
        }
    }
}

/// Root provider managing multi-tag state.
#[component]
pub fn Root(
    #[prop(default)] default_value: Vec<String>,
    #[prop(default = false)] allow_duplicates: bool,
    #[prop(default)] max_tags: Option<usize>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<Vec<String>>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    provide_context(TagInputContext {
        state: LocalSignal::new(TagInputState::new(default_value, allow_duplicates, max_tags)),
        disabled: disabled.into_copy(),
        on_change: on_value_change,
    });
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("tag-input-root")
        .aria(AriaProps::new().role(AriaRole::Group))
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Remove button for the tag at `index`.
#[component]
pub fn TagRemove(
    index: usize,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<TagInputContext>();
    let disabled = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.disabled.get())
    }));
    let on_press = ctx.map(|c| {
        Callback::new(move |()| {
            if c.state.with_mut(|s| s.remove(index)) {
                c.notify();
            }
        })
    });
    let mut b = Pressable::builder()
        .disabled(disabled)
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
}
