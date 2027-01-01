//! Web DOM & SSR [`WebTableSystem`] leaf adapters for `nativeview-button`:
//!
//! - [`ButtonWebSystem`] (`nv.button`): renders `<button type="..." data-nv-button-variant="..."
//!   data-nv-button-size="...">` with `--nv-button-tint` inline custom property, `disabled` (only
//!   when disabled, never on loading so keyboard focus is preserved), `aria-disabled` / `aria-busy`,
//!   `SSR_INNER` (`data-nv-html-hash`) label text sync when no visual children exist, and
//!   `@layer nv-base` default variant styles (including Safari UA `appearance:none;margin:0;`) that
//!   user `TypedStyle` rules in `@layer nv-s` cleanly override. Variant colors resolve through
//!   `light-dark()` against the inherited CSS `color-scheme` (the surface's `ColorSchemeHint`, the
//!   same signal Skia reads as `is_dark_color_scheme`), and hover / press draw a `currentColor`
//!   state layer ([`BUTTON_STATES_CSS`]) so every variant has visible feedback in both schemes.
//! - [`PressableWebSystem`] (`nv.pressable`): renders `<button type="..." data-nv-pressable="">`
//!   when compatible with `<button>` (deferring tag choice when an incompatible `AriaRole` or
//!   higher-priority plugin like `Link` owns the tag, and gating `type="..."` on `tag == "button"`),
//!   with zero-allocation `@layer nv-base` chrome reset that **never** overrides user `TypedStyle`.

#![warn(missing_docs)]

use core::fmt::Write as _;

use nativeview_abi::ColorRgba;
use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::html::{push_text_escaped, write_attr};
use nativeview_backend_web::{
    ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem,
};
use nativeview_button::policy::{
    button_border_width, button_corner_radius, button_font_size, button_height, button_padding_x,
    button_padding_y, button_variant_border, button_variant_fg, button_variant_fill,
};
use nativeview_button::{Button, ButtonSize, ButtonVariant, Pressable};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{Accessibility, AriaRole, Interaction, has_visual_children};

/// CSS chrome reset emitted in `@layer nv-base` for [`PressableWebSystem`].
///
/// Because `@layer nv-base` sits strictly below `@layer nv-s`, `@layer nv-m`, `@layer nv-cq`,
/// `@layer nv-st0..4`, and inline `style="..."`, every user `TypedStyle` property (`background`,
/// `border`, `padding`, `margin`, `color`, `font-size`, `font-weight`, `text-align`, etc.)
/// unconditionally overrides these defaults regardless of rule registration order.
///
/// The border is `0 solid transparent`, the default of a node: with `border: 0` a rule that only
/// sets a width would draw it in the color of the text.
pub const PRESSABLE_RESET_CSS: &str = "appearance:none;background:transparent;border:0 solid transparent;padding:0;margin:0;font:inherit;color:inherit;text-align:inherit;";

/// Class name for [`PressableWebSystem`]'s `@layer nv-base` chrome-reset rule.
pub const PRESSABLE_RESET_CLASS: &str = "nv-pressable";

/// Rule key of [`BUTTON_STATES_CSS`].
pub const BUTTON_STATES_RULE_KEY: &str = "nv-button-states";

/// Hover / press state layer for every [`Button`]: an inset `currentColor` wash over the variant
/// fill, so it reads on light and dark fills alike and follows a tint. Lives in `@layer nv-base`,
/// so user `TypedStyle` state rules override it. Matches the attribute, not the tag: a button with
/// a non-button role (e.g. `link`) renders another element and keeps the same feedback.
///
/// While busy, only the fill of the label's glyphs turns transparent and a ring spins over it: the
/// label keeps its box and stays the accessible name, so nothing moves. `color` is untouched and
/// colors the ring. Forced colors ignore the glyph fill, so the label just stays there.
pub const BUTTON_STATES_CSS: &str = "@layer nv-base{[data-nv-button-variant]{transition:box-shadow 120ms ease;}\
[data-nv-button-variant]:hover:not(:disabled):not([aria-disabled=\"true\"]){box-shadow:inset 0 0 0 100vmax color-mix(in srgb,currentColor 10%,transparent);}\
[data-nv-button-variant]:active:not(:disabled):not([aria-disabled=\"true\"]){box-shadow:inset 0 0 0 100vmax color-mix(in srgb,currentColor 18%,transparent);}\
@media not (forced-colors:active){[data-nv-button-variant][aria-busy=\"true\"]{position:relative;-webkit-text-fill-color:transparent;}\
[data-nv-button-variant][aria-busy=\"true\"]::after{content:\"\";position:absolute;inset:0;margin:auto;box-sizing:border-box;width:1em;height:1em;\
border:2px solid currentColor;border-inline-end-color:transparent;border-radius:50%;animation:nv-button-busy 1s linear infinite;}}\
@media (prefers-reduced-motion:reduce){[data-nv-button-variant]{transition:none;}[data-nv-button-variant][aria-busy=\"true\"]::after{animation:none;}}}\
@keyframes nv-button-busy{to{transform:rotate(1turn);}}";

