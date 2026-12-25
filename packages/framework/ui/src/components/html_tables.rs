//! Reusable `nativeview-web-html` and `nv.overlay` [`Modifier`] builders for HTML5 semantic
//! components (`<dialog>`, `<details>`, `<summary>`, `<form>`, `[popover]`, invoker commands,
//! `data-*`).

#[cfg(feature = "overlays")]
use nativeview_abi::ColorRgba;
#[cfg(feature = "overlays")]
use nativeview_store::Rgba;
#[cfg(feature = "overlays")]
use nativeview_tables::tables::{
    Overlay, OverlayFlags, OverlayLayer, OverlayPlacement, OverlayPresentation,
    DEFAULT_OVERLAY_BACKDROP,
};
#[cfg(any(feature = "overlays", feature = "web-html"))]
use nativeview_view::{table_effect, ModifierList, Prop};
#[cfg(not(any(feature = "overlays", feature = "web-html")))]
use nativeview_view::ModifierList;
use nativeview_view::OptTextProp;
#[cfg(feature = "web-html")]
use nativeview_web_html::{
    ButtonType, DataAttrList, FormMethod, HtmlDataAttrs, HtmlForm, HtmlFormControl, HtmlInvoker,
    HtmlSemantics, PopoverAction, SemanticElement,
};
#[cfg(all(feature = "overlays", feature = "web-html"))]
use nativeview_web_html::{ClosedBy, PopoverMode};

#[cfg(feature = "overlays")]
use crate::positioning::PositionOptions;

/// Typed `nv.overlay` configuration paired with native HTML5 `<dialog>` / `[popover]` tables so
/// both Web CSS Anchor Positioning / Top-Layer and Skia `LaidOutScene::overlays` stay in sync.
#[cfg(feature = "overlays")]
#[derive(Clone, PartialEq)]
pub struct OverlaySpec {
    /// Stacking layer of the overlay.
    pub layer: OverlayLayer,
    /// Anchor element ID for anchored overlays.
    pub anchor_id: String,
    /// Explicit return-focus element ID restored on unmount.
    pub return_focus_id: String,
    /// Preferred anchored placement relative to `anchor_id`.
    pub placement: OverlayPlacement,
    /// Offset in logical pixels between anchor and overlay.
    pub offset_px: f32,
    /// Minimum clearance from viewport edges in logical pixels.
    pub viewport_padding_px: f32,
    /// Overlay behavior flags (`OPEN`, `LIGHT_DISMISS`, `CLOSE_ON_ESCAPE`, etc.).
    pub options: OverlayFlags,
    /// Presentation surface (`Inline` top-layer vs `Native` OS chrome).
    pub presentation: OverlayPresentation,
    /// Backdrop scrim color painted behind modal overlays.
    pub backdrop_color: Rgba,
}

