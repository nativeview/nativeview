//! Accessible side-anchored slide-over [`Sheet`] (left or right drawer) built on native
//! `<dialog closedby="...">` + `OverlayLayer::Modal` + [`FocusTrap`] + [`use_close_latch`].
//!
//! Renders flush to the left or right viewport edge on both Web top-layer `<dialog>` and
//! Skia/Headless `LaidOutScene::overlays` with zero CSS `!important` overrides.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus_core::{use_drop, use_hook, EventHandler};
use dioxus_core_macro::Props;
use nve_abi::{FlexAlign, FlexJustify};
use nve_dioxus::prelude::*;

use crate::components::html_tables::OverlaySpec;
use crate::components::interactive::{use_instance_id, with_pressable_states};
use crate::components::layout::Separator;
use crate::components::overlay_close::use_close_latch;
use crate::shortcuts::ModalShortcutScope;
use crate::focus::{
    current_focused_id, notify_focus_scope, use_focus_scope, FocusScope, FocusTrap,
    FocusTrapAction, FocusableEntry,
};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::{use_theme, Layer};

/// Viewport edge a [`Sheet`] anchors against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SheetSide {
    #[default]
    Left,
    Right,
}

impl SheetSide {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

#[derive(Default)]
struct SheetTrapCleanup {
    active: bool,
    previous_focus: Option<String>,
    active_focus: Option<String>,
}

/// Accessible side-anchored modal sheet/drawer (`Left` or `Right`) sharing top-layer `<dialog>`
/// semantics on Web and [`FocusTrap`] + `OverlayLayer::Modal` on Skia/Headless.
#[component]
pub fn Sheet(
    open: bool,
    #[props(default)] side: SheetSide,
    #[props(default = 300.0)] width_px: f32,
    #[props(default)] id: Option<String>,
    #[props(default)] title: Option<String>,
    #[props(default)] close_label: Option<String>,
    #[props(default)] close_accessibility_label: Option<String>,
    #[props(default)] close_test_id: Option<String>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] focusable_ids: Vec<String>,
    #[props(default)] previous_focus: Option<String>,
    #[props(default = true)] close_on_escape: bool,
    #[props(default = true)] close_on_backdrop: bool,
    #[props(default)] test_id: Option<String>,
    #[props(default)] on_open_change: Option<EventHandler<bool>>,
    #[props(default)] on_close: Option<EventHandler<()>>,
    #[props(default)] on_focus_change: Option<EventHandler<Option<String>>>,
    #[props(default)] nve_style: Option<TypedStyle>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let base_id = use_instance_id("nve-sheet", test_id.as_deref());
    let focus_scope: Option<Signal<FocusScope>> = use_hook(use_focus_scope);
    let cleanup = use_hook(|| Rc::new(RefCell::new(SheetTrapCleanup::default())));
    let mut trap = use_signal(|| {
        FocusTrap::from_ids(focusable_ids.iter().cloned()).with_close_on_escape(close_on_escape)
    });
    let latch = use_close_latch(open);

    let cleanup_drop = Rc::clone(&cleanup);
    use_drop(move || {
        let mut c = cleanup_drop.borrow_mut();
        if !c.active {
            return;
        }
        c.active = false;
        let prev = c.previous_focus.take();
        let active_id = c.active_focus.take();
        drop(c);
        if let Some(mut scope_sig) = focus_scope
            && let Ok(mut scope) = scope_sig.try_write()
        {
            if let Some(prev_id) = prev {
                scope.register(&prev_id);
                scope.focus(&prev_id);
            } else if let Some(aid) = active_id
                && scope.active() == Some(aid.as_str())
            {
                scope.blur();
            }
        }
    });

    {
        let needs_sync = {
            let t = trap.peek();
            let existing = t.scope().items();
            existing.len() != focusable_ids.len()
                || existing
                    .iter()
                    .zip(focusable_ids.iter())
                    .any(|(entry, fid)| entry.disabled || entry.id != *fid)
        };
        if needs_sync {
            let mut t = trap.write_unchecked();
            t.scope_mut().set_items(
                focusable_ids
                    .iter()
                    .cloned()
                    .map(FocusableEntry::new)
                    .collect(),
            );
        }
    }

    if latch.opened {
        let prev = previous_focus.clone().or_else(current_focused_id);
        let initial_focus = {
            let mut t = trap.write_unchecked();
            t.activate(prev.clone()).map(str::to_owned)
        };
        {
            let mut c = cleanup.borrow_mut();
            c.active = true;
            c.previous_focus = prev;
            c.active_focus = initial_focus.clone();
        }
        if let Some(ref fid) = initial_focus {
            notify_focus_scope(fid);
        }
        if let Some(handler) = on_focus_change {
            handler.call(initial_focus);
        }
    } else if latch.closed && trap.peek().is_open() {
        let restored = {
            let mut t = trap.write_unchecked();
            t.deactivate()
        };
        {
            let mut c = cleanup.borrow_mut();
            c.active = false;
            c.previous_focus = None;
            c.active_focus = None;
        }
        if let Some(ref fid) = restored {
            notify_focus_scope(fid);
        }
        if let Some(handler) = on_focus_change {
            handler.call(restored);
        }
    }

    if !open {
        return rsx! {};
    }

    let dialog_id = id
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&base_id)
        .to_owned();
    let title_id = title.as_ref().map(|_| format!("{base_id}-title"));
    let scroll_id = format!("{base_id}-scroll");
    let resolved_close_tid = close_test_id.unwrap_or_else(|| format!("{base_id}-close"));
    let closedby = match (close_on_backdrop, close_on_escape) {
        (true, true) => "any",
        (false, true) => "closerequest",
        _ => "none",
    };

