//! Accessible interactive [`PrintPreview`] component rendering a [`PaginatedDocument`] with
//! page navigation, zoom scaling, realistic sheet framing, and positioned vector primitives.

use std::rc::Rc;

use nativeview_abi::ColorRgba;
use nativeview_reactive::{untrack, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    component, AnyView, AriaProps, Match, ModifierList, Node, OptProp, OptTextProp, Prop, Text,
    View,
};

use super::types::{PagePrimitive, PaginatedDocument, PaginatedPage, PdfFont};
use crate::components::control_chrome::compact_toolbar_button;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;

fn render_sheet(page: &PaginatedPage, scale: f32) -> AnyView {
    let s = if scale.is_finite() { scale.clamp(0.4, 2.0) } else { 1.0 };
    let sheet_w = page.width_pt * s;
    let sheet_h = page.height_pt * s;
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
                sheet = sheet.child(Node::new().style(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(*x * s)
                        .inset_top_px(*y * s)
                        .width_px(*width * s)
                        .height_px(*height * s)
                        .surface(TypedSurfaceStyle {
                            background: bg,
                            border_width: bw * s,
                            border_color: bc,
                            border_radius: 0.0,
                            opacity: 1.0,
                            box_shadow: None,
                        }),
                ));
            }
            PagePrimitive::Line {
                x1,
                y1,
                x2,
                y2,
                color,
                thickness,
            } => {
                let left = x1.min(*x2) * s;
                let top = y1.min(*y2) * s;
                let w = ((x2 - x1).abs() * s).max(*thickness * s);
                let h = ((y2 - y1).abs() * s).max(*thickness * s);
                sheet = sheet.child(Node::new().style(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(left)
                        .inset_top_px(top)
                        .width_px(w)
                        .height_px(h)
                        .background(*color),
                ));
            }
            PagePrimitive::Text {
                x,
                y,
                width,
                font,
                font_size,
                color,
                text,
                ..
            } => {
                let weight = if matches!(font, PdfFont::SansBold) {
                    700u16
                } else {
                    400u16
                };
                sheet = sheet.child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .position_absolute()
                                .inset_left_px(*x * s)
                                .inset_top_px(*y * s)
                                .width_px(*width * s)
                                .color(*color)
                                .font_size((*font_size * s).max(6.0))
                                .font_weight(weight),
                        )
                        .child(Text(text.clone())),
                );
            }
        }
    }
    AnyView::new(sheet)
}

/// Interactive paginated print-preview surface displaying one physical page sheet at a time with
/// Previous/Next page controls and zoom scaling.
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
        if z.is_finite() { z.clamp(0.5, 1.5) } else { 1.0 }
    });

    let doc = Rc::new(document);
    let total_pages = doc.pages.len().max(1);
    let page_idx = LocalSignal::new(0usize);
    let zoom = LocalSignal::new(init_z);

    let btn_id = |suffix: &str| base_id.as_ref().map(|b| format!("{b}-{suffix}"));
    let title_str = doc.title.clone();

    let toolbar = Node::new()
        .aria(AriaProps::new().role(AriaRole::Group).label("Print preview controls"))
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
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .color(theme.text.primary)
                        .font_size(theme.typography.label.size)
                        .font_weight(theme.typography.label.weight)
                })
                .child(Text(move || {
                    let cur = page_idx.get() + 1;
                    let pct = (zoom.get() * 100.0).round() as i32;
                    format!("{title_str} — Page {cur} of {total_pages} ({pct}%)")
                })),
        )
        .child(compact_toolbar_button(
            btn_id("prev"),
            "Prev",
            "Previous page",
            move || page_idx.get() > 0,
            move || {
                let cur = page_idx.with_untracked(|v| *v);
                if cur > 0 {
                    page_idx.set_if_changed(cur - 1);
                }
            },
        ))
        .child(compact_toolbar_button(
            btn_id("next"),
            "Next",
            "Next page",
            move || page_idx.get() + 1 < total_pages,
            move || {
                let cur = page_idx.with_untracked(|v| *v);
                if cur + 1 < total_pages {
                    page_idx.set_if_changed(cur + 1);
                }
            },
        ))
        .child(compact_toolbar_button(
            btn_id("zoom-out"),
            "-",
            "Zoom out",
            move || zoom.get() > 0.55,
            move || {
                let z = zoom.with_untracked(|v| *v);
                zoom.set_if_changed((z - 0.25).clamp(0.5, 1.5));
            },
        ))
        .child(compact_toolbar_button(
            btn_id("zoom-in"),
            "+",
            "Zoom in",
            move || zoom.get() < 1.45,
            move || {
                let z = zoom.with_untracked(|v| *v);
                zoom.set_if_changed((z + 0.25).clamp(0.5, 1.5));
            },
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
        .with(with)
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
