//! Reusable `nativeview-web-html` [`TableAttr`] builders for HTML5 semantic components
//! (`<dialog>`, `<details>`, `<summary>`, `<form>`, `[popover]`, invoker commands, `data-*`).

#[cfg(feature = "web-html")]
use nativeview_dioxus::table_attr;
#[cfg(any(feature = "overlays", feature = "web-html"))]
use nativeview_dioxus::table_attr_fn;
use nativeview_dioxus::TableAttr;
#[cfg(feature = "overlays")]
use nativeview_abi::ColorRgba;
#[cfg(feature = "overlays")]
use nativeview_store::Rgba;
#[cfg(feature = "overlays")]
use nativeview_tables::tables::{
    Overlay, OverlayFlags, OverlayLayer, OverlayPlacement, DEFAULT_OVERLAY_BACKDROP,
};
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

#[cfg(feature = "overlays")]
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
            backdrop_color: Rgba::from(scrim),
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

    /// The HTML `popover` mode these flags mean, so the browser's native top layer can never
    /// disagree with the runtime ([INV:close-request-single-path]): an overlay that closes on a
    /// close request is a close watcher (`hint` for tooltips, `auto` for light-dismiss popovers
    /// and menus); every other one is `manual` (no close watcher, so the browser's `Escape` passes
    /// it to the overlay beneath, exactly as `LaidOutScene::close_request_target` skips it). A
    /// `manual` overlay that still light-dismisses (a non-escapable popover) gets its outside
    /// press from the Web overlay runtime (`data-nv-light-dismiss`).
    #[cfg(feature = "web-html")]
    pub(crate) fn html_popover_mode(&self) -> PopoverMode {
        let light_dismiss = self.options.light_dismiss_on(self.layer);
        match (self.options.closes_on_escape(), self.layer) {
            (true, OverlayLayer::Tooltip) => PopoverMode::Hint,
            (true, _) if light_dismiss => PopoverMode::Auto,
            _ => PopoverMode::Manual,
        }
    }

    /// The HTML `<dialog closedby>` these flags mean (the only producer, so the browser's native
    /// dialog can never disagree with the runtime): `any` when it light-dismisses and closes on a
    /// close request, `closerequest` when it only closes on a close request, `none` when a close
    /// request never closes it (it still owns the request, so nothing beneath closes). `none` +
    /// light dismiss (backdrop but not Escape) gets its backdrop press from the Web overlay
    /// runtime's emulation (`data-nv-light-dismiss`), as a non-escapable popover does.
    #[cfg(feature = "web-html")]
    pub(crate) fn html_closed_by(&self) -> ClosedBy {
        match (self.options.closes_on_escape(), self.options.light_dismiss_on(self.layer)) {
            (true, true) => ClosedBy::Any,
            (true, false) => ClosedBy::CloseRequest,
            (false, _) => ClosedBy::None,
        }
    }

    fn apply(&self, tx: &mut nativeview_store::Transaction<'_>, node: nativeview_store::NodeId) {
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

#[cfg(feature = "web-html")]
#[derive(PartialEq, Eq)]
struct HtmlInvokerValue {
    command: String,
    command_for: String,
    popover_target: String,
}

#[cfg(feature = "web-html")]
fn write_html_invoker(
    tx: &mut nativeview_store::Transaction<'_>,
    node: nativeview_store::NodeId,
    val: &HtmlInvokerValue,
) {
    tx.edit::<HtmlInvoker>(node)
        .command(&val.command)
        .command_for(&val.command_for)
        .popover_target(&val.popover_target);
}

#[cfg(feature = "web-html")]
fn write_popover_action(
    tx: &mut nativeview_store::Transaction<'_>,
    node: nativeview_store::NodeId,
    action: &PopoverAction,
) {
    tx.edit::<HtmlSemantics>(node).popover_action(Some(*action));
}

#[cfg(feature = "web-html")]
#[derive(PartialEq, Eq)]
struct HtmlFormControlValue {
    button_type: Option<ButtonType>,
    name: String,
    value: String,
}

#[cfg(feature = "web-html")]
fn write_html_form_control(
    tx: &mut nativeview_store::Transaction<'_>,
    node: nativeview_store::NodeId,
    val: &HtmlFormControlValue,
) {
    tx.edit::<HtmlFormControl>(node)
        .button_type(val.button_type)
        .name(&val.name)
        .value(&val.value);
}

#[cfg(feature = "web-html")]
pub(crate) fn html_invoker_table(
    button_type: Option<String>,
    name: Option<String>,
    value: Option<String>,
    command: Option<String>,
    commandfor: Option<String>,
    popovertarget: Option<String>,
    popovertargetaction: Option<String>,
) -> Option<TableAttr> {
    let invoker = (command.is_some() || commandfor.is_some() || popovertarget.is_some()).then(
        || {
            table_attr::<HtmlInvoker, _>(
                HtmlInvokerValue {
                    command: command.unwrap_or_default(),
                    command_for: commandfor.unwrap_or_default(),
                    popover_target: popovertarget.unwrap_or_default(),
                },
                write_html_invoker,
            )
        },
    );
    let popover_action = popovertargetaction.map(|action| {
        let pa = match action.trim() {
            "show" => PopoverAction::Show,
            "hide" => PopoverAction::Hide,
            _ => PopoverAction::Toggle,
        };
        table_attr::<HtmlSemantics, _>(pa, write_popover_action)
    });
    let form_control = (button_type.is_some() || name.is_some() || value.is_some()).then(|| {
        let parsed = button_type.as_deref().and_then(|bt| match bt.trim() {
            "button" => Some(ButtonType::Button),
            "submit" => Some(ButtonType::Submit),
            "reset" => Some(ButtonType::Reset),
            _ => None,
        });
        table_attr::<HtmlFormControl, _>(
            HtmlFormControlValue {
                button_type: parsed,
                name: name.unwrap_or_default(),
                value: value.unwrap_or_default(),
            },
            write_html_form_control,
        )
    });
    TableAttr::chain_all([invoker, popover_action, form_control])
}

#[cfg(not(feature = "web-html"))]
#[inline]
pub(crate) fn html_invoker_table(
    _button_type: Option<String>,
    _name: Option<String>,
    _value: Option<String>,
    _command: Option<String>,
    _commandfor: Option<String>,
    _popovertarget: Option<String>,
    _popovertargetaction: Option<String>,
) -> Option<TableAttr> {
    None
}

#[cfg(all(feature = "motion", feature = "web-html"))]
pub(crate) fn html_details_table(open: bool, group_name: Option<String>) -> Option<TableAttr> {
    Some(table_attr_fn(move |tx, node| {
        tx.edit::<HtmlSemantics>(node)
            .element(Some(SemanticElement::Details))
            .open(open);
        if let Some(ref name) = group_name {
            tx.edit::<HtmlFormControl>(node).name(name);
        }
    }))
}

#[cfg(all(feature = "motion", not(feature = "web-html")))]
#[inline]
pub(crate) fn html_details_table(_open: bool, _group_name: Option<String>) -> Option<TableAttr> {
    None
}

#[cfg(all(feature = "motion", feature = "web-html"))]
pub(crate) fn html_summary_table() -> Option<TableAttr> {
    Some(table_attr_fn(move |tx, node| {
        tx.edit::<HtmlSemantics>(node)
            .element(Some(SemanticElement::Summary));
    }))
}

#[cfg(all(feature = "motion", not(feature = "web-html")))]
#[inline]
pub(crate) fn html_summary_table() -> Option<TableAttr> {
    None
}

#[cfg(feature = "overlays")]
pub(crate) fn html_dialog_table(
    open: bool,
    overlay: OverlaySpec,
    data_pairs: Vec<(String, String)>,
) -> TableAttr {
    #[cfg(not(feature = "web-html"))]
    let _ = (open, data_pairs);
    table_attr_fn(move |tx, node| {
        #[cfg(feature = "web-html")]
        {
            tx.edit::<HtmlSemantics>(node)
                .element(Some(SemanticElement::Dialog))
                .open(open)
                .closed_by(Some(overlay.html_closed_by()));
        }
        overlay.apply(tx, node);
        #[cfg(feature = "web-html")]
        {
            if !data_pairs.is_empty() {
                tx.edit::<HtmlDataAttrs>(node)
                    .entries(Some(DataAttrList::from_pairs(data_pairs.clone())));
            } else {
                tx.detach::<HtmlDataAttrs>(node);
            }
        }
    })
}

#[cfg(feature = "web-html")]
pub(crate) fn html_form_table(
    method: String,
    action: Option<String>,
    target: Option<String>,
    novalidate: bool,
    dirty: bool,
    restored: bool,
) -> Option<TableAttr> {
    Some(table_attr_fn(move |tx, node| {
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
                "nv-dirty".to_owned(),
                if dirty { "true" } else { "false" }.to_owned(),
            ),
            (
                "nv-draft-restored".to_owned(),
                if restored { "true" } else { "false" }.to_owned(),
            ),
        ]);
        tx.edit::<HtmlDataAttrs>(node).entries(Some(attrs));
    }))
}