    let clamped_width = if width_px.is_finite() && width_px > 0.0 {
        width_px
    } else {
        300.0
    };
    let mut sheet_style = TypedStyle::new()
        .position_fixed()
        .inset_top_px(0.0)
        .inset_bottom_px(0.0)
        .width_px(clamped_width)
        .max_width_pct(88.0)
        .height_pct(100.0)
        .flex_col()
        .z_index(Layer::Modal.z())
        .surface(TypedSurfaceStyle {
            background: theme.surface.overlay,
            border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 },
            border_color: theme.border.default,
            border_radius: 0.0,
            opacity: 1.0,
            box_shadow: theme.elevation.modal,
        });
    sheet_style = match side {
        SheetSide::Left => sheet_style.inset_left_px(0.0),
        SheetSide::Right => sheet_style.inset_right_px(0.0),
    }
    .merge_opt(nve_style.as_ref());

    let header_style = TypedStyle::new()
        .width_pct(100.0)
        .flex_shrink(0.0)
        .flex_row()
        .flex_wrap(FlexWrap::Wrap)
        .justify_content(FlexJustify::SpaceBetween)
        .align_items(FlexAlign::Center)
        .gap(theme.spacing.xs)
        .padding_xy(theme.spacing.lg, theme.spacing.md);

    let title_style = TypedStyle::new()
        .flex_shrink(1.0)
        .min_width_px(0.0)
        .overflow_wrap(OverflowWrap::BreakWord)
        .line_height_ratio(theme.typography.ui.line_height)
        .text_style(TypedTextStyle {
            color: theme.text.primary,
            font_size: theme.typography.ui.size,
            font_weight: 700,
            text_align: TextAlign::Left,
            opacity: 1.0,
        });

    let close_style = with_pressable_states(
        TypedStyle::new()
            .flex_shrink(0.0)
            .min_height_px(theme.scaled_control_px(30.0))
            .padding_xy(theme.spacing.sm, theme.spacing.xs)
            .justify_content(FlexJustify::Center)
            .align_items(FlexAlign::Center)
            .surface(TypedSurfaceStyle {
                background: theme.surface.subtle,
                border_width: 1.0,
                border_color: theme.border.default,
                border_radius: theme.radius.md,
                opacity: 1.0,
                box_shadow: None,
            }),
        &theme,
        theme.surface.subtle,
        false,
    );
    let close_text_style = TypedStyle::new()
        .line_height_ratio(theme.typography.label.line_height)
        .text_style(TypedTextStyle {
            color: theme.text.secondary,
            font_size: theme.typography.label.size,
            font_weight: 600,
            text_align: TextAlign::Center,
            opacity: 1.0,
        });

    let scroll_style = TypedStyle::new()
        .flex_grow(1.0)
        .flex_shrink(1.0)
        .min_height_px(0.0)
        .width_pct(100.0)
        .flex_col();

    let dismiss = move || -> bool {
        if !latch.is_open() {
            return false;
        }
        let _ = latch.close(on_open_change);
        if let Some(handler) = on_close {
            handler.call(());
        }
        true
    };

    let active_focus = trap.read().active().map(str::to_owned);
    let mut sheet_data = vec![("sheet-side".to_owned(), side.as_str().to_owned())];
    if let Some(ref pf) = previous_focus
        && !pf.is_empty()
    {
        sheet_data.push(("nve-return-focus".to_owned(), pf.clone()));
    }
    let sheet_table = super::html_tables::html_dialog_table(
        open,
        closedby.to_owned(),
        OverlaySpec::modal(open, close_on_backdrop),
        sheet_data,
    );
    let cleanup_key = Rc::clone(&cleanup);
    let has_header = title.is_some() || close_label.is_some();

    rsx! {
        ModalShortcutScope {
            open,
            close_on_escape,
            on_escape: move |()| {
                let _ = dismiss();
            },
            view {
            id: "{dialog_id}",
            test_id: "{base_id}",
            nve_table: sheet_table,
            accessibility_role: "dialog",
            accessibility_label: accessibility_label,
            aria_modal: "true",
            aria_labelledby: title_id.clone(),
            aria_controls: active_focus,
            tab_index: -1,
            nve_style: sheet_style,
            onpress: move |ev: PressEvent| ev.stop_propagation(),
            onclose: move |_: CustomEvent| {
                let _ = dismiss();
            },
            onkeydown: move |ev: KeyEvent| {
                if !latch.is_open() {
                    return;
                }
                let data = ev.data();
                match data.key.as_str() {
                    "Escape" | "Esc" if close_on_escape => {
                        if dismiss() {
                            ev.stop_propagation();
                        }
                    }
                    "Tab" => {
                        if let FocusTrapAction::FocusChanged(next_id) =
                            trap.write().handle_key(&data.key, data.shift)
                        {
                            ev.stop_propagation();
                            cleanup_key.borrow_mut().active_focus = Some(next_id.clone());
                            notify_focus_scope(&next_id);
                            if let Some(handler) = on_focus_change {
                                handler.call(Some(next_id));
                            }
                        }
                    }
                    _ => {}
                }
            },
            if has_header {
                view {
                    nve_style: header_style,
                    if let Some(ref heading) = title {
                        text {
                            id: title_id.clone(),
                            test_id: title_id.clone(),
                            nve_style: title_style,
                            "{heading}"
                        }
                    } else {
                        view {}
                    }
                    if let Some(ref close_txt) = close_label {
                        {
                            let close_a11y = close_accessibility_label
                                .clone()
                                .unwrap_or_else(|| close_txt.clone());
                            rsx! {
                                pressable {
                                    test_id: "{resolved_close_tid}",
                                    accessibility_role: "button",
                                    accessibility_label: "{close_a11y}",
                                    tab_index: 0,
                                    nve_style: close_style,
                                    onpress: move |_| {
                                        let _ = dismiss();
                                    },
                                    onkeydown: move |ev: KeyEvent| {
                                        #[cfg(not(target_arch = "wasm32"))]
                                        {
                                            let key_data = ev.data();
                                            if !key_data.is_composing
                                                && !key_data.meta
                                                && !key_data.ctrl
                                                && !key_data.alt
                                                && matches!(key_data.key.as_str(), "Enter" | " " | "Space")
                                                && dismiss()
                                            {
                                                ev.stop_propagation();
                                            }
                                        }
                                        #[cfg(target_arch = "wasm32")]
                                        {
                                            let _ = ev;
                                        }
                                    },
                                    text {
                                        nve_style: close_text_style,
                                        "{close_txt}"
                                    }
                                }
                            }
                        }
                    }
                }
                Separator {}
            }
            scrollview {
                test_id: "{scroll_id}",
                nve_style: scroll_style,
                {children}
            }
        }
        }
    }
}