#[cfg(feature = "overlays")]
impl OverlaySpec {
    /// Modal dialog / sheet painting the theme `scrim` behind it. `close_on_escape: false` keeps
    /// the modal the owner of close requests without closing (`closedby="none"` semantics).
    pub fn modal(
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
            return_focus_id: String::new(),
            placement: OverlayPlacement::Bottom,
            offset_px: 0.0,
            viewport_padding_px: 8.0,
            options,
            presentation: OverlayPresentation::Inline,
            backdrop_color: Rgba::from(scrim),
        }
    }

    /// Sets the surface presentation mode (`Inline` top-layer vs `Native` OS popover/sheet).
    pub fn with_presentation(mut self, presentation: OverlayPresentation) -> Self {
        self.presentation = presentation;
        self
    }

    /// Sets the explicit return-focus target (`Overlay::return_focus_id`) honored by shared
    /// runtime focus-unmount recovery (`[INV:focus-unmount-recovery]`) across every host.
    pub fn with_return_focus_id(mut self, target: Option<String>) -> Self {
        self.return_focus_id = target.unwrap_or_default();
        self
    }

    /// Manual (`popover="manual"`) top-layer region: no light dismiss, never a close-request target.
    pub fn manual_popover(open: bool) -> Self {
        let mut options = OverlayFlags::MANUAL;
        if open {
            options |= OverlayFlags::OPEN;
        }
        Self {
            layer: OverlayLayer::Popover,
            anchor_id: String::new(),
            return_focus_id: String::new(),
            placement: OverlayPlacement::Bottom,
            offset_px: 0.0,
            viewport_padding_px: 8.0,
            options,
            presentation: OverlayPresentation::Inline,
            backdrop_color: DEFAULT_OVERLAY_BACKDROP,
        }
    }

    /// Anchored popover / menu / listbox / tooltip; closes on an unconsumed close request by
    /// default (HTML `popover="auto"` / `"hint"` semantics, see [`Self::with_close_on_escape`]).
    pub fn anchored(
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
            return_focus_id: String::new(),
            placement: opts.placement,
            offset_px: opts.offset,
            viewport_padding_px: opts.viewport_padding,
            options,
            presentation: OverlayPresentation::Inline,
            backdrop_color: DEFAULT_OVERLAY_BACKDROP,
        }
    }

    /// Whether an unconsumed close request (`Escape` / `GoBack`) closes this overlay.
    pub fn with_close_on_escape(mut self, close_on_escape: bool) -> Self {
        self.options.set(OverlayFlags::CLOSE_ON_ESCAPE, close_on_escape);
        self
    }

    /// Whether an outside press closes this overlay (`OverlayFlags::LIGHT_DISMISS`); the
    /// `Popover` / `Menu` layers imply it, a `Hint` (hover card) opts in.
    pub fn with_light_dismiss(mut self, light_dismiss: bool) -> Self {
        self.options.set(OverlayFlags::LIGHT_DISMISS, light_dismiss);
        self
    }

    /// The HTML `popover` mode these flags mean, so the browser's native top layer can never
    /// disagree with the runtime ([INV:close-request-single-path]).
    #[cfg(feature = "web-html")]
    pub fn html_popover_mode(&self) -> PopoverMode {
        let light_dismiss = self.options.light_dismiss_on(self.layer);
        match (self.options.closes_on_escape(), self.layer) {
            (true, OverlayLayer::Hint) => PopoverMode::Hint,
            (true, _) if light_dismiss => PopoverMode::Auto,
            _ => PopoverMode::Manual,
        }
    }

    /// The HTML `<dialog closedby>` these flags mean (the only producer, so the browser's native
    /// dialog can never disagree with the runtime).
    #[cfg(feature = "web-html")]
    pub fn html_closed_by(&self) -> ClosedBy {
        match (
            self.options.closes_on_escape(),
            self.options.light_dismiss_on(self.layer),
        ) {
            (true, true) => ClosedBy::Any,
            (true, false) => ClosedBy::CloseRequest,
            (false, _) => ClosedBy::None,
        }
    }

    /// Writes this overlay specification into the node's `Overlay` core table row.
    pub fn apply(&self, tx: &mut nativeview_store::Transaction<'_>, node: nativeview_store::NodeId) {
        tx.edit::<Overlay>(node)
            .layer(self.layer)
            .anchor_id(&self.anchor_id)
            .return_focus_id(&self.return_focus_id)
            .placement(self.placement)
            .offset_px(self.offset_px)
            .viewport_padding_px(self.viewport_padding_px)
            .options(self.options)
            .presentation(self.presentation)
            .backdrop_color(self.backdrop_color);
    }
}

