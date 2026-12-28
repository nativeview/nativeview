//! Accessible interactive [`PrintPreview`] component rendering a [`PaginatedDocument`] with
//! page navigation, keyboard shortcuts (`PageUp`/`PageDown`/`ArrowLeft`/`ArrowRight`/`+`/`-`),
//! zoom scaling, aligned/monospaced/clipped vector primitives, and polite live status updates.

use std::rc::Rc;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_reactive::{LocalSignal, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole, TextAlign};
use nativeview_view::{
    AnyView, AriaProps, Match, ModifierList, Node, OptProp, OptTextProp, Prop, Text, View,
    component,
};

use crate::components::document::types::{
    PagePrimitive, PageTextAlign, PaginatedDocument, PaginatedPage, PdfFont, finite_non_neg,
    finite_pos,
};
use crate::components::interactive::InteractionProps;
use crate::parts::compact_toolbar_button;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;

const MIN_PREVIEW_ZOOM: f32 = 0.5;
const MAX_PREVIEW_ZOOM: f32 = 1.5;
const ZOOM_STEP: f32 = 0.25;
const ZOOM_EPS: f32 = 1e-4;

#[inline]
fn clean_coord(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

fn render_sheet(page: &PaginatedPage, scale: f32) -> AnyView {
    let s = if scale.is_finite() {
        scale.clamp(MIN_PREVIEW_ZOOM, MAX_PREVIEW_ZOOM)
    } else {
        1.0
    };
    let sheet_w = finite_pos(page.width_pt, 595.28) * s;
    let sheet_h = finite_pos(page.height_pt, 841.89) * s;
    let mut sheet = Node::new()
        .aria(
            AriaProps::new()
                .role(AriaRole::Region)
                .label(format!("Page {}", page.index + 1)),
        )
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .position_relative()
                .overflow_clip()
                .width_px(sheet_w)
                .height_px(sheet_h)
                .surface(TypedSurfaceStyle {
                    background: ColorRgba::WHITE,
                    border_width: 1.0,
                    border_color: theme.border.default,
                    border_radius: 2.0,
                    opacity: 1.0,
                    box_shadow: theme.elevation.raised,
                })
        });

    for prim in &page.primitives {
        match prim {
            PagePrimitive::Rect {
                x,
                y,
                width,
                height,
                fill,
                stroke,
            } => {
                let bg = fill.unwrap_or(ColorRgba::TRANSPARENT);
                let (bc, bw) = stroke.unwrap_or((ColorRgba::TRANSPARENT, 0.0));
                if bg.a == 0 && (bc.a == 0 || bw <= 0.0) {
                    continue;
                }
                sheet = sheet.child(
                    Node::new().style(
                        TypedStyle::new()
                            .position_absolute()
                            .inset_left_px(clean_coord(*x) * s)
                            .inset_top_px(clean_coord(*y) * s)
                            .width_px(finite_non_neg(*width, 0.0) * s)
                            .height_px(finite_non_neg(*height, 0.0) * s)
                            .surface(TypedSurfaceStyle {
                                background: bg,
                                border_width: finite_non_neg(bw, 0.0) * s,
                                border_color: bc,
                                border_radius: 0.0,
                                opacity: 1.0,
                                box_shadow: None,
                            }),
                    ),
                );
            }
            PagePrimitive::Line {
                x1,
                y1,
                x2,
                y2,
                color,
                thickness,
            } => {
                if color.a == 0 {
                    continue;
                }
                let sx1 = clean_coord(*x1) * s;
                let sy1 = clean_coord(*y1) * s;
                let sx2 = clean_coord(*x2) * s;
                let sy2 = clean_coord(*y2) * s;
                let th = (finite_pos(*thickness, 0.5) * s).max(0.5);
                let dx = sx2 - sx1;
                let dy = sy2 - sy1;
                let style = if dy.abs() < 1e-4 {
                    TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(sx1.min(sx2))
                        .inset_top_px(sy1 - th * 0.5)
                        .width_px(dx.abs().max(th))
                        .height_px(th)
                        .background(*color)
                } else if dx.abs() < 1e-4 {
                    TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(sx1 - th * 0.5)
                        .inset_top_px(sy1.min(sy2))
                        .width_px(th)
                        .height_px(dy.abs().max(th))
                        .background(*color)
                } else {
                    let len = dx.hypot(dy).max(th);
                    let mx = (sx1 + sx2) * 0.5;
                    let my = (sy1 + sy2) * 0.5;
                    let deg = dy.atan2(dx).to_degrees();
                    TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(mx - len * 0.5)
                        .inset_top_px(my - th * 0.5)
                        .width_px(len)
                        .height_px(th)
                        .background(*color)
                        .rotate(deg)
                };
                sheet = sheet.child(Node::new().style(style));
            }
            PagePrimitive::Text {
                x,
                y,
                width,
                font,
                font_size,
                color,
                align,
                text,
            } => {
                if text.is_empty() || color.a == 0 {
                    continue;
                }
                let weight = if matches!(font, PdfFont::SansBold) {
                    700u16
                } else {
                    400u16
                };
                let text_align = match align {
                    PageTextAlign::Left => TextAlign::Left,
                    PageTextAlign::Center => TextAlign::Center,
                    PageTextAlign::Right => TextAlign::Right,
                };
                let mut st = TypedStyle::new()
                    .position_absolute()
                    .inset_left_px(clean_coord(*x) * s)
                    .inset_top_px(clean_coord(*y) * s)
                    .width_px(finite_non_neg(*width, 0.0) * s)
                    .color(*color)
                    .font_size((finite_pos(*font_size, 10.5) * s).max(1.0))
                    .font_weight(weight)
                    .text_align(text_align);
                if matches!(font, PdfFont::Mono) {
                    st = st.font_family("monospace");
                }
                sheet = sheet.child(Node::new().style(st).child(Text(text.clone())));
            }
            PagePrimitive::Image {
                x,
                y,
                width,
                height,
                image,
            } => {
                let left = clean_coord(*x) * s;
                let top = clean_coord(*y) * s;
                let w = finite_non_neg(*width, 0.0) * s;
                let h = finite_non_neg(*height, 0.0) * s;
                if w <= 0.0 || h <= 0.0 {
                    continue;
                }
                let label = match image.dimensions() {
                    Some((iw, ih)) => format!("Embedded image ({iw}×{ih})"),
                    None => "Embedded image".to_owned(),
                };
                sheet = sheet.child(
                    Node::new()
                        .aria(AriaProps::new().role(AriaRole::Image).label(label))
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .position_absolute()
                                .inset_left_px(left)
                                .inset_top_px(top)
                                .width_px(w)
                                .height_px(h)
                                .surface(TypedSurfaceStyle {
                                    background: theme.surface.subtle,
                                    border_width: 1.0,
                                    border_color: theme.border.subtle,
                                    border_radius: 2.0,
                                    opacity: 1.0,
                                    box_shadow: None,
                                })
                        }),
                );
            }
        }
    }
    AnyView::new(sheet)
}