const BTN_LABEL_MASK: u32 = 1u32 << Button::LABEL.word();
const BTN_VARIANT_MASK: u32 = 1u32 << Button::VARIANT.word();
const BTN_SIZE_MASK: u32 = 1u32 << Button::SIZE.word();
const BTN_ROLE_MASK: u32 = 1u32 << Button::ROLE.word();
const BTN_DISABLED_MASK: u32 = 1u32 << Button::DISABLED.word();
const BTN_LOADING_MASK: u32 = 1u32 << Button::LOADING.word();

const PRESS_ROLE_MASK: u32 = 1u32 << Pressable::ROLE.word();
const PRESS_DISABLED_MASK: u32 = 1u32 << Pressable::DISABLED.word();
const PRESS_LOADING_MASK: u32 = 1u32 << Pressable::LOADING.word();

#[inline]
fn core_interaction_disabled(store: &NodeStore, node: NodeId) -> bool {
    store
        .try_row::<Interaction>(node)
        .is_some_and(|i| i.disabled())
}

#[inline]
fn is_button_compatible_role(store: &NodeStore, node: NodeId) -> bool {
    store
        .try_row::<Accessibility>(node)
        .and_then(|a| a.role())
        .is_none_or(|r| {
            matches!(
                r,
                AriaRole::Button
                    | AriaRole::Checkbox
                    | AriaRole::Switch
                    | AriaRole::Radio
                    | AriaRole::Tab
                    | AriaRole::MenuItem
            )
        })
}

fn write_tint_var(tint: Option<Rgba>, out: &mut String) {
    if let Some(c) = tint {
        out.push_str("--nv-button-tint:");
        ColorRgba::from(c).write_css(out);
        out.push(';');
    }
}

/// Writes `prop:<light>;`, plus `prop:light-dark(<light>,<dark>);` when the schemes differ (the
/// plain value stays as the fallback for engines without `light-dark()`).
fn write_scheme_color(prop: &str, light: Rgba, dark: Rgba, out: &mut String) {
    out.push_str(prop);
    out.push(':');
    ColorRgba::from(light).write_css(out);
    out.push(';');
    if light != dark {
        out.push_str(prop);
        out.push_str(":light-dark(");
        ColorRgba::from(light).write_css(out);
        out.push(',');
        ColorRgba::from(dark).write_css(out);
        out.push_str(");");
    }
}

fn write_button_base_css(
    variant: ButtonVariant,
    size: ButtonSize,
    has_tint: bool,
    disabled: bool,
    out: &mut String,
) {
    let min_h = button_height(size) as u32;
    let pad_x = button_padding_x(size) as u32;
    let pad_y = button_padding_y(size) as u32;
    let font_px = button_font_size(size) as u32;
    let radius = button_corner_radius() as u32;
    let (fill, dark_fill) = (button_variant_fill(variant, false), button_variant_fill(variant, true));
    let (border, dark_border) =
        (button_variant_border(variant, false), button_variant_border(variant, true));

    let _ = write!(
        out,
        "appearance:none;margin:0;display:inline-flex;flex-direction:row;align-items:center;\
         justify-content:center;min-height:{min_h}px;padding:{pad_y}px {pad_x}px;\
         border-radius:{radius}px;font-size:{font_px}px;font-weight:600;text-align:center;"
    );

    if has_tint && matches!(variant, ButtonVariant::Primary) {
        out.push_str("background:var(--nv-button-tint);");
    } else if fill.a() > 0 || dark_fill.a() > 0 {
        // Either scheme painting it keeps the pair: `light-dark()` resolves the transparent side.
        write_scheme_color("background", fill, dark_fill, out);
    } else {
        out.push_str("background:transparent;");
    }

    if has_tint && matches!(variant, ButtonVariant::Ghost | ButtonVariant::Outline) {
        out.push_str("color:var(--nv-button-tint);");
    } else {
        write_scheme_color(
            "color",
            button_variant_fg(variant, false),
            button_variant_fg(variant, true),
            out,
        );
    }

    if border.a() > 0 || dark_border.a() > 0 {
        let bw = button_border_width() as u32;
        if has_tint && matches!(variant, ButtonVariant::Outline | ButtonVariant::Secondary) {
            let _ = write!(out, "border:{bw}px solid var(--nv-button-tint);");
        } else {
            let _ = write!(out, "border:{bw}px solid;");
            write_scheme_color("border-color", border, dark_border, out);
        }
    } else {
        out.push_str("border:0 solid transparent;");
    }

    if disabled {
        out.push_str("opacity:0.5;");
    }
}