/// Builds HTML5 invoker command, popover target, and form-control modifiers for buttons.
#[cfg(feature = "web-html")]
#[allow(clippy::too_many_arguments)]
pub fn html_invoker_mod(
    button_type: OptTextProp,
    name: OptTextProp,
    value: OptTextProp,
    command: OptTextProp,
    commandfor: OptTextProp,
    popovertarget: OptTextProp,
    popovertargetaction: OptTextProp,
) -> ModifierList {
    let mut mods = ModifierList::new();

    if command.is_reactive()
        || commandfor.is_reactive()
        || popovertarget.is_reactive()
        || command.get().is_some()
        || commandfor.get().is_some()
        || popovertarget.get().is_some()
    {
        let cmd = command.into_copy();
        let cmd_for = commandfor.into_copy();
        let pop_t = popovertarget.into_copy();
        let prop = if !cmd.is_reactive() && !cmd_for.is_reactive() && !pop_t.is_reactive() {
            Prop::Static((cmd.get(), cmd_for.get(), pop_t.get()))
        } else {
            Prop::Derived(Box::new(move || (cmd.get(), cmd_for.get(), pop_t.get())))
        };
        mods.push(table_effect(prop, |tx, node, (c, cf, pt)| {
            if c.is_none() && cf.is_none() && pt.is_none() {
                if tx.store().has::<HtmlInvoker>(node) {
                    tx.detach::<HtmlInvoker>(node);
                }
            } else {
                tx.edit::<HtmlInvoker>(node)
                    .command(c.as_deref().unwrap_or(""))
                    .command_for(cf.as_deref().unwrap_or(""))
                    .popover_target(pt.as_deref().unwrap_or(""));
            }
        }));
    }

    if popovertargetaction.is_reactive() || popovertargetaction.get().is_some() {
        let pta = popovertargetaction.into_copy();
        let prop = if !pta.is_reactive() {
            Prop::Static(pta.get())
        } else {
            Prop::Derived(Box::new(move || pta.get()))
        };
        mods.push(table_effect(prop, |tx, node, action: &Option<std::borrow::Cow<'static, str>>| {
            if let Some(action) = action.as_deref() {
                let pa = match action.trim() {
                    "show" => PopoverAction::Show,
                    "hide" => PopoverAction::Hide,
                    _ => PopoverAction::Toggle,
                };
                tx.edit::<HtmlSemantics>(node).popover_action(Some(pa));
            } else if let Some(row) = tx.store().try_row::<HtmlSemantics>(node) {
                let only_popover_action = row.element().is_none()
                    && !row.open()
                    && row.closed_by().is_none()
                    && row.popover().is_none()
                    && !row.data_nv_open();
                if only_popover_action {
                    tx.detach::<HtmlSemantics>(node);
                } else {
                    tx.edit::<HtmlSemantics>(node).popover_action(None);
                }
            }
        }));
    }

    if button_type.is_reactive()
        || name.is_reactive()
        || value.is_reactive()
        || button_type.get().is_some()
        || name.get().is_some()
        || value.get().is_some()
    {
        let bt = button_type.into_copy();
        let nm = name.into_copy();
        let vl = value.into_copy();
        let prop = if !bt.is_reactive() && !nm.is_reactive() && !vl.is_reactive() {
            Prop::Static((bt.get(), nm.get(), vl.get()))
        } else {
            Prop::Derived(Box::new(move || (bt.get(), nm.get(), vl.get())))
        };
        mods.push(table_effect(prop, |tx, node, (bt, nm, vl)| {
            if bt.is_none() && nm.is_none() && vl.is_none() {
                if tx.store().has::<HtmlFormControl>(node) {
                    tx.detach::<HtmlFormControl>(node);
                }
            } else {
                let parsed = bt.as_deref().and_then(|s| match s.trim() {
                    "button" => Some(ButtonType::Button),
                    "submit" => Some(ButtonType::Submit),
                    "reset" => Some(ButtonType::Reset),
                    _ => None,
                });
                tx.edit::<HtmlFormControl>(node)
                    .button_type(parsed)
                    .name(nm.as_deref().unwrap_or(""))
                    .value(vl.as_deref().unwrap_or(""));
            }
        }));
    }

    mods
}

