//! Web DOM & SSR [`WebTableSystem`] leaf adapters for `nativeview-button`:
//!
//! - [`ButtonWebSystem`] (`nv.button`): renders `<button type="..." data-nv-button-variant="..."
//!   data-nv-button-size="...">` with `--nv-button-tint` inline custom property, `disabled` /
//!   `aria-busy`, label text sync when no visual children exist, and `@layer nv-base` default
//!   variant styles that user `TypedStyle` rules in `@layer nv-s` cleanly override.
//! - [`PressableWebSystem`] (`nv.pressable`): renders `<button type="..." data-nv-pressable="">`
//!   with `disabled` / `aria-busy` and a `@layer nv-base` chrome reset (`appearance:none;
//!   background:transparent;border:0;padding:0;margin:0;font:inherit;color:inherit;text-align:inherit;`)
//!   that **never** overrides user `TypedStyle` rules.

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
use nativeview_button::{Button, ButtonVariant, Pressable};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{Display, Interaction, Layout};

/// CSS chrome reset emitted in `@layer nv-base` for [`PressableWebSystem`].
///
/// Because `@layer nv-base` sits strictly below `@layer nv-s`, `@layer nv-m`, `@layer nv-cq`,
/// `@layer nv-st0..4`, and inline `style="..."`, every user `TypedStyle` property (`background`,
/// `border`, `padding`, `margin`, `color`, `font-size`, `font-weight`, `text-align`, etc.)
/// unconditionally overrides these defaults regardless of rule registration order.
pub const PRESSABLE_RESET_CSS: &str = "appearance:none;background:transparent;border:0;padding:0;margin:0;font:inherit;color:inherit;text-align:inherit;";

/// Class name for [`PressableWebSystem`]'s `@layer nv-base` chrome-reset rule.
pub const PRESSABLE_RESET_CLASS: &str = "nv-pressable";

#[inline]
fn is_non_visual_child(store: &NodeStore, child: NodeId) -> bool {
    store
        .try_row::<Layout>(child)
        .is_some_and(|l| l.display() == Display::None)
}

#[inline]
fn has_visual_children(store: &NodeStore, node: NodeId) -> bool {
    store
        .children(node)
        .iter()
        .any(|&child| !is_non_visual_child(store, child))
}

#[inline]
fn core_interaction_disabled(store: &NodeStore, node: NodeId) -> bool {
    store
        .try_row::<Interaction>(node)
        .is_some_and(|i| i.disabled())
}

fn write_tint_var(tint: Option<Rgba>, out: &mut String) {
    if let Some(c) = tint {
        out.push_str("--nv-button-tint:");
        ColorRgba::from(c).write_css(out);
        out.push(';');
    }
}

