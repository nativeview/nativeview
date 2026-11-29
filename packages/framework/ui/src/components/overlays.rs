//! Accessible overlay components: [`Dialog`] / [`Modal`], [`Popover`], [`Tooltip`],
//! and re-exported [`DropdownMenu`] / [`MenuItem`].

use std::cell::RefCell;
use std::rc::Rc;

use dioxus_core::{use_drop, use_hook, EventHandler};
use dioxus_core_macro::Props;
use nve_abi::{FlexAlign, FlexJustify};
use nve_dioxus::prelude::*;
use nve_tables::tables::OverlayLayer;

pub use crate::components::dropdown::{DropdownMenu, MenuItem};
use crate::components::html_tables::OverlaySpec;
use crate::components::interactive::{use_instance_id, with_pressable_states};
use crate::components::overlay_close::use_close_latch;
pub use crate::components::tooltip::Tooltip;
use crate::focus::{
    current_focused_id, notify_focus_scope, use_focus_scope, FocusScope, FocusTrap,
    FocusTrapAction, FocusableEntry,
};
use crate::positioning::{
    compute_overlay_position, ComputedPosition, PositionOptions, Rect, Size, Viewport,
};
use crate::shortcuts::ModalShortcutScope;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::{use_theme, Layer};

#[derive(Default)]
struct DialogTrapCleanup {
    active: bool,
    previous_focus: Option<String>,
    active_focus: Option<String>,
}

#[inline]
pub(crate) fn resolve_anchored_position(
    anchor_rect: Option<Rect>,
    overlay_size: Option<Size>,
    viewport: Option<Viewport>,
    position_options: Option<PositionOptions>,
    default_size: Size,
) -> Option<ComputedPosition> {
    let (anchor, vp) = (anchor_rect?, viewport?);
    let size = overlay_size.unwrap_or(default_size);
    let opts = position_options.unwrap_or_default();
    Some(compute_overlay_position(anchor, size, vp, &opts))
}