/// No-op invoker modifier when `web-html` is disabled.
#[cfg(not(feature = "web-html"))]
#[inline]
#[allow(clippy::too_many_arguments, dead_code)]
pub fn html_invoker_mod(
    _button_type: OptTextProp,
    _name: OptTextProp,
    _value: OptTextProp,
    _command: OptTextProp,
    _commandfor: OptTextProp,
    _popovertarget: OptTextProp,
    _popovertargetaction: OptTextProp,
) -> ModifierList {
    ModifierList::new()
}

/// Builds HTML5 `<details>` semantic modifier.
#[cfg(all(feature = "motion", feature = "web-html"))]
pub fn html_details_mod(open: Prop<bool>, group_name: OptTextProp) -> ModifierList {
    let mut mods = ModifierList::new();
    let open = open.into_copy();
    let group_name = group_name.into_copy();
    let prop = if !open.is_reactive() && !group_name.is_reactive() {
        Prop::Static((open.get(), group_name.get()))
    } else {
        Prop::Derived(Box::new(move || (open.get(), group_name.get())))
    };
    mods.push(table_effect(prop, |tx, node, (open, group_name)| {
        tx.edit::<HtmlSemantics>(node)
            .element(Some(SemanticElement::Details))
            .open(*open);
        if let Some(name) = group_name.as_deref() {
            tx.edit::<HtmlFormControl>(node).name(name);
        } else if tx.store().has::<HtmlFormControl>(node) {
            tx.detach::<HtmlFormControl>(node);
        }
    }));
    mods
}

/// No-op `<details>` modifier when `web-html` is disabled.
#[cfg(all(feature = "motion", not(feature = "web-html")))]
#[inline]
pub fn html_details_mod(
    _open: nativeview_view::Prop<bool>,
    _group_name: OptTextProp,
) -> ModifierList {
    ModifierList::new()
}

/// Builds HTML5 `<summary>` semantic modifier.
#[cfg(all(feature = "motion", feature = "web-html"))]
pub fn html_summary_mod() -> ModifierList {
    ModifierList::new().with(nativeview_view::table_fn(|tx, node| {
        tx.edit::<HtmlSemantics>(node)
            .element(Some(SemanticElement::Summary));
    }))
}

/// No-op `<summary>` modifier when `web-html` is disabled.
#[cfg(all(feature = "motion", not(feature = "web-html")))]
#[inline]
pub fn html_summary_mod() -> ModifierList {
    ModifierList::new()
}

/// Builds HTML5 `<dialog>` and `Overlay` table modifiers.
#[cfg(feature = "overlays")]
pub fn html_dialog_mod(
    spec: impl Fn() -> (bool, OverlaySpec, Vec<(String, String)>) + 'static,
) -> ModifierList {
    ModifierList::new().with(table_effect(
        Prop::Derived(Box::new(spec)),
        |tx, node, (open, overlay, data_pairs)| {
            #[cfg(feature = "web-html")]
            {
                tx.edit::<HtmlSemantics>(node)
                    .element(Some(SemanticElement::Dialog))
                    .open(*open)
                    .closed_by(Some(overlay.html_closed_by()));
                if *open {
                    tx.mark_table_paint_dirty::<HtmlSemantics>(node);
                }
            }
            #[cfg(not(feature = "web-html"))]
            let _ = (open, data_pairs);
            overlay.apply(tx, node);
            #[cfg(feature = "web-html")]
            {
                if !data_pairs.is_empty() {
                    tx.edit::<HtmlDataAttrs>(node)
                        .entries(Some(&DataAttrList::from_pairs(data_pairs.clone())));
                } else if tx.store().has::<HtmlDataAttrs>(node) {
                    tx.detach::<HtmlDataAttrs>(node);
                }
            }
        },
    ))
}