fn write_button_base_css(variant: ButtonVariant, size: nativeview_button::ButtonSize, has_tint: bool, disabled: bool, out: &mut String) {
    let min_h = button_height(size) as u32;
    let pad_x = button_padding_x(size) as u32;
    let pad_y = button_padding_y(size) as u32;
    let font_px = button_font_size(size) as u32;
    let radius = button_corner_radius() as u32;
    let fill = button_variant_fill(variant);
    let fg = button_variant_fg(variant);
    let border = button_variant_border(variant);

    let _ = write!(
        out,
        "display:inline-flex;flex-direction:row;align-items:center;justify-content:center;\
         min-height:{min_h}px;padding:{pad_y}px {pad_x}px;border-radius:{radius}px;\
         font-size:{font_px}px;font-weight:600;text-align:center;"
    );

    if has_tint && matches!(variant, ButtonVariant::Primary) {
        out.push_str("background:var(--nv-button-tint);");
    } else if fill.a() > 0 {
        out.push_str("background:");
        ColorRgba::from(fill).write_css(out);
        out.push(';');
    } else {
        out.push_str("background:transparent;");
    }

    if has_tint && matches!(variant, ButtonVariant::Ghost | ButtonVariant::Outline) {
        out.push_str("color:var(--nv-button-tint);");
    } else {
        out.push_str("color:");
        ColorRgba::from(fg).write_css(out);
        out.push(';');
    }

    if border.a() > 0 {
        let bw = button_border_width() as u32;
        if has_tint && matches!(variant, ButtonVariant::Outline | ButtonVariant::Secondary) {
            let _ = write!(out, "border:{bw}px solid var(--nv-button-tint);");
        } else {
            let _ = write!(out, "border:{bw}px solid ");
            ColorRgba::from(border).write_css(out);
            out.push(';');
        }
    } else {
        out.push_str("border:0;");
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
            | WebTableCaps::SSR_TEXT
            | WebTableCaps::INLINE_CSS
            | WebTableCaps::STYLE
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Interaction::slot().bit())
    }

    #[inline]
    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("button")
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        let Some(row) = store.try_row::<Button>(node) else {
            return;
        };
        let blocked = row.disabled() || row.loading();
        let core_disabled = core_interaction_disabled(store, node);

        write_attr("type", row.role().keyword(), out);
        if blocked && !core_disabled {
            out.push_str(" disabled");
            write_attr("aria-disabled", "true", out);
        }
        if row.loading() {
            write_attr("aria-busy", "true", out);
        }
        write_attr("data-nv-button-variant", row.variant().keyword(), out);
        write_attr("data-nv-button-size", row.size().keyword(), out);
    }

    fn write_ssr_text(&self, store: &NodeStore, node: NodeId, out: &mut String) -> bool {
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
        let mut decls = String::with_capacity(220);
        write_button_base_css(
            row.variant(),
            row.size(),
            row.tint().is_some(),
            row.disabled() || row.loading(),
            &mut decls,
        );
        out.push_hashed_base_class_rule("nv-btn-", decls);
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<Button>(node) else {
            return;
        };
        let blocked = row.disabled() || row.loading();
        let core_disabled = core_interaction_disabled(store, node);

        ctx.set_attr(node, "type", row.role().keyword());
        ctx.sync_fallback_attr(node, "disabled", core_disabled, blocked.then_some(""));
        ctx.sync_fallback_attr(node, "aria-disabled", core_disabled, blocked.then_some("true"));
        if row.loading() {
            ctx.set_attr(node, "aria-busy", "true");
        } else {
            ctx.remove_attr(node, "aria-busy");
        }
        ctx.set_attr(node, "data-nv-button-variant", row.variant().keyword());
        ctx.set_attr(node, "data-nv-button-size", row.size().keyword());

        let label = row.label();
        if !has_visual_children(store, node) && store.children(node).is_empty() && !label.is_empty() {
            let mut escaped = String::with_capacity(label.len());
            push_text_escaped(label, &mut escaped);
            ctx.set_inner_html(node, escaped);
        } else {
            ctx.clear_inner_html(node);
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
        WebTableCaps::TAG | WebTableCaps::SSR_ATTRS | WebTableCaps::STYLE
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Interaction::slot().bit())
    }

    #[inline]
    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("button")
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        let Some(row) = store.try_row::<Pressable>(node) else {
            return;
        };
        let blocked = row.disabled() || row.loading();
        let core_disabled = core_interaction_disabled(store, node);

        write_attr("type", row.role().keyword(), out);
        if blocked && !core_disabled {
            out.push_str(" disabled");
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
            out.push_base_class_rule(
                PRESSABLE_RESET_CLASS.to_owned(),
                PRESSABLE_RESET_CSS.to_owned(),
            );
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<Pressable>(node) else {
            return;
        };
        let blocked = row.disabled() || row.loading();
        let core_disabled = core_interaction_disabled(store, node);

        ctx.set_attr(node, "type", row.role().keyword());
        ctx.sync_fallback_attr(node, "disabled", core_disabled, blocked.then_some(""));
        ctx.sync_fallback_attr(node, "aria-disabled", core_disabled, blocked.then_some("true"));
        if row.loading() {
            ctx.set_attr(node, "aria-busy", "true");
        } else {
            ctx.remove_attr(node, "aria-busy");
        }
        ctx.set_attr(node, "data-nv-pressable", "");
    }
}

