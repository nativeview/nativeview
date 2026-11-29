//! Reusable `nve-web-html` [`TableAttr`] builders for HTML5 semantic components
//! (`<dialog>`, `<details>`, `<summary>`, `<form>`, `[popover]`, invoker commands, `data-*`).

use nve_dioxus::{table_attr_fn, TableAttr};
use nve_abi::ColorRgba;
use nve_store::Rgba;
use nve_tables::tables::{
    Overlay, OverlayFlags, OverlayLayer, OverlayPlacement, DEFAULT_OVERLAY_BACKDROP,
};
use nve_web_html::{
    ButtonType, ClosedBy, DataAttrList, FormMethod, HtmlDataAttrs, HtmlForm, HtmlFormControl,
    HtmlInvoker, HtmlSemantics, PopoverAction, PopoverMode, SemanticElement,
};

use crate::positioning::PositionOptions;

/// Typed `nve.overlay` configuration paired with native HTML5 `<dialog>` / `[popover]` tables so
/// both Web CSS Anchor Positioning / Top-Layer and Skia `LaidOutScene::overlays` stay in sync.
#[derive(Clone)]
pub(crate) struct OverlaySpec {
    pub layer: OverlayLayer,
    pub anchor_id: String,
    pub placement: OverlayPlacement,
    pub offset_px: f32,
    pub viewport_padding_px: f32,
    pub options: OverlayFlags,
    pub backdrop_color: Rgba,
}

impl OverlaySpec {
    /// Modal dialog / sheet painting the theme `scrim` behind it. `close_on_escape: false` keeps
    /// the modal the owner of close requests without closing (`closedby="none"` semantics).
    pub(crate) fn modal(
        open: bool,
        close_on_backdrop: bool,
        close_on_escape: bool,
        scrim: ColorRgba,
    ) -> Self {
        let mut options = OverlayFlags::BACKDROP_SCRIM;
        options.set(OverlayFlags::OPEN, open);
        options.set(OverlayFlags::LIGHT_DISMISS, close_on_backdrop);
        options.set(OverlayFlags::CLOSE_ON_ESCAPE, close_on_escape);
        Self {
            layer: OverlayLayer::Modal,
            anchor_id: String::new(),
            placement: OverlayPlacement::Bottom,
            offset_px: 0.0,
            viewport_padding_px: 8.0,
            options,
            backdrop_color: Rgba(scrim.to_u32()),
        }
    }

    /// Manual (`popover="manual"`) top-layer region: no light dismiss, never a close-request target.
    pub(crate) fn manual_popover(open: bool) -> Self {
        let mut options = OverlayFlags::MANUAL;
        if open {
            options |= OverlayFlags::OPEN;
        }
        Self {
            layer: OverlayLayer::Popover,
            anchor_id: String::new(),
            placement: OverlayPlacement::Bottom,
            offset_px: 0.0,
            viewport_padding_px: 8.0,
            options,
            backdrop_color: DEFAULT_OVERLAY_BACKDROP,
        }
    }

    /// Anchored popover / menu / listbox / tooltip; closes on an unconsumed close request by
    /// default (HTML `popover="auto"` / `"hint"` semantics, see [`Self::with_close_on_escape`]).
    pub(crate) fn anchored(
        layer: OverlayLayer,
        anchor_id: String,
        open: bool,
        opts: PositionOptions,
    ) -> Self {
        let mut options = OverlayFlags::CLOSE_ON_ESCAPE;
        if open {
            options |= OverlayFlags::OPEN;
        }
        if opts.flip {
            options |= OverlayFlags::FLIP;
        }
        if opts.shift {
            options |= OverlayFlags::SHIFT;
        }
        if opts.auto_size {
            options |= OverlayFlags::AUTO_SIZE;
        }
        if matches!(layer, OverlayLayer::Popover | OverlayLayer::Menu) {
            options |= OverlayFlags::LIGHT_DISMISS;
        }
        Self {
            layer,
            anchor_id,
            placement: opts.placement,
            offset_px: opts.offset,
            viewport_padding_px: opts.viewport_padding,
            options,
            backdrop_color: DEFAULT_OVERLAY_BACKDROP,
        }
    }

    /// Whether an unconsumed close request (`Escape` / `GoBack`) closes this overlay.
    pub(crate) fn with_close_on_escape(mut self, close_on_escape: bool) -> Self {
        self.options.set(OverlayFlags::CLOSE_ON_ESCAPE, close_on_escape);
        self
    }

    pub(crate) fn with_manual(mut self, manual: bool) -> Self {
        if manual {
            self.options = self
                .options
                .difference(OverlayFlags::LIGHT_DISMISS.union(OverlayFlags::CLOSE_ON_ESCAPE))
                .union(OverlayFlags::MANUAL);
        }
        self
    }

    fn apply(&self, tx: &mut nve_store::Transaction<'_>, node: nve_store::NodeId) {
        tx.edit::<Overlay>(node)
            .layer(self.layer)
            .anchor_id(&self.anchor_id)
            .placement(self.placement)
            .offset_px(self.offset_px)
            .viewport_padding_px(self.viewport_padding_px)
            .options(self.options)
            .backdrop_color(self.backdrop_color);
    }
}

