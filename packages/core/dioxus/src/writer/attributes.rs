//! Direct zero-string-parse attribute application onto `NodeStore` word tables.
//!
//! - Matches `AttributeValue::Float`/`Int`/`Bool` directly without string formatting/reparsing.
//! - Matches `TypedStyle`, `MediaQuery`, and extensible [`TableAttr`] directly via `AttributeValue::Any`.
//! - Zero runtime CSS string parsing, zero `set_raw_prop`, zero `ComponentKind`, zero module-specific downcasts.

use dioxus_core::{AttributeValue, ElementId};
use nve_tables::input_hints::{AutofillHint, InputMode};
use nve_tables::media::MediaQuery;
use nve_tables::tables::{
    Image, ImageFit, ImageSampling, ImageSrc, InputKind, Interaction, Link, LinkRel, LinkTarget,
    Responsive,
    Scroll, TextInput, Typography, UserSelect, Visual,
};
use nve_store::{NodeId, TableSet};

use crate::table_attr::TableAttr;
use crate::typed_style::{pack_media_query, TypedStyle, NVE_SHOW_ON_ATTR, NVE_TYPED_STYLE_ATTR};

use super::attributes_num::apply_numeric_attr_untracked;
use super::standalone_style::numeric_attr_layer;
use super::{StandaloneStyleVal, StoreMutationTx, StoredTypedStyle};

const NVE_SHOW_ON_KEBAB_ATTR: &str = "nve-show-on";