/// Registers both [`ButtonWebSystem`] and [`PressableWebSystem`] on `registry`.
pub fn register(registry: &mut WebTableRegistry) {
    registry.register(ButtonWebSystem);
    registry.register(PressableWebSystem);
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_backend_web::WebBackend;
    use nativeview_button::{ButtonRole, ButtonSize};
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, Length};
    use nativeview_tables::tables::{TextContent, Typography, Visual};

    #[test]
    fn button_web_emits_attrs_tint_label_and_defers_text_when_visual_children_exist() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let standalone = tx.create();
        let composite = tx.create();
        let child = tx.create();

        tx.edit::<Button>(standalone)
            .label("Save <draft>")
            .variant(ButtonVariant::Destructive)
            .size(ButtonSize::Lg)
            .role(ButtonRole::Submit)
            .loading(true)
            .tint(Some(Rgba::rgb(220, 38, 38)));

        tx.edit::<Button>(composite)
            .label("Fallback")
            .variant(ButtonVariant::Secondary)
            .size(ButtonSize::Sm)
            .role(ButtonRole::Reset);
        tx.edit::<TextContent>(child).text("Custom child");
        tx.set_children(composite, &[child]);
        tx.set_children(NodeId::ROOT, &[standalone, composite]);

        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        register(web.table_registry_mut());
        let ssr = web.render_ssr(&store);

        assert!(ssr.html.contains("<button"), "{}", ssr.html);
        assert!(ssr.html.contains("type=\"submit\""), "{}", ssr.html);
        assert!(ssr.html.contains(" disabled"), "{}", ssr.html);
        assert!(ssr.html.contains("aria-busy=\"true\""), "{}", ssr.html);
        assert!(ssr.html.contains("data-nv-button-variant=\"destructive\""), "{}", ssr.html);
        assert!(ssr.html.contains("data-nv-button-size=\"lg\""), "{}", ssr.html);
        assert!(ssr.html.contains("--nv-button-tint:#dc2626;"), "{}", ssr.html);
        assert!(ssr.html.contains(">Save &lt;draft&gt;</button>"), "{}", ssr.html);

        // Composite button renders its visual child instead of `Button::label`.
        assert!(ssr.html.contains("type=\"reset\""), "{}", ssr.html);
        assert!(ssr.html.contains(">Custom child<"), "{}", ssr.html);
        assert!(!ssr.html.contains(">Fallback<"), "{}", ssr.html);

        // Live commit updates attrs and label text cleanly.
        web.commit(&store, &changes).expect("commit");
        assert_eq!(web.renderer().plugin_inner_html(standalone), Some("Save &lt;draft&gt;"));
        assert_eq!(web.renderer().plugin_inner_html(composite), None);

        let mut tx2 = store.tx();
        tx2.edit::<Button>(standalone).loading(false).disabled(false).label("Saved");
        let mut changes2 = ChangeSet::default();
        tx2.commit_into(&mut changes2);
        web.commit(&store, &changes2).expect("commit update");

        let attrs = web.renderer().plugin_attrs(standalone);
        assert!(!attrs.iter().any(|(k, _)| k == "disabled"), "{attrs:?}");
        assert!(!attrs.iter().any(|(k, _)| k == "aria-busy"), "{attrs:?}");
        assert_eq!(web.renderer().plugin_inner_html(standalone), Some("Saved"));
    }

    #[test]
    fn pressable_reset_lives_in_nv_base_layer_so_user_typed_style_always_wins() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        // Register a styled node BEFORE the pressable to verify layer ordering beats source order.
        let plain = tx.create();
        tx.edit::<Visual>(plain)
            .background(Rgba::rgb(16, 185, 129))
            .border_width(2.0)
            .border_color(Rgba::rgb(5, 150, 105));

        let press = tx.create();
        let label = tx.create();
        tx.edit::<Pressable>(press).role(ButtonRole::Submit).loading(true);
        tx.edit::<Visual>(press)
            .background(Rgba::rgb(16, 185, 129))
            .border_width(2.0)
            .border_color(Rgba::rgb(5, 150, 105));
        tx.edit::<Layout>(press)
            .padding_top(Length::points(12.0))
            .padding_right(Length::points(20.0))
            .padding_bottom(Length::points(12.0))
            .padding_left(Length::points(20.0))
            .margin_top(Length::points(4.0));
        tx.edit::<Typography>(press)
            .color(Rgba::rgb(255, 255, 255))
            .font_size(18.0);
        tx.edit::<TextContent>(label).text("Click me");
        tx.set_children(press, &[label]);
        tx.set_children(NodeId::ROOT, &[plain, press]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        register(web.table_registry_mut());
        let ssr = web.render_ssr(&store);

        // Pressable renders `<button>` with `data-nv-pressable=""`, `type="submit"`, `disabled`, `aria-busy`.
        assert!(ssr.html.contains("<button"), "{}", ssr.html);
        assert!(ssr.html.contains("data-nv-pressable=\"\""), "{}", ssr.html);
        assert!(ssr.html.contains("type=\"submit\""), "{}", ssr.html);
        assert!(ssr.html.contains(" disabled"), "{}", ssr.html);
        assert!(ssr.html.contains("aria-busy=\"true\""), "{}", ssr.html);
        assert!(ssr.html.contains("nv-pressable"), "{}", ssr.html);
        // Zero inline style overriding user rules!
        assert!(!ssr.html.contains("background:transparent"), "must not emit inline reset: {}", ssr.html);

        // Base reset sits strictly inside `@layer nv-base`, BEFORE `@layer nv-s` user styles.
        let base_pos = ssr
            .style_css
            .find("@layer nv-base{.nv-pressable{appearance:none;background:transparent;border:0;padding:0;margin:0;font:inherit;color:inherit;text-align:inherit;}}")
            .unwrap_or_else(|| panic!("expected @layer nv-base pressable reset in: {}", ssr.style_css));
        let struct_pos = ssr
            .style_css
            .find("@layer nv-s{")
            .unwrap_or_else(|| panic!("expected @layer nv-s user rules in: {}", ssr.style_css));
        assert!(base_pos < struct_pos, "nv-base must precede nv-s: {}", ssr.style_css);

        // User `TypedStyle` rules are emitted in `@layer nv-s` (higher layer than `nv-base`).
        let s_slice = &ssr.style_css[struct_pos..];
        assert!(s_slice.contains("background:#10b981;"), "{s_slice}");
        assert!(s_slice.contains("border:2px solid #059669;"), "{s_slice}");
        assert!(s_slice.contains("padding:12px 20px;"), "{s_slice}");
        assert!(s_slice.contains("color:#ffffff;"), "{s_slice}");
        assert!(s_slice.contains("font-size:18px;"), "{s_slice}");

        // Live commit verifies attrs sync and clean removal when loading clears.
        web.commit(&store, &changes).expect("commit");
        let attrs = web.renderer().plugin_attrs(press);
        assert!(attrs.iter().any(|(k, v)| k == "data-nv-pressable" && v.is_empty()));
        assert!(attrs.iter().any(|(k, v)| k == "aria-busy" && v == "true"));
        assert!(attrs.iter().any(|(k, _)| k == "disabled"));
    }

    #[test]
    fn button_base_rules_stay_in_nv_base_so_user_nv_style_overrides() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let btn = tx.create();
        tx.edit::<Button>(btn)
            .label("Custom")
            .variant(ButtonVariant::Primary)
            .size(ButtonSize::Md);
        tx.edit::<Visual>(btn)
            .background(Rgba::rgb(124, 58, 237))
            .border_radius(20.0);
        tx.edit::<Typography>(btn)
            .color(Rgba::rgb(254, 240, 138))
            .font_size(20.0);
        tx.set_children(NodeId::ROOT, &[btn]);
        tx.commit_into(&mut ChangeSet::default());

        let mut web = WebBackend::new();
        register(web.table_registry_mut());
        let ssr = web.render_ssr(&store);

        let base_pos = ssr.style_css.find("@layer nv-base{").expect("nv-base");
        let struct_pos = ssr.style_css.find("@layer nv-s{").expect("nv-s");
        assert!(base_pos < struct_pos);
        let s_slice = &ssr.style_css[struct_pos..];
        assert!(s_slice.contains("background:#7c3aed;"), "{s_slice}");
        assert!(s_slice.contains("border-radius:20px;"), "{s_slice}");
        assert!(s_slice.contains("color:#fef08a;"), "{s_slice}");
        assert!(s_slice.contains("font-size:20px;"), "{s_slice}");
    }
}