/// Accessible modal dialog emitting native HTML5 `<dialog closedby="...">` + Invoker Commands
/// (`<button command="show-modal" commandfor="...">` / `<button command="close" commandfor="...">`)
/// on Web while preserving native Skia/Headless [`FocusTrap`] (`Tab`/`Shift+Tab` wrap-around +
/// focus restoration), `Escape` dismissal, and backdrop scrim dismissal.
#[component]
pub fn Dialog(
    open: bool,
    #[props(default)] id: Option<String>,
    #[props(default)] title: Option<String>,
    #[props(default)] description: Option<String>,
    #[props(default)] trigger_label: Option<String>,
    #[props(default)] close_label: Option<String>,
    #[props(default)] keep_mounted: bool,
    #[props(default)] focusable_ids: Vec<String>,
    #[props(default)] previous_focus: Option<String>,
    #[props(default = true)] close_on_escape: bool,
    #[props(default = true)] close_on_backdrop: bool,
    #[props(default)] on_open_change: Option<EventHandler<bool>>,
    #[props(default)] on_close: Option<EventHandler<()>>,
    #[props(default)] on_focus_change: Option<EventHandler<Option<String>>>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let base_id = use_instance_id("nve-dialog", test_id.as_deref());
    let focus_scope: Option<Signal<FocusScope>> = use_hook(use_focus_scope);
    let cleanup = use_hook(|| Rc::new(RefCell::new(DialogTrapCleanup::default())));
    let mut trap = use_signal(|| {
        FocusTrap::from_ids(focusable_ids.iter().cloned()).with_close_on_escape(close_on_escape)
    });
    let latch = use_close_latch(open);

    // Release active focus-trap state if the dialog unmounts while open (Pass-4 P2-1).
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

    // Sync focusable items only when changed (zero steady-state Vec/String allocations).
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

    let has_invoker = trigger_label.is_some();
    if !open && !has_invoker && !keep_mounted {
        return rsx! {};
    }

    let dialog_id = id
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&base_id)
        .to_owned();
    let trigger_id = format!("{base_id}-trigger");
    let close_btn_id = format!("{base_id}-close");
    let title_id = title.as_ref().map(|_| format!("{base_id}-title"));
    let desc_id = description.as_ref().map(|_| format!("{base_id}-description"));
    let closedby = match (close_on_backdrop, close_on_escape) {
        (true, true) => "any",
        (false, true) => "closerequest",
        _ => "none",
    };

    let trigger_style = with_pressable_states(
        TypedStyle::new()
            .flex_shrink(0.0)
            .min_width_px(0.0)
            .min_height_px(theme.scaled_control_px(36.0))
            .padding_xy(theme.spacing.md, theme.spacing.sm)
            .justify_content(FlexJustify::Center)
            .align_items(FlexAlign::Center)
            .surface(TypedSurfaceStyle {
                background: theme.surface.base,
                border_width: 1.0,
                border_color: theme.border.default,
                border_radius: theme.radius.md,
                opacity: 1.0,
                box_shadow: None,
            }),
        &theme,
        theme.surface.base,
        false,
    );
    let trigger_text_style = TypedStyle::new()
        .flex_shrink(1.0)
        .min_width_px(0.0)
        .line_height_ratio(theme.typography.body.line_height)
        .text_style(TypedTextStyle {
            color: theme.text.primary,
            font_size: theme.typography.body.size,
            font_weight: 500,
            text_align: TextAlign::Center,
            opacity: 1.0,
        });

    let is_compact = matches!(
        nve_dioxus::traits::use_trait::<nve_dioxus::traits::SizeClass>(),
        nve_dioxus::traits::SizeClass::Compact
    );
    let mut panel_style = TypedStyle::new()
        .flex_col()
        .max_width_px(520.0)
        .max_height_pct(90.0)
        .overflow_y(Overflow::Auto)
        .overflow_wrap(OverflowWrap::BreakWord)
        .padding(theme.spacing.xl)
        .gap(theme.spacing.md)
        .z_index(Layer::Modal.z() + 1)
        .surface(TypedSurfaceStyle {
            background: theme.surface.overlay,
            border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 },
            border_color: theme.border.default,
            border_radius: theme.radius.lg,
            opacity: 1.0,
            box_shadow: theme.elevation.overlay,
        });
    panel_style = if is_compact {
        panel_style.min_width_px(0.0).width_pct(92.0)
    } else {
        panel_style.min_width_px(260.0)
    }
    .merge_opt(nve_style.as_ref());

    let title_style = TypedStyle::new()
        .min_width_px(0.0)
        .overflow_wrap(OverflowWrap::BreakWord)
        .line_height_ratio(theme.typography.title.line_height)
        .text_style(TypedTextStyle {
            color: theme.text.primary,
            font_size: theme.typography.title.size,
            font_weight: 700,
            text_align: TextAlign::Left,
            opacity: 1.0,
        });

    let desc_style = TypedStyle::new()
        .min_width_px(0.0)
        .overflow_wrap(OverflowWrap::BreakWord)
        .line_height_ratio(theme.typography.ui.line_height)
        .text_style(TypedTextStyle {
            color: theme.text.secondary,
            font_size: theme.typography.ui.size,
            font_weight: 400,
            text_align: TextAlign::Left,
            opacity: 1.0,
        });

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
    let controlled = on_open_change.is_some();
    let mut dialog_data = Vec::new();
    if let Some(ref pf) = previous_focus
        && !pf.is_empty()
    {
        dialog_data.push(("nve-return-focus".to_owned(), pf.clone()));
    }
    let dialog_table = super::html_tables::html_dialog_table(
        open,
        closedby.to_owned(),
        OverlaySpec::modal(open, close_on_backdrop),
        dialog_data,
    );
    let close_invoker = super::html_tables::html_invoker_table(
        Some("button".to_owned()),
        None,
        None,
        (!controlled).then(|| "close".to_owned()),
        (!controlled).then(|| dialog_id.clone()),
        None,
        None,
    );
    let trigger_invoker = super::html_tables::html_invoker_table(
        Some("button".to_owned()),
        None,
        None,
        (!controlled).then(|| "show-modal".to_owned()),
        (!controlled).then(|| dialog_id.clone()),
        None,
        None,
    );
    let cleanup_key = Rc::clone(&cleanup);

    let dialog_el = rsx! {
        ModalShortcutScope {
            open,
            close_on_escape,
            on_escape: move |()| {
                let _ = dismiss();
            },
            view {
            id: "{dialog_id}",
            test_id: "{base_id}",
            nve_table: dialog_table,
            accessibility_role: "dialog",
            accessibility_label: accessibility_label,
            aria_modal: "true",
            aria_labelledby: title_id.clone(),
            aria_describedby: desc_id.clone(),
            aria_controls: active_focus,
            tab_index: -1,
            nve_style: panel_style,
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
            if let Some(ref heading) = title {
                text {
                    id: title_id.clone(),
                    test_id: title_id.clone(),
                    nve_style: title_style,
                    "{heading}"
                }
            }
            if let Some(ref desc) = description {
                text {
                    id: desc_id.clone(),
                    test_id: desc_id.clone(),
                    nve_style: desc_style,
                    "{desc}"
                }
            }
            {children}
            if let Some(ref close_txt) = close_label {
                button {
                    test_id: "{close_btn_id}",
                    nve_table: close_invoker,
                    accessibility_role: "button",
                    tab_index: 0,
                    nve_style: trigger_style.clone(),
                    onpress: move |_| {
                        let _ = dismiss();
                    },
                    text {
                        nve_style: trigger_text_style.clone(),
                        "{close_txt}"
                    }
                }
            }
        }
        }
    };

    if has_invoker || keep_mounted {
        return rsx! {
            view {
                if let Some(ref trig) = trigger_label {
                    button {
                        id: "{trigger_id}",
                        test_id: "{trigger_id}",
                        nve_table: trigger_invoker,
                        accessibility_role: "button",
                        tab_index: 0,
                        nve_style: trigger_style,
                        onpress: move |_| {
                            if let Some(handler) = on_open_change {
                                handler.call(true);
                            }
                        },
                        text {
                            nve_style: trigger_text_style,
                            "{trig}"
                        }
                    }
                }
                {dialog_el}
            }
        };
    }

    // Native top-layer modal (`OverlayLayer::Modal` + `<dialog>` `::backdrop` on Web,
    // `LaidOutScene::overlays` scrim + hit-block on Skia) — zero in-flow backdrop wrapper!
    dialog_el
}