/// Interactive paginated print-preview surface displaying one physical page sheet at a time with
/// Previous/Next page controls, keyboard navigation, and zoom scaling.
#[component]
pub fn PrintPreview(
    document: PaginatedDocument,
    #[prop(default = 1.0)] initial_zoom: Prop<f32>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
) -> impl View {
    let nv_style = nv_style.into_copy();
    let test_id = test_id.into_copy();
    let base_id = untrack(|| test_id.get().map(|t| t.as_ref().to_owned()));
    let init_z = untrack(|| {
        let z = initial_zoom.get();
        if z.is_finite() {
            z.clamp(MIN_PREVIEW_ZOOM, MAX_PREVIEW_ZOOM)
        } else {
            1.0
        }
    });

    let doc = Rc::new(document);
    let page_count = doc.pages.len();
    let page_idx = LocalSignal::new(0usize);
    let zoom = LocalSignal::new(init_z);

    let btn_id = |suffix: &str| base_id.as_ref().map(|b| format!("{b}-{suffix}"));
    let title_str = doc.title.clone();

    let step_prev = move || {
        let cur = page_idx.with_untracked(|v| *v);
        if cur > 0 {
            page_idx.set_if_changed(cur - 1);
        }
    };
    let step_next = move || {
        let cur = page_idx.with_untracked(|v| *v);
        if cur + 1 < page_count {
            page_idx.set_if_changed(cur + 1);
        }
    };
    let zoom_out = move || {
        let z = zoom.with_untracked(|v| *v);
        zoom.set_if_changed((z - ZOOM_STEP).clamp(MIN_PREVIEW_ZOOM, MAX_PREVIEW_ZOOM));
    };
    let zoom_in = move || {
        let z = zoom.with_untracked(|v| *v);
        zoom.set_if_changed((z + ZOOM_STEP).clamp(MIN_PREVIEW_ZOOM, MAX_PREVIEW_ZOOM));
    };

    let toolbar = Node::new()
        .aria(
            AriaProps::new()
                .role(AriaRole::Group)
                .label("Print preview controls"),
        )
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_row()
                .gap(theme.spacing.xs)
                .padding(theme.spacing.sm)
                .surface(TypedSurfaceStyle {
                    background: theme.surface.raised,
                    border_width: 1.0,
                    border_color: theme.border.subtle,
                    border_radius: theme.radius.md,
                    opacity: 1.0,
                    box_shadow: None,
                })
        })
        .child(
            Node::new()
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Status)
                        .live(AriaLive::Polite)
                        .label("Print preview status"),
                )
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .color(theme.text.primary)
                        .font_size(theme.typography.label.size)
                        .font_weight(theme.typography.label.weight)
                })
                .child(Text(move || {
                    let pct = (zoom.get() * 100.0).round() as i32;
                    let page_part = if page_count == 0 {
                        format!("No pages ({pct}%)")
                    } else {
                        let cur = page_idx.get() + 1;
                        format!("Page {cur} of {page_count} ({pct}%)")
                    };
                    if title_str.is_empty() {
                        page_part
                    } else {
                        format!("{title_str} — {page_part}")
                    }
                })),
        )
        .child(compact_toolbar_button(
            btn_id("prev"),
            "Prev",
            "Previous page",
            move || page_count > 0 && page_idx.get() > 0,
            step_prev,
        ))
        .child(compact_toolbar_button(
            btn_id("next"),
            "Next",
            "Next page",
            move || page_idx.get() + 1 < page_count,
            step_next,
        ))
        .child(compact_toolbar_button(
            btn_id("zoom-out"),
            "-",
            "Zoom out",
            move || zoom.get() > MIN_PREVIEW_ZOOM + ZOOM_EPS,
            zoom_out,
        ))
        .child(compact_toolbar_button(
            btn_id("zoom-in"),
            "+",
            "Zoom in",
            move || zoom.get() < MAX_PREVIEW_ZOOM - ZOOM_EPS,
            zoom_in,
        ));

    let doc_for_sheet = Rc::clone(&doc);
    let sheet_host = Match::new(
        move || (page_idx.get(), (zoom.get() * 100.0).round() as i32),
        move |&(idx, z_pct)| {
            let scale = z_pct as f32 / 100.0;
            doc_for_sheet
                .pages
                .get(idx)
                .map_or_else(AnyView::empty, |p| render_sheet(p, scale))
        },
    );

    Node::new()
        .test_id(test_id)
        .with(InteractionProps::new().focusable(true))
        .with(with)
        .on_key(InteractionEvent::KeyDown, move |ev_cx| {
            let ev = ev_cx.event();
            if ev.alt() || ev.ctrl() || ev.meta() || ev.is_composing() {
                return;
            }
            match ev.key() {
                "PageUp" | "ArrowLeft" => {
                    ev_cx.prevent_default();
                    step_prev();
                }
                "PageDown" | "ArrowRight" => {
                    ev_cx.prevent_default();
                    step_next();
                }
                "+" | "=" => {
                    ev_cx.prevent_default();
                    zoom_in();
                }
                "-" => {
                    ev_cx.prevent_default();
                    zoom_out();
                }
                _ => {}
            }
        })
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .gap(theme.spacing.md)
                .padding(theme.spacing.md)
                .surface(TypedSurfaceStyle {
                    background: theme.surface.subtle,
                    border_width: 0.0,
                    border_color: ColorRgba::TRANSPARENT,
                    border_radius: theme.radius.md,
                    opacity: 1.0,
                    box_shadow: None,
                })
                .merge_opt(nv_style.get().as_ref())
        })
        .child(toolbar)
        .child(sheet_host)
}