/// Builds HTML5 `<form>` semantic and draft-state `data-*` modifiers.
#[cfg(feature = "web-html")]
pub fn html_form_mod(
    spec: impl Fn() -> (String, Option<String>, Option<String>, bool, bool, bool) + 'static,
) -> ModifierList {
    ModifierList::new().with(table_effect(
        Prop::Derived(Box::new(spec)),
        |tx, node, (method, action, target, novalidate, dirty, restored)| {
            tx.edit::<HtmlSemantics>(node)
                .element(Some(SemanticElement::Form));
            let m = match method.trim() {
                "get" | "GET" => Some(FormMethod::Get),
                "post" | "POST" => Some(FormMethod::Post),
                "dialog" | "DIALOG" => Some(FormMethod::Dialog),
                _ => None,
            };
            tx.edit::<HtmlForm>(node)
                .method(m)
                .novalidate(*novalidate)
                .action(action.as_deref().unwrap_or(""))
                .target(target.as_deref().unwrap_or(""));
            let attrs = DataAttrList::from_pairs(vec![
                (
                    "nv-dirty".to_owned(),
                    if *dirty { "true" } else { "false" }.to_owned(),
                ),
                (
                    "nv-draft-restored".to_owned(),
                    if *restored { "true" } else { "false" }.to_owned(),
                ),
            ]);
            tx.edit::<HtmlDataAttrs>(node).entries(Some(&attrs));
        },
    ))
}

/// No-op `<form>` modifier when `web-html` is disabled.
#[cfg(not(feature = "web-html"))]
#[inline]
pub fn html_form_mod(
    _spec: impl Fn() -> (String, Option<String>, Option<String>, bool, bool, bool) + 'static,
) -> ModifierList {
    ModifierList::new()
}

/// Builds an HTML5 form-control `name` attribute modifier.
#[cfg(feature = "web-html")]
pub fn html_form_control_name_mod(name: OptTextProp) -> ModifierList {
    if !name.is_reactive() && name.get().is_none() {
        return ModifierList::new();
    }
    let name = name.into_copy();
    let prop = if !name.is_reactive() {
        Prop::Static(name.get())
    } else {
        Prop::Derived(Box::new(move || name.get()))
    };
    ModifierList::new().with(table_effect(prop, |tx, node, name: &Option<std::borrow::Cow<'static, str>>| {
        if let Some(name) = name.as_deref() {
            tx.edit::<HtmlFormControl>(node).name(name);
        } else if tx.store().has::<HtmlFormControl>(node) {
            tx.detach::<HtmlFormControl>(node);
        }
    }))
}

/// No-op form-control `name` modifier when `web-html` is disabled.
#[cfg(not(feature = "web-html"))]
#[inline]
#[allow(dead_code)]
pub fn html_form_control_name_mod(_name: OptTextProp) -> ModifierList {
    ModifierList::new()
}

/// Builds reactive HTML5 `data-*` attribute modifiers.
#[cfg(feature = "web-html")]
pub fn html_data_attrs_mod(
    pairs: impl Fn() -> Vec<(String, String)> + 'static,
) -> ModifierList {
    ModifierList::new().with(table_effect(
        Prop::Derived(Box::new(pairs)),
        |tx, node, pairs: &Vec<(String, String)>| {
            if pairs.is_empty() {
                if tx.store().has::<HtmlDataAttrs>(node) {
                    tx.detach::<HtmlDataAttrs>(node);
                }
            } else {
                let list = DataAttrList::from_pairs(pairs.clone());
                tx.edit::<HtmlDataAttrs>(node).entries(Some(&list));
            }
        },
    ))
}

/// No-op `data-*` attribute modifier when `web-html` is disabled.
#[cfg(not(feature = "web-html"))]
#[inline]
pub fn html_data_attrs_mod(
    _pairs: impl Fn() -> Vec<(String, String)> + 'static,
) -> ModifierList {
    ModifierList::new()
}

