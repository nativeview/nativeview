//! Interactive, semantic, and ancestor-group pseudo-state style builders on [`TypedStyle`].
//!
//! All state rules share one `Option<Arc<Vec<PendingStateRule>>>` updated copy-on-write via
//! `Arc::make_mut` so builder chains avoid extra `Arc` allocations and reactive clones stay
//! zero-alloc.

use crate::origins;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::StylePatchExt;
use nativeview_tables::rules::{NodeSelectors, RulePredicate};

use crate::pending_patch::{PendingRule, PendingStylePatch};
use crate::TypedStyle;

macro_rules! state_rule_builders {
    ($(
        $(#[$doc:meta])*
        $name:ident, $with_name:ident => $state:expr;
    )+) => {
        #[origins(writes)]
        impl TypedStyle {
            $(
                $(#[$doc])*
                #[inline]
                pub fn $name(self, patch: impl Into<PendingStylePatch>) -> Self {
                    self.on_state($state, patch)
                }

                #[doc = concat!("Fluent closure builder counterpart to [`Self::", stringify!($name), "`].")]
                #[inline]
                pub fn $with_name(
                    self,
                    build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
                ) -> Self {
                    self.on_state_with($state, build)
                }
            )+
        }
    };
}

fn upsert_style_data_attr(
    attrs: &mut Vec<nativeview_tables::rules::AttrMatch>,
    next: nativeview_tables::rules::AttrMatch,
) {
    if let Some(slot) = attrs.iter_mut().find(|a| a.key.as_ref() == next.key.as_ref()) {
        *slot = next;
    } else {
        attrs.push(next);
    }
}

fn set_named_selector_role(
    style: &mut TypedStyle,
    name: std::sync::Arc<str>,
    is_group: bool,
) {
    let extra = style.extra_mut();
    if is_group {
        extra.is_group = Some(true);
    } else {
        extra.is_peer = Some(true);
    }
    if nativeview_tables::rules::is_valid_selector_ident(&name) {
        nativeview_tables::usage::SELECTOR_META.mark();
        let meta = extra
            .selector_meta
            .get_or_insert_with(|| std::sync::Arc::new(NodeSelectors::new()));
        let target = std::sync::Arc::make_mut(meta);
        if is_group {
            target.group_name = Some(name);
        } else {
            target.peer_name = Some(name);
        }
    }
}

#[origins(writes)]
impl TypedStyle {
    /// Marks this node as a `group` ancestor for descendant `group-*` state rules (`.group`).
    pub fn group(mut self) -> Self {
        self.extra_mut().is_group = Some(true);
        self
    }

    /// Explicitly sets whether this node acts as a `group` ancestor (`Interaction::is_group`).
    pub fn is_group(mut self, group: bool) -> Self {
        self.extra_mut().is_group = Some(group);
        self
    }

    /// Marks this node as a `peer` preceding sibling for sibling `peer-*` state rules (`.peer`).
    pub fn peer(mut self) -> Self {
        self.extra_mut().is_peer = Some(true);
        self
    }

    /// Explicitly sets whether this node acts as a `peer` sibling (`Interaction::is_peer`).
    pub fn is_peer(mut self, peer: bool) -> Self {
        self.extra_mut().is_peer = Some(peer);
        self
    }

    /// Marks this node as a named group ancestor (`group/<name>`) alongside `.group`.
    pub fn group_named(mut self, name: impl Into<std::sync::Arc<str>>) -> Self {
        set_named_selector_role(&mut self, name.into(), true);
        self
    }

    /// Marks this node as a named peer sibling (`peer/<name>`) alongside `.peer`.
    pub fn peer_named(mut self, name: impl Into<std::sync::Arc<str>>) -> Self {
        set_named_selector_role(&mut self, name.into(), false);
        self
    }

    /// Attaches a custom boolean `data-<key>` attribute for `data-[<key>]:` rules (upserting by key).
    pub fn data_flag(mut self, key: impl Into<std::sync::Arc<str>>) -> Self {
        let key: std::sync::Arc<str> = key.into();
        if !nativeview_tables::rules::is_valid_data_attr_key(&key) {
            return self;
        }
        nativeview_tables::usage::SELECTOR_META.mark();
        let extra = self.extra_mut();
        let meta = extra
            .selector_meta
            .get_or_insert_with(|| std::sync::Arc::new(NodeSelectors::new()));
        upsert_style_data_attr(
            &mut std::sync::Arc::make_mut(meta).data_attrs,
            nativeview_tables::rules::AttrMatch::exists(key),
        );
        self
    }

    /// Attaches a custom `data-<key>="<value>"` attribute for `data-[<key>=<value>]:` rules
    /// (upserting by key to match DOM `setAttribute` overwrite semantics).
    pub fn data_attr(
        mut self,
        key: impl Into<std::sync::Arc<str>>,
        value: impl Into<std::sync::Arc<str>>,
    ) -> Self {
        let key: std::sync::Arc<str> = key.into();
        let value: std::sync::Arc<str> = value.into();
        if !nativeview_tables::rules::is_valid_data_attr_key(&key)
            || !nativeview_tables::rules::is_valid_data_attr_val(&value)
        {
            return self;
        }
        nativeview_tables::usage::SELECTOR_META.mark();
        let extra = self.extra_mut();
        let meta = extra
            .selector_meta
            .get_or_insert_with(|| std::sync::Arc::new(NodeSelectors::new()));
        upsert_style_data_attr(
            &mut std::sync::Arc::make_mut(meta).data_attrs,
            nativeview_tables::rules::AttrMatch::equals(key, value),
        );
        self
    }

    /// Attaches a unified conditional style rule guarded by `predicate`, coalescing into any
    /// existing rule with the exact same predicate (last-writer-wins per property).
    pub fn when(
        mut self,
        predicate: RulePredicate,
        patch: impl Into<PendingStylePatch>,
    ) -> Self {
        let is_rtl = matches!(
            self.direction_value(),
            Some(nativeview_tables::layout_ext::LayoutDirection::Rtl)
        );
        self.enable_rules_hook();
        let rules = self
            .extra_mut()
            .style_rules
            .get_or_insert_with(|| std::sync::Arc::new(Vec::new()));
        crate::pending_patch::push_coalesced_rule(
            std::sync::Arc::make_mut(rules),
            PendingRule::new(predicate, patch.into()),
            is_rtl,
        );
        self
    }

    /// Fluent closure builder counterpart to [`Self::when`].
    #[inline]
    pub fn when_with(
        self,
        predicate: RulePredicate,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.when(predicate, build(PendingStylePatch::new()))
    }

    /// Attaches a `@media print` style patch (`print:*`).
    #[inline]
    pub fn print(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.at(MediaQuery::print(), patch)
    }

    /// Fluent closure builder counterpart to [`Self::print`].
    #[inline]
    pub fn print_with(
        self,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.at_with(MediaQuery::print(), build)
    }

    /// Attaches a `@media not print` style patch (`not-print:*`).
    #[inline]
    pub fn not_print(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.at(MediaQuery::not_print(), patch)
    }

    /// Fluent closure builder counterpart to [`Self::not_print`].
    #[inline]
    pub fn not_print_with(
        self,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.at_with(MediaQuery::not_print(), build)
    }

    /// Attaches a style patch activated while interaction `state` holds.
    pub fn on_state(
        self,
        state: InteractionState,
        patch: impl Into<PendingStylePatch>,
    ) -> Self {
        self.when(RulePredicate::state(state), patch)
    }

    /// Fluent builder variant of [`Self::on_state`].
    #[inline]
    pub fn on_state_with(
        self,
        state: InteractionState,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_state(state, build(PendingStylePatch::new()))
    }

    /// Alias for [`Self::on_drag_over`].
    #[inline]
    pub fn drag_over(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.on_drag_over(patch)
    }

    /// Alias for [`Self::on_drag_over_with`].
    #[inline]
    pub fn drag_over_with(
        self,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_drag_over_with(build)
    }
}

state_rule_builders! {
    /// Attaches a `:hover` state patch.
    on_hover, on_hover_with => InteractionState::HOVER;
    /// Attaches an `:active` state patch.
    on_active, on_active_with => InteractionState::ACTIVE;
    /// Attaches a `:focus` state patch.
    on_focus, on_focus_with => InteractionState::FOCUS;
    /// Attaches a `:focus-visible` state patch.
    on_focus_visible, on_focus_visible_with => InteractionState::FOCUS_VISIBLE;
    /// Attaches a `:focus-within` state patch (active while self or any descendant holds focus).
    on_focus_within, on_focus_within_with => InteractionState::FOCUS_WITHIN;
    /// Attaches a `:disabled` state patch.
    on_disabled, on_disabled_with => InteractionState::DISABLED;
    /// Attaches a `:drag-over` drop-target state patch.
    on_drag_over, on_drag_over_with => InteractionState::DRAG_OVER;

    /// Attaches a `checked:` semantic state patch (`aria-checked="true"`).
    on_checked, on_checked_with => InteractionState::CHECKED;
    /// Attaches an `indeterminate:` semantic state patch (`aria-checked="mixed"`).
    on_indeterminate, on_indeterminate_with => InteractionState::INDETERMINATE;
    /// Attaches a `selected:` semantic state patch (`aria-selected="true"`).
    on_selected, on_selected_with => InteractionState::SELECTED;
    /// Attaches an `open:` semantic state patch (`aria-expanded="true"`).
    on_open, on_open_with => InteractionState::OPEN;
    /// Attaches an `invalid:` semantic state patch (`aria-invalid="true"`).
    on_invalid, on_invalid_with => InteractionState::INVALID;
    /// Attaches a `read-only:` semantic state patch (`aria-readonly="true"`).
    on_read_only, on_read_only_with => InteractionState::READ_ONLY;

    /// Attaches a `group-hover:` ancestor state patch.
    on_group_hover, on_group_hover_with => InteractionState::GROUP_HOVER;
    /// Attaches a `group-focus:` ancestor state patch.
    on_group_focus, on_group_focus_with => InteractionState::GROUP_FOCUS;
    /// Attaches a `group-focus-visible:` ancestor state patch.
    on_group_focus_visible, on_group_focus_visible_with => InteractionState::GROUP_FOCUS_VISIBLE;
    /// Attaches a `group-focus-within:` ancestor state patch.
    on_group_focus_within, on_group_focus_within_with => InteractionState::GROUP_FOCUS_WITHIN;
    /// Attaches a `group-active:` ancestor state patch.
    on_group_active, on_group_active_with => InteractionState::GROUP_ACTIVE;
    /// Attaches a `group-open:` ancestor state patch.
    on_group_open, on_group_open_with => InteractionState::GROUP_OPEN;
    /// Attaches a `group-disabled:` ancestor state patch.
    on_group_disabled, on_group_disabled_with => InteractionState::GROUP_DISABLED;
}

#[origins(writes)]
impl TypedStyle {
    /// Grows the pointer hit area by `px` logical px on every side without changing layout or
    /// paint (React Native `hitSlop`). Values clamp to `0..=255`; see [`HitOutset`] for how the
    /// grown area resolves against neighbours.
    #[inline]
    pub fn hit_outset(self, px: f32) -> Self {
        self.hit_outset_edges(nativeview_tables::HitOutset::all(px))
    }

    /// Grows the pointer hit area by `px` on the left and right, keeping top and bottom.
    #[inline]
    pub fn hit_outset_x(mut self, px: f32) -> Self {
        let outset = self.extra_mut().hit_outset.get_or_insert_default();
        outset.left = nativeview_tables::HitOutset::clamp_px(px);
        outset.right = outset.left;
        self
    }

    /// Grows the pointer hit area by `px` on the top and bottom, keeping left and right.
    #[inline]
    pub fn hit_outset_y(mut self, px: f32) -> Self {
        let outset = self.extra_mut().hit_outset.get_or_insert_default();
        outset.top = nativeview_tables::HitOutset::clamp_px(px);
        outset.bottom = outset.top;
        self
    }

    /// Grows the pointer hit area per physical side.
    pub fn hit_outset_edges(mut self, outset: nativeview_tables::HitOutset) -> Self {
        self.extra_mut().hit_outset = Some(outset);
        self
    }

    /// Sets `pointer-events` hit-testing mode.
    #[inline]
    pub fn pointer_events(mut self, mode: nativeview_tables::tables::PointerEvents) -> Self {
        self.pointer_events = Some(mode);
        self
    }

    /// Draws nothing around this element while it has the focus. A page, a dialog or a menu takes the focus
    /// for what is inside, and a ring around all of that says nothing. A control needs its ring: people who
    /// use a keyboard see by it where they are.
    pub fn focus_mark_none(mut self) -> Self {
        thread_local! {
            /// One for all: a panel builds its style again in every frame in which it moves.
            static RULES: std::sync::Arc<Vec<PendingRule>> = std::sync::Arc::new(vec![PendingRule::new(
                RulePredicate::state(InteractionState::FOCUS_VISIBLE),
                PendingStylePatch::new().outline_width(0.0),
            )]);
        }
        if !self.style_rules().is_empty() {
            return self.on_focus_visible_with(|patch| patch.outline_width(0.0));
        }
        self.enable_rules_hook();
        self.extra_mut().style_rules = Some(RULES.with(std::sync::Arc::clone));
        self
    }

    /// Shorthand for `pointer_events(PointerEvents::None)`.
    #[inline]
    pub fn pointer_events_none(self) -> Self {
        self.pointer_events(nativeview_tables::tables::PointerEvents::None)
    }
}

/// Parses a CSS `flex-direction` keyword into [`FlexDirection`] (defaults to `Column`).
#[inline]
pub fn parse_flex_direction(value: &str) -> nativeview_abi::FlexDirection {
    use nativeview_abi::FlexDirection;
    match value.trim() {
        "row" => FlexDirection::Row,
        "column-reverse" | "columnReverse" => FlexDirection::ColumnReverse,
        "row-reverse" | "rowReverse" => FlexDirection::RowReverse,
        _ => FlexDirection::Column,
    }
}

/// Parses a CSS `justify-content` keyword into [`FlexJustify`] (defaults to `FlexStart`).
#[inline]
pub fn parse_flex_justify(value: &str) -> nativeview_abi::FlexJustify {
    use nativeview_abi::FlexJustify;
    match value.trim() {
        "center" => FlexJustify::Center,
        "flex-end" | "end" => FlexJustify::FlexEnd,
        "space-between" | "spaceBetween" => FlexJustify::SpaceBetween,
        "space-around" | "spaceAround" => FlexJustify::SpaceAround,
        "space-evenly" | "spaceEvenly" => FlexJustify::SpaceEvenly,
        _ => FlexJustify::FlexStart,
    }
}

    /// Parses a CSS `align-items` keyword into [`FlexAlign`] (defaults to `Stretch`).
#[inline]
pub fn parse_flex_align(value: &str) -> nativeview_abi::FlexAlign {
    use nativeview_abi::FlexAlign;
    match value.trim() {
        "flex-start" | "start" => FlexAlign::FlexStart,
        "center" => FlexAlign::Center,
        "flex-end" | "end" => FlexAlign::FlexEnd,
        "baseline" => FlexAlign::Baseline,
        _ => FlexAlign::Stretch,
    }
}

#[origins(writes)]
impl TypedStyle {
    /// Sets the pointer `cursor` shape.
    #[inline]
    pub fn cursor(mut self, cursor: nativeview_tables::interaction::CursorKind) -> Self {
        self.cursor = Some(cursor);
        self
    }

    /// Sets the automatic pointer-capture mode.
    pub fn capture_mode(mut self, mode: nativeview_tables::PointerCaptureMode) -> Self {
        if mode != nativeview_tables::PointerCaptureMode::None {
            nativeview_tables::usage::POINTER_EVENTS.mark();
        }
        self.extra_mut().capture_mode = Some(mode);
        self
    }

    /// Shorthand for `capture_mode(PointerCaptureMode::OnPrimaryDown)`.
    #[inline]
    pub fn capture_on_primary_down(self) -> Self {
        self.capture_mode(nativeview_tables::PointerCaptureMode::OnPrimaryDown)
    }

    /// CSS `touch-action`: the touch / pen gestures the core may take over from a contact that
    /// starts here (`TouchAction::NONE`: the app handles them all).
    pub fn touch_action(mut self, action: nativeview_tables::TouchAction) -> Self {
        self.extra_mut().touch_action = Some(action);
        self
    }
}

#[cfg(test)]
mod data_attr_tests {
    use crate::TypedStyle;

    #[test]
    fn data_attr_builders_and_merge_deduplicate_by_key_and_ignore_invalid() {
        let a = TypedStyle::new()
            .data_attr("state", "closed")
            .data_attr("state", "open")
            .data_attr("nv-internal", "bad")
            .data_flag("active");
        let b = TypedStyle::new()
            .data_attr("active", "yes")
            .data_attr("role", "item");
        let merged = a.merged(&b);
        let meta = merged.selector_meta().expect("selector_meta");
        assert_eq!(meta.data_attrs.len(), 3);
        assert_eq!(meta.data_attrs[0].key.as_ref(), "state");
        assert_eq!(meta.data_attrs[0].value.as_deref(), Some("open"));
        assert_eq!(meta.data_attrs[1].key.as_ref(), "active");
        assert_eq!(meta.data_attrs[1].value.as_deref(), Some("yes"));
        assert_eq!(meta.data_attrs[2].key.as_ref(), "role");
        assert_eq!(meta.data_attrs[2].value.as_deref(), Some("item"));
    }
}