#[cfg(test)]
mod tests {
    use nve_abi::{EventBatchBuf, EventFlags, FrameId, NodeId, SurfaceId, TimestampUs};
    use nve_backend_headless::HeadlessBackend;
    use nve_backend_web::WebBackend;
    use nve_dioxus::dioxus_elements::backend::StoreBackend;
    use nve_dioxus::DioxusSurface;
    use nve_dioxus::prelude::*;
    use nve_store::Length;
    use nve_tables::tables::{
        Accessibility, DebugId, Layout, Overlay, OverlayFlags, OverlayLayer, Position,
    };
    use nve_web_html_web::register_web_html_systems;

    use super::{Sheet, SheetSide};
    use crate::theme::{AppBrand, Polarity, Theme, ThemeProvider};

    fn find_by_tid(store: &nve_store::NodeStore, tid: &str) -> Option<NodeId> {
        let mut stack = vec![NodeId::ROOT];
        while let Some(id) = stack.pop() {
            if id != NodeId::ROOT
                && let Some(d) = store.try_row::<DebugId>(id)
                && d.test_id() == tid
            {
                return Some(id);
            }
            stack.extend_from_slice(store.children(id));
        }
        None
    }

    #[test]
    fn sheet_emits_fixed_side_anchored_modal_dialog_and_closes_on_escape() {
        #[component]
        fn Harness() -> Element {
            let mut open = use_signal(|| true);
            rsx! {
                ThemeProvider {
                    theme: Theme::preset(Polarity::Dark, AppBrand::Docs),
                    Sheet {
                        open: open(),
                        side: SheetSide::Left,
                        width_px: 300.0,
                        title: Some("Navigation".to_owned()),
                        close_label: Some("Close".to_owned()),
                        test_id: Some("test-sheet".to_owned()),
                        on_close: move |_| open.set(false),
                        text { "Drawer content" }
                    }
                }
            }
        }

        let mut surface = DioxusSurface::new(SurfaceId::ROOT, Harness);
        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();

        let sheet_id = find_by_tid(surface.store(), "test-sheet").expect("sheet mounted");
        let layout = surface.store().try_row::<Layout>(sheet_id).expect("layout row");
        assert_eq!(layout.position(), Position::Fixed);
        assert_eq!(layout.inset_top(), Length::points(0.0));
        assert_eq!(layout.inset_bottom(), Length::points(0.0));
        assert_eq!(layout.inset_left(), Length::points(0.0));
        assert!(layout.inset_right().is_auto());
        assert_eq!(layout.width(), Length::points(300.0));
        assert_eq!(layout.max_width(), Length::percent(88.0));
        assert_eq!(layout.height(), Length::percent(100.0));

        let ov = surface.store().try_row::<Overlay>(sheet_id).expect("overlay row");
        assert_eq!(ov.layer(), OverlayLayer::Modal);
        assert!(ov.options().contains(OverlayFlags::OPEN));
        assert!(ov.options().contains(OverlayFlags::BACKDROP_SCRIM));

        let mut web = WebBackend::new();
        register_web_html_systems(web.table_registry_mut());
        web.commit(surface.store(), surface.last_changes()).unwrap();
        let ssr = web.render_ssr(surface.store());
        assert!(ssr.html.contains("<dialog "), "expected semantic <dialog>: {}", ssr.html);
        assert!(ssr.html.contains("closedby=\"any\""), "expected closedby=any: {}", ssr.html);
        assert!(ssr.html.contains("data-sheet-side=\"left\""), "expected side attr: {}", ssr.html);
        assert!(!ssr.style_css.contains("inset:16px;margin:auto;"), "side sheet must not get centered modal fallback");

        let close_btn = find_by_tid(surface.store(), "test-sheet-close").expect("close button");
        let close_a11y = surface
            .store()
            .try_row::<Accessibility>(close_btn)
            .expect("close a11y");
        assert_eq!(close_a11y.label(), "Close");

        let mut batch = EventBatchBuf::new();
        batch.push_key_down(
            SurfaceId::ROOT,
            sheet_id,
            TimestampUs(1000),
            "Escape",
            "Escape",
            EventFlags::EMPTY,
            27,
        );
        assert!(surface.dispatch_events(batch.as_validated()));
        surface.commit_to(FrameId(2), &mut headless).unwrap();
        assert!(find_by_tid(surface.store(), "test-sheet").is_none());
    }