/// [`WebTableSystem`] plugin for [`Button`] (`nv.button`).
#[derive(Debug, Default, Clone, Copy)]
pub struct ButtonWebSystem;

impl WebTableSystem for ButtonWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Button::slot()
    }

    #[inline]
    fn priority(&self) -> u8 {
        90
    }

    #[inline]
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG
            | WebTableCaps::SSR_ATTRS
            | WebTableCaps::SSR_INNER
            | WebTableCaps::INLINE_CSS
            | WebTableCaps::STYLE | WebTableCaps::STYLE_BY_ROW
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Interaction::slot().bit())
    }

    #[inline]
    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("button")
    }

    fn write_ssr_attrs_for_tag(
        &self,
        store: &NodeStore,
        node: NodeId,
        tag: &str,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(row) = store.try_row::<Button>(node) else {
            return;
        };
        let core_disabled = core_interaction_disabled(store, node);
        if tag.eq_ignore_ascii_case("button") {
            write_attr("type", row.role().keyword(), out);
        }
        // Only `disabled` emits native HTML `disabled`; `loading` sets `aria-busy` +
        // `aria-disabled` without ejecting keyboard/screen-reader focus.
        if row.disabled() && !core_disabled {
            out.push_str(" disabled");
        }
        if (row.disabled() || row.loading()) && !core_disabled {
            write_attr("aria-disabled", "true", out);
        }
        if row.loading() {
            write_attr("aria-busy", "true", out);
        }
        write_attr("data-nv-button-variant", row.variant().keyword(), out);
        write_attr("data-nv-button-size", row.size().keyword(), out);
    }

    fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<Button>(node) else {
            return false;
        };
        let label = row.label();
        if label.is_empty() {
            return false;
        }
        push_text_escaped(label, out);
        true
    }

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        if let Some(row) = store.try_row::<Button>(node) {
            write_tint_var(row.tint(), out);
        }
    }

    fn resolve_style(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut ResolvedNodeStyle,
    ) {
        let Some(row) = store.try_row::<Button>(node) else {
            return;
        };
        out.push_at_rule(BUTTON_STATES_RULE_KEY, BUTTON_STATES_CSS);
        let mut decls = String::with_capacity(320);
        write_button_base_css(
            row.variant(),
            row.size(),
            row.tint().is_some(),
            row.disabled() || row.loading() || core_interaction_disabled(store, node),
            &mut decls,
        );
        out.push_hashed_base_class_rule("nv-btn-", decls);
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<Button>(node) else {
            return;
        };
        let watched_only = dirty_words == 0 && !ctx.is_retagged();
        let sync_all = ctx.is_retagged() || dirty_words == u32::MAX;
        let core_disabled = core_interaction_disabled(store, node);

        if sync_all || (!watched_only && (dirty_words & BTN_ROLE_MASK) != 0) {
            if ctx.resolved_tag(store, node).eq_ignore_ascii_case("button") {
                ctx.set_attr(node, "type", row.role().keyword());
            } else {
                ctx.remove_attr(node, "type");
            }
        }
        if sync_all || watched_only || (dirty_words & (BTN_DISABLED_MASK | BTN_LOADING_MASK)) != 0 {
            let blocked = row.disabled() || row.loading();
            ctx.sync_fallback_attr(node, "disabled", core_disabled, row.disabled().then_some(""));
            ctx.sync_fallback_attr(
                node,
                "aria-disabled",
                core_disabled,
                blocked.then_some("true"),
            );
        }
        if sync_all || (!watched_only && (dirty_words & BTN_LOADING_MASK) != 0) {
            if row.loading() {
                ctx.set_attr(node, "aria-busy", "true");
            } else {
                ctx.remove_attr(node, "aria-busy");
            }
        }
        if sync_all || (!watched_only && (dirty_words & BTN_VARIANT_MASK) != 0) {
            ctx.set_attr(node, "data-nv-button-variant", row.variant().keyword());
        }
        if sync_all || (!watched_only && (dirty_words & BTN_SIZE_MASK) != 0) {
            ctx.set_attr(node, "data-nv-button-size", row.size().keyword());
        }

        if sync_all || (!watched_only && (dirty_words & BTN_LABEL_MASK) != 0) {
            let label = row.label();
            if !has_visual_children(store, node) && !label.is_empty() {
                let mut escaped = String::with_capacity(label.len());
                push_text_escaped(label, &mut escaped);
                ctx.set_inner_html(node, escaped);
            } else {
                ctx.clear_inner_html(node);
            }
        }
    }
}