/// Alias for [`Dialog`] supporting modal dialog ergonomics (`Modal { open: ... }`).
pub use Dialog as Modal;
pub use DialogProps as ModalProps;

/// Accessible anchored popover (`aria-expanded`, `aria-controls`, `Escape` dismiss) with
/// optional collision-flipping positioning via [`compute_overlay_position`].
#[component]
pub fn Popover(
    open: bool,
    trigger_label: String,
    #[props(default)] on_open_change: Option<EventHandler<bool>>,
    #[props(default = true)] close_on_escape: bool,
    #[props(default = "auto".to_owned())] popover_mode: String,
    #[props(default)] keep_mounted: bool,
    #[props(default)] anchor_rect: Option<Rect>,
    #[props(default)] overlay_size: Option<Size>,
    #[props(default)] viewport: Option<Viewport>,
    #[props(default)] position_options: Option<PositionOptions>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let latch = use_close_latch(open);

    let base_id = use_instance_id("nve-popover", test_id.as_deref());
    let trigger_id = format!("{base_id}-trigger");
    let content_id = format!("{base_id}-content");

    let resolved_opts = position_options.unwrap_or_default();
    let est_scale = theme.text_scale.clamp(1.0, 2.5);
    let computed = resolve_anchored_position(
        anchor_rect,
        overlay_size,
        viewport,
        Some(resolved_opts.clone()),
        Size::new(240.0 * est_scale, 140.0 * est_scale),
    );

    let wrap_style = TypedStyle::new()
        .flex_col()
        .gap(theme.spacing.xs)
        .merge_opt(nve_style.as_ref());

    let trigger_style = with_pressable_states(
        TypedStyle::new()
            .min_width_px(0.0)
            .min_height_px(theme.scaled_control_px(36.0))
            .padding_xy(theme.spacing.md, theme.spacing.sm)
            .justify_content(FlexJustify::Center)
            .align_items(FlexAlign::Center)
            .surface(TypedSurfaceStyle {
                background: theme.surface.base,
                border_width: 1.0,
                border_color: theme.border.default,
                border_radius: theme.radius.md,
                opacity: 1.0,
                box_shadow: None,
            }),
        &theme,
        theme.surface.base,
        false,
    );

    let trigger_text_style = TypedStyle::new()
        .flex_shrink(1.0)
        .min_width_px(0.0)
        .line_height_ratio(theme.typography.body.line_height)
        .text_style(TypedTextStyle {
            color: theme.text.primary,
            font_size: theme.typography.body.size,
            font_weight: 500,
            text_align: TextAlign::Center,
            opacity: 1.0,
        });

    let mut panel_style = TypedStyle::new()
        .flex_col()
        .min_width_px(180.0)
        .max_width_pct(100.0)
        .max_height_pct(85.0)
        .overflow_y(Overflow::Auto)
        .overflow_wrap(OverflowWrap::BreakWord)
        .padding(theme.spacing.md)
        .gap(theme.spacing.sm)
        .z_index(Layer::Popover.z())
        .surface(TypedSurfaceStyle {
            background: theme.surface.overlay,
            border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 },
            border_color: theme.border.default,
            border_radius: theme.radius.md,
            opacity: 1.0,
            box_shadow: theme.elevation.overlay,
        });
    if let Some(pos) = computed {
        if let Some(mw) = pos.max_width {
            panel_style = panel_style.max_width_px(mw);
        }
        if let Some(mh) = pos.max_height {
            panel_style = panel_style.max_height_px(mh);
        }
    }

    let pos_placement = computed
        .map(|p| p.placement.to_string())
        .unwrap_or_else(|| resolved_opts.placement.to_string());
    let pos_x = computed.map(|p| format!("{:.2}", p.x));
    let pos_y = computed.map(|p| format!("{:.2}", p.y));
    let pos_flipped = computed.map(|p| if p.flipped { "true" } else { "false" }.to_owned());
    let pos_shifted = computed.map(|p| if p.shifted { "true" } else { "false" }.to_owned());
    let pos_arrow_x = computed.and_then(|p| p.arrow_x).map(|v| format!("{v:.2}"));
    let pos_arrow_y = computed.and_then(|p| p.arrow_y).map(|v| format!("{v:.2}"));

    let aria_expanded = if open { "true" } else { "false" };
    let controlled = on_open_change.is_some();

    let popover_trigger_invoker = super::html_tables::html_invoker_table(
        Some("button".to_owned()),
        None,
        None,
        (!controlled).then(|| "toggle-popover".to_owned()),
        (!controlled).then(|| content_id.clone()),
        (!controlled).then(|| content_id.clone()),
        (!controlled).then(|| "toggle".to_owned()),
    );
    let mut popover_data = vec![("placement".to_owned(), pos_placement)];
    if let Some(ref x) = pos_x {
        popover_data.push(("x".to_owned(), x.clone()));
    }
    if let Some(ref y) = pos_y {
        popover_data.push(("y".to_owned(), y.clone()));
    }
    if let Some(ref f) = pos_flipped {
        popover_data.push(("flipped".to_owned(), f.clone()));
    }
    if let Some(ref s) = pos_shifted {
        popover_data.push(("shifted".to_owned(), s.clone()));
    }
    if let Some(ref ax) = pos_arrow_x {
        popover_data.push(("arrow-x".to_owned(), ax.clone()));
    }
    if let Some(ref ay) = pos_arrow_y {
        popover_data.push(("arrow-y".to_owned(), ay.clone()));
    }
    let is_manual_popover = popover_mode.trim().eq_ignore_ascii_case("manual");
    let popover_table = super::html_tables::html_popover_table(
        popover_mode.to_owned(),
        open,
        OverlaySpec::anchored(OverlayLayer::Popover, trigger_id.clone(), open, resolved_opts)
            .with_manual(is_manual_popover),
        popover_data,
    );

    rsx! {
        view {
            test_id: "{base_id}",
            nve_style: wrap_style,
            pressable {
                id: "{trigger_id}",
                test_id: "{trigger_id}",
                nve_table: popover_trigger_invoker,
                accessibility_role: "button",
                aria_expanded: "{aria_expanded}",
                aria_controls: "{content_id}",
                tab_index: 0,
                nve_style: trigger_style,
                onpress: move |_| latch.toggle(on_open_change),
                onkeydown: move |ev: KeyEvent| {
                    match ev.data().key.as_str() {
                        "Escape" | "Esc" if close_on_escape => {
                            latch.close_on_escape(&ev, on_open_change);
                        }
                        "Enter" | " " | "Space" => {
                            ev.stop_propagation();
                            latch.toggle(on_open_change);
                        }
                        _ => {}
                    }
                },
                text {
                    nve_style: trigger_text_style,
                    "{trigger_label}"
                }
            }
            if open || keep_mounted {
                view {
                    id: "{content_id}",
                    test_id: "{content_id}",
                    nve_table: popover_table,
                    accessibility_role: "dialog",
                    tab_index: -1,
                    nve_style: panel_style,
                    // Native light dismiss / `Esc` / `popovertargetaction=hide` (target-only).
                    onclose: move |_: CustomEvent| {
                        let _ = latch.close(on_open_change);
                    },
                    onkeydown: move |ev: KeyEvent| {
                        if close_on_escape {
                            latch.close_on_escape(&ev, on_open_change);
                        }
                    },
                    {children}
                }
            }
        }
    }
}