    #[test]
    fn sheet_close_button_supports_custom_a11y_label_and_enter_keydown() {
        #[component]
        fn Harness() -> Element {
            let mut open = use_signal(|| true);
            rsx! {
                ThemeProvider {
                    theme: Theme::preset(Polarity::Dark, AppBrand::Docs),
                    Sheet {
                        open: open(),
                        side: SheetSide::Right,
                        close_label: Some("×".to_owned()),
                        close_accessibility_label: Some("Dismiss navigation drawer".to_owned()),
                        test_id: Some("right-sheet".to_owned()),
                        on_close: move |_| open.set(false),
                        text { "Right drawer" }
                    }
                }
            }
        }

        let mut surface = DioxusSurface::new(SurfaceId::ROOT, Harness);
        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();

        let close_btn = find_by_tid(surface.store(), "right-sheet-close").expect("close btn");
        let close_a11y = surface
            .store()
            .try_row::<Accessibility>(close_btn)
            .expect("close a11y");
        assert_eq!(close_a11y.label(), "Dismiss navigation drawer");

        let mut batch = EventBatchBuf::new();
        batch.push_key_down(
            SurfaceId::ROOT,
            close_btn,
            TimestampUs(2000),
            "Enter",
            "Enter",
            EventFlags::EMPTY,
            13,
        );
        assert!(surface.dispatch_events(batch.as_validated()));
        surface.commit_to(FrameId(2), &mut headless).unwrap();
        assert!(find_by_tid(surface.store(), "right-sheet").is_none());
    }