#[cfg(not(feature = "web-html"))]
#[inline]
pub(crate) fn html_form_table(
    _method: String,
    _action: Option<String>,
    _target: Option<String>,
    _novalidate: bool,
    _dirty: bool,
    _restored: bool,
) -> Option<TableAttr> {
    None
}

#[cfg(feature = "web-html")]
#[derive(PartialEq, Eq)]
struct HtmlFormControlName(String);

#[cfg(feature = "web-html")]
fn write_form_control_name(
    tx: &mut nativeview_store::Transaction<'_>,
    node: nativeview_store::NodeId,
    name: &HtmlFormControlName,
) {
    tx.edit::<HtmlFormControl>(node).name(&name.0);
}

#[cfg(feature = "web-html")]
pub(crate) fn html_form_control_name(name: Option<String>) -> Option<TableAttr> {
    let name = name?;
    Some(table_attr::<HtmlFormControl, _>(
        HtmlFormControlName(name),
        write_form_control_name,
    ))
}

#[cfg(not(feature = "web-html"))]
#[inline]
pub(crate) fn html_form_control_name(_name: Option<String>) -> Option<TableAttr> {
    None
}

#[cfg(feature = "web-html")]
fn write_html_data_attrs(
    tx: &mut nativeview_store::Transaction<'_>,
    node: nativeview_store::NodeId,
    list: &DataAttrList,
) {
    tx.edit::<HtmlDataAttrs>(node).entries(Some(list.clone()));
}