/// `[popover]` overlay modifier: the popover mode derives from `overlay`'s flags
/// ([`OverlaySpec::html_popover_mode`]), never from a separate prop.
#[cfg(feature = "overlays")]
pub fn html_popover_mod(
    spec: impl Fn() -> (bool, OverlaySpec, Vec<(String, String)>) + 'static,
) -> ModifierList {
    ModifierList::new().with(table_effect(
        Prop::Derived(Box::new(spec)),
        |tx, node, (open, overlay, data_pairs)| {
            #[cfg(feature = "web-html")]
            {
                let mode = overlay.html_popover_mode();
                tx.edit::<HtmlSemantics>(node)
                    .popover(Some(mode))
                    .data_nv_open(*open);
            }
            #[cfg(not(feature = "web-html"))]
            let _ = (open, data_pairs);
            overlay.apply(tx, node);
            #[cfg(feature = "web-html")]
            {
                if !data_pairs.is_empty() {
                    tx.edit::<HtmlDataAttrs>(node)
                        .entries(Some(&DataAttrList::from_pairs(data_pairs.clone())));
                } else if tx.store().has::<HtmlDataAttrs>(node) {
                    tx.detach::<HtmlDataAttrs>(node);
                }
            }
        },
    ))
}

#[cfg(all(test, feature = "overlays", feature = "web-html"))]
mod tests {
    use nativeview_tables::tables::OverlayLayer;
    use nativeview_web_html::{ClosedBy, PopoverMode};

    use super::OverlaySpec;
    use crate::positioning::{Placement, PositionOptions};

    fn anchored(layer: OverlayLayer) -> OverlaySpec {
        OverlaySpec::anchored(
            layer,
            "t".to_owned(),
            true,
            PositionOptions::new(Placement::Bottom),
        )
    }

    #[test]
    fn popover_mode_derives_from_overlay_flags() {
        assert_eq!(
            anchored(OverlayLayer::Popover).html_popover_mode(),
            PopoverMode::Auto
        );
        assert_eq!(
            anchored(OverlayLayer::Menu).html_popover_mode(),
            PopoverMode::Auto
        );
        assert_eq!(
            anchored(OverlayLayer::Hint).html_popover_mode(),
            PopoverMode::Hint
        );
        let sticky = anchored(OverlayLayer::Popover).with_close_on_escape(false);
        assert_eq!(sticky.html_popover_mode(), PopoverMode::Manual);
        assert!(sticky.options.light_dismiss_on(sticky.layer));
        // A hover card: hint layer (opening it never closes an `auto` popover) that an outside
        // press still closes.
        let card = anchored(OverlayLayer::Hint).with_light_dismiss(true);
        assert_eq!(card.html_popover_mode(), PopoverMode::Hint);
        assert!(card.options.light_dismiss_on(card.layer));
        assert!(!anchored(OverlayLayer::Hint).options.light_dismiss_on(OverlayLayer::Hint));
        assert_eq!(
            anchored(OverlayLayer::Hint)
                .with_close_on_escape(false)
                .html_popover_mode(),
            PopoverMode::Manual
        );
        let toast = OverlaySpec::manual_popover(true);
        assert_eq!(toast.html_popover_mode(), PopoverMode::Manual);
        assert!(!toast.options.light_dismiss_on(toast.layer));
    }

    #[test]
    fn dialog_closed_by_derives_from_overlay_flags() {
        let cases = [
            ((true, true), ClosedBy::Any),
            ((false, true), ClosedBy::CloseRequest),
            ((true, false), ClosedBy::None),
            ((false, false), ClosedBy::None),
        ];
        for ((backdrop, escape), want) in cases {
            let spec = OverlaySpec::modal(true, backdrop, escape, Default::default());
            assert_eq!(
                spec.html_closed_by(),
                want,
                "backdrop={backdrop} escape={escape}"
            );
            assert_eq!(spec.options.light_dismiss_on(spec.layer), backdrop);
        }
    }
}
