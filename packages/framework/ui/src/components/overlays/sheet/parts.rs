//! Sub-parts & geometry helpers for [`super::Sheet`]: safe-area edge masking, viewport extent
//! resolution, per-edge continuous squircle corner radii, scrim alpha scrubbing, and grab handle
//! + header builders.

use std::borrow::Cow;

use crate::parts::Rgba;
use nativeview_abi::{ColorRgba, EdgeInsets};
use nativeview_interop::traits::{ContainerSize, HostToolkit, use_trait};
use nativeview_primitives::sheet::{
    DragHandoff, PresenterEffectConfig, ResolvedSheetMorph, SheetDetent, SheetEdge,
    SheetLifecycleState, SheetObstructionContext, SheetPresenterContext, SheetSnapOutcome,
    SheetState, SheetToken,
};
pub use nativeview_primitives::sheet::{
    resolve_sheet_detents as resolve_detents, safe_edges_for_side, scrub_sheet_scrim as scrub_scrim,
};
use nativeview_reactive::{Callback, CopyProp, LocalSignal, Memo, StoredValue, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{Overlay, OverlayPresentation, Side, Transform, Visual};
use nativeview_view::{
    Modifier, ModifierList, Prop, table_effect, use_browser_viewport_alignment,
    use_display_corner_radii, use_window_safe_area_insets,
};

use super::dock::morph::apply_morph_style;
use crate::components::layout::keyboard::avoiding::{effective_bottom_inset, use_keyboard_insets};
use crate::components::layout::safe_area::SafeAreaEdges;
use nativeview_primitives::pan::{PanPhase, pan_modifier};
use crate::parts::sheet::floating::{
    apply_floating_sheet_style, effective_display_corners, effective_sheet_extent_px,
    floating_available_extent_px, keyboard_lift_for_sheet, resolve_floating_geometry,
    safari_below_icb_px, sheet_corner_defaults, sheet_safe_area_insets,
};
use crate::parts::use_is_rtl;
use crate::parts::{OverlaySpec, html_dialog_mod};
use crate::theme::{Layer, use_theme};

/// Resolves the effective layout direction for a sheet given an optional caller override.
#[inline]
pub fn resolve_layout_dir(override_dir: Option<LayoutDirection>) -> LayoutDirection {
    if use_is_rtl(override_dir) {
        LayoutDirection::Rtl
    } else {
        LayoutDirection::Ltr
    }
}

/// Returns the live viewport extent along `edge` (honoring an optional explicit override).
#[inline]
pub fn live_viewport_extent(edge: SheetEdge, override_px: Option<f32>) -> f32 {
    if let Some(v) = override_px
        && v.is_finite()
        && v > 1.0
    {
        return v;
    }
    let cs = use_trait::<ContainerSize>();
    let raw = if edge.is_vertical() {
        cs.height
    } else {
        cs.width
    };
    if raw.is_finite() && raw > 1.0 {
        raw
    } else {
        0.0
    }
}

/// Synchronizes live bottom-sheet obstruction height into an enclosing [`SheetObstructionContext`].
pub fn sync_sheet_obstruction(
    state: LocalSignal<SheetState>,
    obstruction: Option<SheetObstructionContext>,
    obstruction_token: StoredValue<Option<SheetToken>>,
    native_docked: bool,
) {
    let Some(obs) = obstruction else {
        return;
    };
    let (mounted, h) = state.with_untracked(|s| (s.is_mounted(), s.visible_obstruction_px()));
    if mounted && h > 0.0 && !native_docked {
        if let Some(tok) = obstruction_token.get() {
            obs.update(tok, h);
        } else {
            obstruction_token.set(Some(obs.register(h)));
        }
    } else if let Some(tok) = obstruction_token.try_write(Option::take).ok().flatten() {
        obs.unregister(tok);
    }
}

/// Watches an optional controlled `active_detent` prop and snaps `state` when it changes while open.
pub fn watch_active_detent(
    active_detent_copy: CopyProp<Option<usize>>,
    open_copy: CopyProp<bool>,
    state: LocalSignal<SheetState>,
    use_native_docked: impl Fn() -> bool + Copy + 'static,
    sync_presenter: impl Fn() + Copy + 'static,
    ensure_anim_loop: impl Fn() + Copy + 'static,
) {
    nativeview_reactive::create_effect(move || {
        let Some(target_idx) = active_detent_copy.get() else {
            return;
        };
        if !untrack(|| open_copy.get()) {
            return;
        }
        if state.with_untracked(|s| s.active_index() == target_idx || s.is_dragging()) {
            return;
        }
        let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
        let animate = is_live && !untrack(use_native_docked);
        state.with_mut(|s| {
            let _ = s.snap_to(target_idx, animate);
        });
        sync_presenter();
        if animate {
            ensure_anim_loop();
        }
    });
}

/// Builds the pan modifier attached to a sheet body for drag-to-dismiss / detent scrubbing.
#[allow(clippy::too_many_arguments)]
pub fn build_body_pan(
    draggable_copy: CopyProp<bool>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    inner_scroll: StoredValue<f32>,
    state: LocalSignal<SheetState>,
    body_owned: StoredValue<bool>,
    use_native_docked: impl Fn() -> bool + Copy + 'static,
    sync_presenter: impl Fn() + Copy + 'static,
    ensure_anim_loop: impl Fn() + Copy + 'static,
    apply_outcome: Callback<SheetSnapOutcome>,
) -> impl Modifier {
    pan_modifier(move |pan| {
        if !untrack(|| draggable_copy.get()) || untrack(use_native_docked) {
            body_owned.set(false);
            return;
        }
        let dir = untrack(|| resolve_layout_dir(dir_copy.get()));
        let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
        match pan.phase {
            PanPhase::Start => {
                if state.with_untracked(|s| s.is_dragging()) {
                    body_owned.set(false);
                } else {
                    body_owned.set(true);
                    state.with_mut(|s| s.begin_drag(false));
                }
            }
            PanPhase::Move if body_owned.get() && (pan.dx.abs() > 1e-3 || pan.dy.abs() > 1e-3) => {
                let scroll_off = inner_scroll.get();
                let moved = state.with_mut(|s| {
                    matches!(
                        s.update_drag_2d(dir, pan.total_dx, pan.total_dy, scroll_off),
                        DragHandoff::SheetMoved { .. }
                    )
                });
                if moved {
                    sync_presenter();
                }
            }
            PanPhase::End | PanPhase::Cancel => {
                if !body_owned.get() {
                    return;
                }
                body_owned.set(false);
                if state.with_untracked(|s| s.is_dragging()) {
                    let (vx, vy) = if pan.phase == PanPhase::End {
                        (pan.vx, pan.vy)
                    } else {
                        (0.0, 0.0)
                    };
                    let outcome = state.with_mut(|s| s.end_drag_2d(dir, vx, vy, is_live));
                    let _ = apply_outcome.try_call(outcome);
                } else if state.with_mut(|s| s.cancel_pending_drag()) {
                    sync_presenter();
                    ensure_anim_loop();
                }
            }
            _ => {}
        }
    })
}

/// Builds the dialog/backdrop overlay modifiers attached to a sheet root node.
#[allow(clippy::too_many_arguments)]
pub fn build_sheet_overlay_mods(
    open_copy: CopyProp<bool>,
    modal_copy: CopyProp<bool>,
    dismissible_copy: CopyProp<bool>,
    close_bd_copy: CopyProp<bool>,
    close_esc_copy: CopyProp<bool>,
    edge_copy: CopyProp<SheetEdge>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    prev_focus_copy: CopyProp<Option<Cow<'static, str>>>,
    presenter_eff_copy: CopyProp<Option<PresenterEffectConfig>>,
    presenter: Option<SheetPresenterContext>,
    state: LocalSignal<SheetState>,
    dialog_resync_nonce: LocalSignal<u32>,
    use_native_docked: impl Fn() -> bool + Copy + 'static,
    current_morph: impl Fn() -> Option<ResolvedSheetMorph> + Copy + 'static,
) -> ModifierList {
    let mut mods = ModifierList::new();
    let detent_pct =
        Memo::new(move || (state.with(|s| s.extent_fraction()) * 100.0).round() as u32);
    let dragging = Memo::new(move || state.with(|s| s.is_dragging()));
    let opening = Memo::new(move || state.with(|s| s.lifecycle() == SheetLifecycleState::Opening));
    mods.push(html_dialog_mod(move || {
        let _resync = dialog_resync_nonce.get();
        let theme = use_theme();
        let is_open = open_copy.get();
        let is_modal = modal_copy.get();
        let dis = dismissible_copy.get();
        let native_dk = use_native_docked();
        let dir = resolve_layout_dir(dir_copy.get());
        let edge_val = edge_copy.get();
        let side = edge_val.resolve(dir);
        let frac = detent_pct.get() as f32 / 100.0;
        let return_focus = prev_focus_copy
            .get()
            .filter(|pf| !pf.is_empty())
            .map(Cow::into_owned);
        let eff_dim = presenter_eff_copy
            .get()
            .or_else(|| presenter.map(|p| p.default_effect()))
            .map(|c| c.dim_alpha);
        let initial_scrim = ColorRgba::from(scrub_scrim(
            theme.scrim,
            state.with_untracked(|s| s.progress()),
            eff_dim,
        ));
        let mounted = is_open || state.with_untracked(|s| s.is_mounted());
        let allow_close = is_open && dis && !dragging.get();
        let allow_backdrop = allow_close && !opening.get();
        let data = vec![
            ("sheet-edge".to_owned(), edge_val.as_str().to_owned()),
            ("sheet-side".to_owned(), side.as_str().to_owned()),
            (
                "sheet-modal".to_owned(),
                if is_modal { "true" } else { "false" }.to_owned(),
            ),
            ("detent-fraction".to_owned(), format!("{frac:.2}")),
        ];
        let mut spec = if is_modal {
            OverlaySpec::modal(
                mounted,
                allow_backdrop && close_bd_copy.get(),
                allow_close && close_esc_copy.get(),
                initial_scrim,
            )
            .with_return_focus_id(return_focus)
        } else {
            OverlaySpec::non_modal_dialog(mounted, allow_close && close_esc_copy.get())
                .with_return_focus_id(return_focus)
        };
        if native_dk {
            spec = spec.with_presentation(OverlayPresentation::Native);
        }
        (mounted, spec, data)
    }));
    mods.push(table_effect(
        Prop::Derived(Box::new(move || {
            if use_native_docked() {
                return ((0.0f32, 0.0f32), 1.0f32);
            }
            if let Some(m) = current_morph() {
                if m.frame.morphing || state.with(|s| s.is_reduced_motion()) {
                    return ((0.0, 0.0), m.frame.panel_opacity);
                }
                let dir = resolve_layout_dir(dir_copy.get());
                return (state.with(|s| s.translate_xy(dir)), m.frame.panel_opacity);
            }
            let dir = resolve_layout_dir(dir_copy.get());
            state.with(|s| (s.translate_xy(dir), s.opacity()))
        })),
        |tx, node, &((tx_px, ty_px), opacity)| {
            tx.edit::<Transform>(node)
                .translate_x(tx_px)
                .translate_y(ty_px);
            tx.set(node, Visual::OPACITY, opacity);
        },
    ));
    mods.push(table_effect(
        Prop::Derived(Box::new(move || {
            if !modal_copy.get() {
                return Rgba::TRANSPARENT;
            }
            let theme = use_theme();
            let p = state.with(|s| s.progress());
            let eff_dim = presenter_eff_copy
                .get()
                .or_else(|| presenter.map(|pr| pr.default_effect()))
                .map(|c| c.dim_alpha);
            scrub_scrim(theme.scrim, p, eff_dim)
        })),
        |tx, node, &scrim_rgba| {
            tx.set(node, Overlay::BACKDROP_COLOR, scrim_rgba);
        },
    ));
    mods
}

/// Resolves the sheet container's dynamic [`TypedStyle`]: native Layer 2 fills the OS sheet VC
/// cleanly without duplicate corners/height; Layer 1 applies concentric/edge corners, floating
/// margins, optional bottom-bar offset, keyboard lift, Safari under-toolbar geometry, extent, and morph.
#[allow(clippy::too_many_arguments)]
pub fn resolve_sheet_root_style(
    edge: SheetEdge,
    dir: LayoutDirection,
    safe_mask: SafeAreaEdges,
    floating: bool,
    inset_px: Option<f32>,
    bottom_offset_px: f32,
    under_toolbar: bool,
    native_docked: bool,
    has_handle: bool,
    state: LocalSignal<SheetState>,
    nv_style: Option<&TypedStyle>,
    morph: Option<ResolvedSheetMorph>,
) -> TypedStyle {
    let theme = use_theme();
    let side = edge.resolve(dir);
    let bottom_off = if side == Side::Bottom && bottom_offset_px.is_finite() && bottom_offset_px > 0.0 {
        bottom_offset_px
    } else {
        0.0
    };
    let mut safe = sheet_safe_area_insets(safe_mask, side);
    if bottom_off > 0.0 {
        safe.bottom = 0.0;
    }
    let kb = use_keyboard_insets();
    let eff_bottom = if side == Side::Bottom {
        effective_bottom_inset(safe.bottom, kb)
    } else {
        safe.bottom
    };
    if native_docked {
        let cs = use_trait::<ContainerSize>();
        let win_safe = use_window_safe_area_insets();
        let mut s = TypedStyle::new().width_pct(100.0).max_height_pct(100.0).focus_mark_none();
        if cs.height.is_finite() && cs.height > 200.0 {
            let compact = !cs.width.is_finite()
                || cs.width <= 100.0
                || crate::theme::Breakpoint::from_width(cs.width)
                    == crate::theme::Breakpoint::Compact;
            let sheet_h = if compact {
                (cs.height - win_safe.top - 12.0).max(240.0)
            } else {
                (cs.height - win_safe.top - 48.0).clamp(320.0, 720.0)
            };
            s = s.height_px(sheet_h);
        } else {
            s = s.height_pct(100.0);
        }
        return s.merge_opt(nv_style).add_padding_insets(EdgeInsets {
            top: if has_handle {
                safe.top
            } else {
                safe.top.max(theme.spacing.md)
            },
            right: safe.right,
            bottom: eff_bottom,
            left: safe.left,
        });
    }
    let (fit_only, measured, ext, active_detent) = state.with(|s| {
        (
            s.is_fit_content_only(),
            s.has_measured_viewport(),
            s.extent_px(),
            s.active_detent(),
        )
    });
    let geom = resolve_floating_geometry(floating, inset_px);
    let browser_align = use_browser_viewport_alignment();
    let display_corners = effective_display_corners(use_display_corner_radii(), browser_align);
    let (inner_r, fallback_r) = sheet_corner_defaults(&theme, geom);
    let (kb_lifted, kb_lift_px) = keyboard_lift_for_sheet(side, geom, kb);
    let below_icb = safari_below_icb_px(side, geom, kb_lifted, browser_align, under_toolbar);
    let avail_ext = floating_available_extent_px(
        side,
        geom,
        use_trait::<ContainerSize>(),
        use_window_safe_area_insets(),
        kb_lift_px + bottom_off,
        below_icb,
    );
    let mut s = TypedStyle::new().z_index(Layer::Modal.z()).focus_mark_none();
    if let Some(avail) = avail_ext {
        s = if edge.is_vertical() {
            s.max_height_px(avail)
        } else {
            s.max_width_px(avail)
        };
    }
    if !fit_only {
        let clamp_ext = |v: f32| avail_ext.map_or(v, |a| v.min(a));
        if measured {
            let eff_ext = clamp_ext(effective_sheet_extent_px(
                side,
                geom,
                ext,
                safe,
                kb_lifted,
                browser_align,
                under_toolbar,
            ));
            s = if edge.is_vertical() {
                s.height_px(eff_ext)
            } else {
                s.width_px(eff_ext)
            };
        } else {
            // Defer pixel clamping until live viewport measurement arrives.
            s = match (edge.is_vertical(), active_detent) {
                (true, SheetDetent::Px(px)) if px.is_finite() && px > 0.0 => {
                    s.height_px(clamp_ext(effective_sheet_extent_px(
                        side,
                        geom,
                        px,
                        safe,
                        kb_lifted,
                        browser_align,
                        under_toolbar,
                    )))
                }
                (false, SheetDetent::Px(px)) if px.is_finite() && px > 0.0 => {
                    s.width_px(clamp_ext(px))
                }
                (true, d) => s.height_pct(d.fraction() * 100.0),
                (false, d) => s.width_pct(d.fraction() * 100.0),
            };
        }
    }
    let morphing = morph.is_some_and(|m| m.frame.morphing);
    s = apply_floating_sheet_style(
        s,
        nv_style,
        side,
        geom,
        safe,
        kb,
        display_corners,
        browser_align,
        under_toolbar,
        inner_r,
        fallback_r,
        morphing,
    );
    if bottom_off > 0.0 && !morphing {
        let extra = if geom.is_floating() {
            geom.edge_inset_px() + kb_lift_px
        } else {
            0.0
        };
        s = s.inset_bottom_px(bottom_off + extra);
    }
    if let Some(m) = morph
        && m.frame.morphing
    {
        s = apply_morph_style(s, side, m);
    }
    s
}