pub(crate) fn html_invoker_table(
    button_type: Option<String>,
    name: Option<String>,
    value: Option<String>,
    command: Option<String>,
    commandfor: Option<String>,
    popovertarget: Option<String>,
    popovertargetaction: Option<String>,
) -> TableAttr {
    table_attr_fn(move |tx, node| {
        if command.is_some() || commandfor.is_some() || popovertarget.is_some() {
            let mut inv = tx.edit::<HtmlInvoker>(node);
            if let Some(ref c) = command {
                inv = inv.command(c);
            }
            if let Some(ref cf) = commandfor {
                inv = inv.command_for(cf);
            }
            if let Some(ref pt) = popovertarget {
                inv = inv.popover_target(pt);
            }
            let _ = inv;
        }
        if let Some(ref action) = popovertargetaction {
            let pa = match action.trim() {
                "show" => PopoverAction::Show,
                "hide" => PopoverAction::Hide,
                _ => PopoverAction::Toggle,
            };
            tx.edit::<HtmlSemantics>(node).popover_action(Some(pa));
        }
        if button_type.is_some() || name.is_some() || value.is_some() {
            let mut fc = tx.edit::<HtmlFormControl>(node);
            if let Some(ref bt) = button_type {
                let parsed = match bt.trim() {
                    "button" => Some(ButtonType::Button),
                    "submit" => Some(ButtonType::Submit),
                    "reset" => Some(ButtonType::Reset),
                    _ => None,
                };
                fc = fc.button_type(parsed);
            }
            if let Some(ref n) = name {
                fc = fc.name(n);
            }
            if let Some(ref v) = value {
                fc = fc.value(v);
            }
            let _ = fc;
        }
    })
}

pub(crate) fn html_details_table(open: bool, group_name: Option<String>) -> TableAttr {
    table_attr_fn(move |tx, node| {
        tx.edit::<HtmlSemantics>(node)
            .element(Some(SemanticElement::Details))
            .open(open);
        if let Some(ref name) = group_name {
            tx.edit::<HtmlFormControl>(node).name(name);
        }
    })
}

pub(crate) fn html_summary_table() -> TableAttr {
    table_attr_fn(move |tx, node| {
        tx.edit::<HtmlSemantics>(node)
            .element(Some(SemanticElement::Summary));
    })
}

pub(crate) fn html_dialog_table(
    open: bool,
    closed_by: String,
    overlay: OverlaySpec,
    data_pairs: Vec<(String, String)>,
) -> TableAttr {
    table_attr_fn(move |tx, node| {
        let cb = match closed_by.trim() {
            "any" => Some(ClosedBy::Any),
            "closerequest" => Some(ClosedBy::CloseRequest),
            "none" => Some(ClosedBy::None),
            _ => None,
        };
        tx.edit::<HtmlSemantics>(node)
            .element(Some(SemanticElement::Dialog))
            .open(open)
            .closed_by(cb);
        overlay.apply(tx, node);
        if !data_pairs.is_empty() {
            tx.edit::<HtmlDataAttrs>(node)
                .entries(Some(DataAttrList::from_pairs(data_pairs.clone())));
        } else {
            tx.detach::<HtmlDataAttrs>(node);
        }
    })
}

pub(crate) fn html_form_table(
    method: String,
    action: Option<String>,
    target: Option<String>,
    novalidate: bool,
    dirty: bool,
    restored: bool,
) -> TableAttr {
    table_attr_fn(move |tx, node| {
        tx.edit::<HtmlSemantics>(node)
            .element(Some(SemanticElement::Form));
        let m = match method.trim() {
            "get" | "GET" => Some(FormMethod::Get),
            "post" | "POST" => Some(FormMethod::Post),
            "dialog" | "DIALOG" => Some(FormMethod::Dialog),
            _ => None,
        };
        let mut f = tx.edit::<HtmlForm>(node).method(m).novalidate(novalidate);
        if let Some(ref act) = action {
            f = f.action(act);
        }
        if let Some(ref tgt) = target {
            f = f.target(tgt);
        }
        let _ = f;
        let attrs = DataAttrList::from_pairs(vec![
            (
                "nve-dirty".to_owned(),
                if dirty { "true" } else { "false" }.to_owned(),
            ),
            (
                "nve-draft-restored".to_owned(),
                if restored { "true" } else { "false" }.to_owned(),
            ),
        ]);
        tx.edit::<HtmlDataAttrs>(node).entries(Some(attrs));
    })
}

pub(crate) fn html_form_control_name(name: Option<String>) -> TableAttr {
    table_attr_fn(move |tx, node| {
        if let Some(ref n) = name {
            tx.edit::<HtmlFormControl>(node).name(n);
        }
    })
}

pub(crate) fn html_data_attrs(pairs: Vec<(String, String)>) -> TableAttr {
    table_attr_fn(move |tx, node| {
        if !pairs.is_empty() {
            tx.edit::<HtmlDataAttrs>(node)
                .entries(Some(DataAttrList::from_pairs(pairs.clone())));
        }
    })
}

pub(crate) fn html_popover_table(
    popover_mode: String,
    open: bool,
    overlay: OverlaySpec,
    data_pairs: Vec<(String, String)>,
) -> TableAttr {
    table_attr_fn(move |tx, node| {
        let mode = match popover_mode.trim() {
            "auto" => Some(PopoverMode::Auto),
            "manual" => Some(PopoverMode::Manual),
            "hint" => Some(PopoverMode::Hint),
            _ => None,
        };
        tx.edit::<HtmlSemantics>(node)
            .popover(mode)
            .data_nve_open(open);
        overlay.apply(tx, node);
        if !data_pairs.is_empty() {
            tx.edit::<HtmlDataAttrs>(node)
                .entries(Some(DataAttrList::from_pairs(data_pairs.clone())));
        }
    })
}