#[cfg(feature = "web-html")]
pub(crate) fn html_data_attrs(pairs: Vec<(String, String)>) -> Option<TableAttr> {
    if pairs.is_empty() {
        return None;
    }
    Some(table_attr::<HtmlDataAttrs, _>(
        DataAttrList::from_pairs(pairs),
        write_html_data_attrs,
    ))
}

#[cfg(not(feature = "web-html"))]
#[inline]
pub(crate) fn html_data_attrs(_pairs: Vec<(String, String)>) -> Option<TableAttr> {
    None
}

/// `[popover]` overlay table: the popover mode derives from `overlay`'s flags
/// ([`OverlaySpec::html_popover_mode`]), never from a separate prop.
#[cfg(feature = "overlays")]
pub(crate) fn html_popover_table(
    open: bool,
    overlay: OverlaySpec,
    data_pairs: Vec<(String, String)>,
) -> TableAttr {
    #[cfg(feature = "web-html")]
    let mode = overlay.html_popover_mode();
    #[cfg(not(feature = "web-html"))]
    let _ = (open, data_pairs);
    table_attr_fn(move |tx, node| {
        #[cfg(feature = "web-html")]
        {
            tx.edit::<HtmlSemantics>(node)
                .popover(Some(mode))
                .data_nv_open(open);
        }
        overlay.apply(tx, node);
        #[cfg(feature = "web-html")]
        {
            if !data_pairs.is_empty() {
                tx.edit::<HtmlDataAttrs>(node)
                    .entries(Some(DataAttrList::from_pairs(data_pairs.clone())));
            }
        }
    })
}

#[cfg(all(test, feature = "overlays", feature = "web-html"))]
mod tests {
    use nativeview_tables::tables::OverlayLayer;
    use nativeview_web_html::{ClosedBy, PopoverMode};

    use super::OverlaySpec;
    use crate::positioning::{Placement, PositionOptions};

    fn anchored(layer: OverlayLayer) -> OverlaySpec {
        OverlaySpec::anchored(layer, "t".to_owned(), true, PositionOptions::new(Placement::Bottom))
    }

    /// The HTML popover mode is a pure function of the overlay flags, so the browser's close
    /// watcher stack mirrors `LaidOutScene::close_request_target` on every overlay kind.
    #[test]
    fn popover_mode_derives_from_overlay_flags() {
        assert_eq!(anchored(OverlayLayer::Popover).html_popover_mode(), PopoverMode::Auto);
        assert_eq!(anchored(OverlayLayer::Menu).html_popover_mode(), PopoverMode::Auto);
        assert_eq!(anchored(OverlayLayer::Tooltip).html_popover_mode(), PopoverMode::Hint);
        // A non-escapable popover is no close watcher: `Escape` passes it (light dismiss is
        // driven by the Web overlay runtime instead).
        let sticky = anchored(OverlayLayer::Popover).with_close_on_escape(false);
        assert_eq!(sticky.html_popover_mode(), PopoverMode::Manual);
        assert!(sticky.options.light_dismiss_on(sticky.layer));
        assert_eq!(anchored(OverlayLayer::Tooltip).with_close_on_escape(false).html_popover_mode(), PopoverMode::Manual);
        let toast = OverlaySpec::manual_popover(true);
        assert_eq!(toast.html_popover_mode(), PopoverMode::Manual);
        assert!(!toast.options.light_dismiss_on(toast.layer));
    }

    /// `<dialog closedby>` is a pure function of the modal's flags (no per-component match): the
    /// browser closes exactly what the runtime would, and a backdrop-only dialog is `none` and
    /// relies on the light-dismiss emulation.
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
            assert_eq!(spec.html_closed_by(), want, "backdrop={backdrop} escape={escape}");
            assert_eq!(spec.options.light_dismiss_on(spec.layer), backdrop);
        }
    }
}