    #[test]
    fn dialog_keep_mounted_clearing_previous_focus_detaches_return_focus_attr() {
        use crate::components::overlays::Dialog;
        use nve_web_html::HtmlDataAttrs;

        #[component]
        fn Harness() -> Element {
            let mut prev = use_signal(|| Some("trigger-btn".to_owned()));
            rsx! {
                ThemeProvider {
                    theme: Theme::preset(Polarity::Dark, AppBrand::Docs),
                    pressable {
                        test_id: "clear-prev",
                        onpress: move |_| prev.set(None),
                        text { "Clear" }
                    }
                    Dialog {
                        open: true,
                        keep_mounted: true,
                        previous_focus: prev(),
                        test_id: Some("km-dialog".to_owned()),
                        text { "Body" }
                    }
                }
            }
        }

        let mut surface = DioxusSurface::new(SurfaceId::ROOT, Harness);
        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();

        let dlg = find_by_tid(surface.store(), "km-dialog").expect("dialog");
        assert!(surface.store().has::<HtmlDataAttrs>(dlg));

        let clear_btn = find_by_tid(surface.store(), "clear-prev").expect("clear-prev");
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, clear_btn, TimestampUs(100), 1.0, 1.0);
        assert!(surface.dispatch_events(batch.as_validated()));
        surface.commit_to(FrameId(2), &mut headless).unwrap();

        let dlg = find_by_tid(surface.store(), "km-dialog").expect("dialog still mounted");
        assert!(
            !surface.store().has::<HtmlDataAttrs>(dlg),
            "clearing previous_focus on keep_mounted Dialog must detach HtmlDataAttrs"
        );
    }
}