/// [`WebTableSystem`] plugin for [`Pressable`] (`nv.pressable`).
#[derive(Debug, Default, Clone, Copy)]
pub struct PressableWebSystem;

impl WebTableSystem for PressableWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Pressable::slot()
    }

    #[inline]
    fn priority(&self) -> u8 {
        92
    }

    #[inline]
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG | WebTableCaps::SSR_ATTRS | WebTableCaps::STYLE | WebTableCaps::STYLE_BY_ROW
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Interaction::slot().bit() | Accessibility::slot().bit())
    }

    #[inline]
    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        is_button_compatible_role(store, node).then_some("button")
    }

    fn write_ssr_attrs_for_tag(
        &self,
        store: &NodeStore,
        node: NodeId,
        tag: &str,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(row) = store.try_row::<Pressable>(node) else {
            return;
        };
        let core_disabled = core_interaction_disabled(store, node);
        if tag.eq_ignore_ascii_case("button") {
            write_attr("type", row.role().keyword(), out);
        }
        if row.disabled() && !core_disabled {
            out.push_str(" disabled");
        }
        if (row.disabled() || row.loading()) && !core_disabled {
            write_attr("aria-disabled", "true", out);
        }
        if row.loading() {
            write_attr("aria-busy", "true", out);
        }
        write_attr("data-nv-pressable", "", out);
    }

    fn resolve_style(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut ResolvedNodeStyle,
    ) {
        if store.has::<Pressable>(node) {
            out.push_base_class_rule(PRESSABLE_RESET_CLASS, PRESSABLE_RESET_CSS);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<Pressable>(node) else {
            return;
        };
        let watched_only = dirty_words == 0 && !ctx.is_retagged();
        let sync_all = ctx.is_retagged() || dirty_words == u32::MAX;
        let core_disabled = core_interaction_disabled(store, node);

        if sync_all || watched_only || (dirty_words & PRESS_ROLE_MASK) != 0 {
            if ctx.resolved_tag(store, node).eq_ignore_ascii_case("button") {
                ctx.set_attr(node, "type", row.role().keyword());
            } else {
                ctx.remove_attr(node, "type");
            }
        }
        if sync_all || watched_only || (dirty_words & (PRESS_DISABLED_MASK | PRESS_LOADING_MASK)) != 0
        {
            let blocked = row.disabled() || row.loading();
            ctx.sync_fallback_attr(node, "disabled", core_disabled, row.disabled().then_some(""));
            ctx.sync_fallback_attr(
                node,
                "aria-disabled",
                core_disabled,
                blocked.then_some("true"),
            );
        }
        if sync_all || (!watched_only && (dirty_words & PRESS_LOADING_MASK) != 0) {
            if row.loading() {
                ctx.set_attr(node, "aria-busy", "true");
            } else {
                ctx.remove_attr(node, "aria-busy");
            }
        }
        if sync_all || !watched_only {
            ctx.set_attr(node, "data-nv-pressable", "");
        }
    }
}

/// Registers both [`ButtonWebSystem`] and [`PressableWebSystem`] on `registry`.
pub fn register(registry: &mut WebTableRegistry) {
    registry.register(ButtonWebSystem);
    registry.register(PressableWebSystem);
}

#[cfg(test)]
mod tests;