impl StoreMutationTx<'_, '_> {
    pub(super) fn set_attribute_impl(
        &mut self,
        name: &'static str,
        value: &AttributeValue,
        id: ElementId,
    ) {
        let Some(node) = self.resolve_el(id) else {
            return;
        };

        match value {
            #[expect(
                clippy::disallowed_methods,
                reason = "Dioxus AttributeValue::Any boundary unpacks typed RSX attributes"
            )]
            AttributeValue::Any(any) => {
                if name == NVE_TYPED_STYLE_ATTR
                    && let Some(ts) = any.as_any().downcast_ref::<TypedStyle>()
                {
                    let dropped_cursor = if let Some(prev) = self.typed_styles.get_mut(node) {
                        if prev.ptr_eq(any) {
                            return;
                        }
                        let prev_style = prev.as_style();
                        if prev_style == ts {
                            *prev = StoredTypedStyle::from_rc(any);
                            return;
                        }
                        let dropped_cursor = prev_style.cursor.is_some() && ts.cursor.is_none();
                        prev_style.clear_diff_from(Some(ts), self.tx, node);
                        ts.apply_to_tx_with_prev(Some(prev_style), self.tx, node);
                        *prev = StoredTypedStyle::from_rc(any);
                        dropped_cursor
                    } else {
                        ts.apply_to_tx_with_prev(None, self.tx, node);
                        self.typed_styles
                            .insert(node, StoredTypedStyle::from_rc(any));
                        false
                    };
                    if dropped_cursor {
                        self.restore_tag_default_cursor(node);
                    }
                    self.replay_standalone_styles(node, nve_tables::STYLE_LAYER_ALL);
                    return;
                }
                if (name == NVE_SHOW_ON_ATTR || name == NVE_SHOW_ON_KEBAB_ATTR)
                    && let Some(&q) = any.as_any().downcast_ref::<MediaQuery>()
                {
                    let (w, env) = pack_media_query(q);
                    self.tx
                        .edit::<Responsive>(node)
                        .show_on_widths(w)
                        .show_on_env(env);
                    return;
                }
                if self.apply_drag_any_attr(node, name, any) {
                    return;
                }
                if let Some(table_attr) = any.as_any().downcast_ref::<TableAttr>() {
                    let pool = &mut *self.buffer_pool;
                    if let Some(list) =
                        self.attached_tables.get_or_insert_with(node, || pool.table_list())
                    {
                        let tables_before = self.tx.store().node_tables(node);
                        let mut changed = false;
                        if let Some(pos) = list.iter().position(|(k, _)| *k == name) {
                            if TableAttr::apply_diff(Some(&list[pos].1), table_attr, self.tx, node) {
                                list[pos].1 = table_attr.clone();
                                changed = true;
                            }
                        } else {
                            TableAttr::apply_diff(None, table_attr, self.tx, node);
                            list.push((name, table_attr.clone()));
                            changed = true;
                        }
                        if changed && list.len() > 1 {
                            let detached = TableSet(
                                tables_before.raw() & !self.tx.store().node_tables(node).raw(),
                            );
                            if detached.raw() != 0 {
                                for (k, retained) in list.iter() {
                                    if *k != name {
                                        retained.reapply_for_detached(self.tx, node, detached);
                                    }
                                }
                            }
                        }
                    } else {
                        table_attr.write_to(self.tx, node);
                    }
                }
            }
            AttributeValue::Float(f) => self.apply_numeric_attr(node, name, *f),
            AttributeValue::Int(i) => self.apply_int_attr(node, name, *i),
            AttributeValue::Bool(b) => self.apply_bool_attr(node, name, *b),
            AttributeValue::Text(s) => self.apply_str_attr(node, name, s),
            AttributeValue::None => self.clear_attr(node, name),
            AttributeValue::Listener(_) => {}
        }
    }

    #[inline]
    fn apply_numeric_attr(&mut self, node: NodeId, name: &'static str, v: f64) {
        if apply_numeric_attr_untracked(self.tx, node, name, v) {
            self.finish_standalone_style(node, name, StandaloneStyleVal::Float(v));
        }
    }

    #[inline]
    fn apply_int_attr(&mut self, node: NodeId, name: &'static str, v: i64) {
        match name {
            "tabIndex" | "tab-index" | "tab_index" => {
                self.tx
                    .edit::<Interaction>(node)
                    .tab_index(Some(v.clamp(i16::MIN as i64, i16::MAX as i64) as i16));
            }
            "z-index" | "zIndex" => {
                self.tx
                    .edit::<Visual>(node)
                    .z_index(Some(v.clamp(i32::MIN as i64, i32::MAX as i64) as i32));
                self.finish_standalone_style(node, name, StandaloneStyleVal::Int(v));
            }
            "minlength" => {
                let len = (v >= 0).then(|| v.min(i64::from(u16::MAX)) as u16);
                self.tx.edit::<TextInput>(node).min_length(len);
            }
            "maxlength" => {
                let len = (v >= 0).then(|| v.min(i64::from(u16::MAX)) as u16);
                self.tx.edit::<TextInput>(node).max_length(len);
            }
            "requestedScrollSeq" | "requested-scroll-seq" | "requested_scroll_seq" => {
                let seq = if v >= 0 {
                    v.min(i64::from(u32::MAX)) as u32
                } else {
                    0
                };
                self.tx.edit::<Scroll>(node).requested_scroll_seq(seq);
            }
            _ if self.apply_aria_int_attr(node, name, v) => {}
            _ => self.apply_numeric_attr(node, name, v as f64),
        }
    }

    #[inline]
    fn apply_bool_attr(&mut self, node: NodeId, name: &str, b: bool) {
        if self.apply_aria_bool_attr(node, name, b) {
            return;
        }
        match name {
            "disabled" | "ariaDisabled" | "aria-disabled" | "aria_disabled" => {
                self.tx.edit::<Interaction>(node).disabled(b);
            }
            "autofocus" | "autoFocus" | "auto_focus" => {
                self.tx.edit::<Interaction>(node).autofocus(b);
            }
            "keepFocusOnPress" | "keep_focus_on_press" => {
                self.tx.edit::<Interaction>(node).keep_focus_on_press(b);
            }
            "multiline" => {
                self.tx.edit::<TextInput>(node).multiline(b);
            }
            "secureTextEntry" | "secure_text_entry" => {
                self.tx.edit::<TextInput>(node).secure(b);
            }
            "readOnly" | "read_only" | "readonly" => {
                self.tx.edit::<TextInput>(node).read_only(b);
            }
            "required" => {
                self.tx.edit::<TextInput>(node).required(b);
            }
            _ => {
                let _ = self.apply_drag_bool_attr(node, name, b);
            }
        }
    }

    pub(crate) fn apply_str_attr(&mut self, node: NodeId, name: &str, value: &str) {
        if self.apply_identity_attr(node, name, Some(value))
            || self.apply_drag_str_attr(node, name, value)
            || self.apply_scroll_str_attr(node, name, value)
            || self.apply_aria_str_attr(node, name, value)
        {
            return;
        }
        match name {
            "src" => {
                self.tx
                    .edit::<Image>(node)
                    .src(Some(ImageSrc::Url(value.to_owned())));
            }
            "alt" => {
                self.tx.edit::<Image>(node).alt(value);
            }
            "resizeMode" | "resize_mode" | "object-fit" | "objectFit" => {
                let fit = ImageFit::parse(value).unwrap_or(ImageFit::Cover);
                self.tx.edit::<Image>(node).fit(fit);
            }
            "image-sampling" | "imageSampling" | "image_sampling"
            | "image-rendering" | "imageRendering" | "image_rendering" => {
                if let Some(sampling) = ImageSampling::parse(value) {
                    self.tx.edit::<Image>(node).sampling(sampling);
                }
            }
            "user-select" | "userSelect" | "user_select" => {
                if let Some(mode) = UserSelect::parse(value) {
                    self.tx.edit::<Typography>(node).user_select(mode);
                }
            }
            "href" => {
                self.tx.edit::<Link>(node).href(value);
            }
            "target" => {
                let target = match value.trim() {
                    "_blank" => LinkTarget::Blank,
                    "_self" => LinkTarget::Self_,
                    "_parent" => LinkTarget::Parent,
                    _ => LinkTarget::Default,
                };
                self.tx.edit::<Link>(node).target(target);
            }
            "rel" => {
                let mut rel = LinkRel::EMPTY;
                for tok in value.split_ascii_whitespace() {
                    match tok {
                        "noopener" => rel |= LinkRel::NOOPENER,
                        "noreferrer" => rel |= LinkRel::NOREFERRER,
                        "nofollow" => rel |= LinkRel::NOFOLLOW,
                        _ => {}
                    }
                }
                self.tx.edit::<Link>(node).rel(rel);
            }
            "value" => {
                self.tx.edit::<TextInput>(node).value(value);
            }
            "placeholder" => {
                self.tx.edit::<TextInput>(node).placeholder(value);
            }
            "type" | "input_type" => {
                let kind = InputKind::parse(value).unwrap_or(InputKind::Text);
                self.tx.edit::<TextInput>(node).input_kind(kind);
                if kind == InputKind::Password {
                    self.tx.edit::<TextInput>(node).secure(true);
                }
            }
            "autocomplete" | "autoComplete" | "auto_complete" => {
                let hint = AutofillHint::from_whatwg_token(value);
                self.tx.edit::<TextInput>(node).autofill(hint);
            }
            "inputmode" | "inputMode" | "input_mode" => {
                let mode = InputMode::from_whatwg_token(value).unwrap_or(InputMode::Text);
                self.tx.edit::<TextInput>(node).input_mode(mode);
            }
            "pattern" => {
                self.tx.edit::<TextInput>(node).pattern(value);
            }
            "multiline" | "secureTextEntry" | "secure_text_entry" | "readOnly" | "read_only"
            | "readonly" | "required" | "disabled" | "autofocus" | "autoFocus" | "auto_focus"
            | "keepFocusOnPress" | "keep_focus_on_press" => {
                let b = matches!(value.trim(), "" | "true" | "1");
                self.apply_bool_attr(node, name, b);
            }
            "minlength" => {
                if let Ok(i) = value.trim().parse::<i64>() {
                    let len = (i >= 0).then(|| i.min(i64::from(u16::MAX)) as u16);
                    self.tx.edit::<TextInput>(node).min_length(len);
                }
            }
            "maxlength" => {
                if let Ok(i) = value.trim().parse::<i64>() {
                    let len = (i >= 0).then(|| i.min(i64::from(u16::MAX)) as u16);
                    self.tx.edit::<TextInput>(node).max_length(len);
                }
            }
            "tabIndex" | "tab-index" | "tab_index" => {
                if let Ok(i) = value.trim().parse::<i64>() {
                    self.tx
                        .edit::<Interaction>(node)
                        .tab_index(Some(i.clamp(i16::MIN as i64, i16::MAX as i64) as i16));
                }
            }
            "ariaDisabled" | "aria-disabled" | "aria_disabled" => {
                let b = matches!(value.trim(), "true" | "1");
                self.apply_bool_attr(node, name, b);
            }
            _ => {}
        }
    }

    fn clear_attr(&mut self, node: NodeId, name: &str) {
        if self.remove_standalone_style(node, name) {
            let layer = numeric_attr_layer(name);
            debug_assert!(
                layer != 0,
                "removed standalone numeric style `{name}` must have a non-zero layer"
            );
            self.rebuild_style_layers_mask(node, layer);
            return;
        }
        if let Some(list) = self.attached_tables.get_mut(node)
            && let Some(pos) = list.iter().position(|(k, _)| *k == name)
        {
            let (_, prev) = list.swap_remove(pos);
            let tables_before = self.tx.store().node_tables(node);
            prev.clear_from(self.tx, node);
            if list.is_empty() {
                if let Some(list) = self.attached_tables.remove(node) {
                    self.buffer_pool.recycle_table_list(list);
                }
            } else {
                let detached =
                    TableSet(tables_before.raw() & !self.tx.store().node_tables(node).raw());
                if detached.raw() != 0 {
                    for (_, retained) in list.iter() {
                        retained.reapply_for_detached(self.tx, node, detached);
                    }
                }
            }
            return;
        }
        if self.apply_identity_attr(node, name, None)
            || self.clear_drag_attr(node, name)
            || self.clear_scroll_attr(node, name)
            || self.clear_aria_attr(node, name)
        {
            return;
        }
        match name {
            NVE_TYPED_STYLE_ATTR => {
                if let Some(prev) = self.typed_styles.remove(node) {
                    let prev_style = prev.as_style();
                    let dropped_cursor = prev_style.cursor.is_some();
                    prev_style.clear_diff_from(None, self.tx, node);
                    if dropped_cursor {
                        self.restore_tag_default_cursor(node);
                    }
                }
                self.replay_standalone_styles(node, nve_tables::STYLE_LAYER_ALL);
            }
            NVE_SHOW_ON_ATTR | NVE_SHOW_ON_KEBAB_ATTR => {
                if self.tx.store().has::<Responsive>(node) {
                    self.tx
                        .edit::<Responsive>(node)
                        .show_on_widths(0)
                        .show_on_env(0);
                }
            }
            "href" if self.tx.store().has::<Link>(node) => {
                self.tx.edit::<Link>(node).href("");
            }
            "target" if self.tx.store().has::<Link>(node) => {
                self.tx.edit::<Link>(node).target(LinkTarget::Default);
            }
            "rel" if self.tx.store().has::<Link>(node) => {
                self.tx.edit::<Link>(node).rel(LinkRel::EMPTY);
            }
            "user-select" | "userSelect" | "user_select"
                if self.tx.store().has::<Typography>(node) =>
            {
                self.tx.edit::<Typography>(node).clear_user_select();
            }
            "src" if self.tx.store().has::<Image>(node) => {
                self.tx.edit::<Image>(node).src(None);
            }
            "alt" if self.tx.store().has::<Image>(node) => {
                self.tx.edit::<Image>(node).alt("");
            }
            "value" if self.tx.store().has::<TextInput>(node) => {
                self.tx.edit::<TextInput>(node).value("");
            }
            "placeholder" if self.tx.store().has::<TextInput>(node) => {
                self.tx.edit::<TextInput>(node).placeholder("");
            }
            "required" if self.tx.store().has::<TextInput>(node) => {
                self.tx.edit::<TextInput>(node).required(false);
            }
            "readOnly" | "read_only" | "readonly" if self.tx.store().has::<TextInput>(node) => {
                self.tx.edit::<TextInput>(node).read_only(false);
            }
            "multiline" if self.tx.store().has::<TextInput>(node) => {
                self.tx.edit::<TextInput>(node).multiline(false);
            }
            "secureTextEntry" | "secure_text_entry" if self.tx.store().has::<TextInput>(node) => {
                self.tx.edit::<TextInput>(node).secure(false);
            }
            "disabled" | "ariaDisabled" | "aria-disabled" | "aria_disabled" => {
                self.apply_bool_attr(node, "disabled", false);
            }
            "autofocus" | "autoFocus" | "auto_focus" if self.tx.store().has::<Interaction>(node) => {
                self.tx.edit::<Interaction>(node).autofocus(false);
            }
            "keepFocusOnPress" | "keep_focus_on_press" if self.tx.store().has::<Interaction>(node) => {
                self.tx.edit::<Interaction>(node).keep_focus_on_press(false);
            }
            "tabIndex" | "tab-index" | "tab_index" if self.tx.store().has::<Interaction>(node) => {
                self.tx.edit::<Interaction>(node).tab_index(None);
            }
            "requestedScrollX" | "requested-scroll-x" | "requested_scroll_x"
                if self.tx.store().has::<Scroll>(node) =>
            {
                self.tx.edit::<Scroll>(node).requested_scroll_x(None);
            }
            "requestedScrollY" | "requested-scroll-y" | "requested_scroll_y"
                if self.tx.store().has::<Scroll>(node) =>
            {
                self.tx.edit::<Scroll>(node).requested_scroll_y(None);
            }
            "requestedScrollSeq" | "requested-scroll-seq" | "requested_scroll_seq"
                if self.tx.store().has::<Scroll>(node) =>
            {
                self.tx.edit::<Scroll>(node).requested_scroll_seq(0);
            }
            _ => {}
        }
    }
}

