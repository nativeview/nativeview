//! Crisp 44 px topbar for Kitchen Sink v2: mobile drawer button, app mark + title,
//! desktop sidebar collapse toggle (`⌘\`), section breadcrumb, compact search input, and
//! a single quiet Workbench popover trigger.

use nativeview_abi::{EdgeInsets, FlexAlign, FlexJustify};
use nativeview_interop::traits::{use_trait, SafeAreaInsets};
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind, Interaction};
use nativeview_tables::{MediaQuery, RowPatch, StylePatchExt};
use nativeview_ui::{use_theme, Input, Layer};
use nativeview_view::{component, table_fn, view, AriaProps, View};

use crate::i18n_copy::copy;
use crate::icons::{self, ks_icon};
use crate::sections;
use crate::shell::AppHandle;
use crate::workbench::KitchenSinkWorkbench;

/// Canonical 44 px topbar height before Dynamic Type and safe-area insets.
pub const TOPBAR_HEIGHT_PX: f32 = 44.0;

fn icon_btn_style(active: bool) -> TypedStyle {
    let theme = use_theme();
    let hover = theme.state.hover;
    let focus = theme.border.focus;
    TypedStyle::new()
        .width_px(28.0)
        .height_px(28.0)
        .flex_shrink(0.0)
        .flex_row()
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::Center)
        .radius(theme.radius.sm)
        .bg(if active {
            theme.state.hover
        } else {
            nativeview_abi::ColorRgba::TRANSPARENT
        })
        .cursor(CursorKind::Pointer)
        .transition_colors()
        .duration_ms(u32::from(theme.motion.fast_ms))
        .on_hover_with(|p| p.bg(hover))
        .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(-1.0))
}

fn focusable_mod() -> impl nativeview_view::Modifier + 'static {
    table_fn(|tx, node| {
        tx.edit::<Interaction>(node)
            .focusable(true)
            .tab_index(Some(0));
    })
}

#[component]
pub(crate) fn KitchenSinkToolbar(
    handle: AppHandle,
    search_query: LocalSignal<String>,
    pseudo_memo: Memo<bool>,
) -> impl View {
    view! {
        Node(
            test_id: "ks-toolbar",
            aria: AriaProps::new()
                .role(AriaRole::Banner)
                .label("Kitchen Sink navigation"),
            with: sections::tv_focus_group("ks-toolbar"),
            style: move || {
                let theme = use_theme();
                let safe = use_trait::<SafeAreaInsets>();
                let pad = EdgeInsets {
                    top: 4.0 + safe.top,
                    right: 14.0 + safe.right,
                    bottom: 4.0,
                    left: 14.0 + safe.left,
                };
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_height_px(theme.scaled_control_px(TOPBAR_HEIGHT_PX) + safe.top)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(10.0)
                    .padding_insets(pad)
                    .bg(theme.surface.base)
                    .flex_shrink(0.0)
                    .z_index(Layer::Sticky.z())
                    .at(
                        MediaQuery::max_width(639),
                        RowPatch::new()
                            .padding_insets(EdgeInsets {
                                top: 5.0 + safe.top,
                                right: 10.0 + safe.right,
                                bottom: 5.0,
                                left: 10.0 + safe.left,
                            })
                            .gap(6.0),
                    )
            },
        ) {
            // Left cluster: mobile drawer toggle, brand mark + title, sidebar toggle, breadcrumb
            Node(class: "flex-row items-center gap-1.5 min-w-0 shrink") {
                // Mobile navigation drawer trigger (< 900px)
                Node(
                    test_id: "ks-mobile-menu-toggle",
                    show_on: MediaQuery::max_width(899),
                    aria: AriaProps::new()
                        .role(AriaRole::Button)
                        .label("Toggle navigation drawer")
                        .expanded(move || {
                            Some(if handle.mobile_drawer_open.get() {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        }),
                    with: focusable_mod(),
                    style: move || icon_btn_style(handle.mobile_drawer_open.get()),
                    on_press: move |_| {
                        handle
                            .mobile_drawer_open
                            .set(!handle.mobile_drawer_open.peek());
                    },
                ) {
                    {ks_icon(icons::MENU, 16.0, |t| t.text.primary)}
                }

                // App mark + title
                Node(class: "flex-row items-center gap-2 shrink-0") {
                    Node(
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .height_px(22.0)
                                .min_width_px(22.0)
                                .padding_xy(5.0, 0.0)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::Center)
                                .radius(theme.radius.sm)
                                .bg(theme.text.primary)
                        },
                    ) {
                        Text(
                            "NV",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.caption.size)
                                    .font_weight(700)
                                    .color(theme.surface.base)
                            },
                        )
                    }
                    Text(
                        move || copy("NV Kitchen Sink", pseudo_memo.get()),
                        test_id: "ks-brand-title",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.ui.size)
                                .font_weight(600)
                                .letter_spacing(-0.2)
                                .color(theme.text.primary)
                        },
                    )
                }

                // Desktop sidebar collapse toggle (>= 900px, shortcut ⌘\)
                Node(
                    test_id: "ks-sidebar-toggle",
                    show_on: MediaQuery::min_width(900),
                    aria: AriaProps::new()
                        .role(AriaRole::Button)
                        .label("Toggle sidebar (Command Backslash)")
                        .expanded(move || {
                            Some(if handle.sidebar_collapsed.get() {
                                AriaTriState::False
                            } else {
                                AriaTriState::True
                            })
                        }),
                    with: focusable_mod(),
                    style: move || icon_btn_style(!handle.sidebar_collapsed.get()),
                    on_press: move |_| {
                        handle
                            .sidebar_collapsed
                            .set(!handle.sidebar_collapsed.peek());
                    },
                ) {
                    {ks_icon(icons::PANEL_LEFT, 15.0, move |t| {
                        if handle.sidebar_collapsed.get() {
                            t.text.secondary
                        } else {
                            t.text.primary
                        }
                    })}
                }

                // Hairline vertical divider + active section breadcrumb (>= 640px)
                Node(
                    show_on: MediaQuery::min_width(640),
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .width_px(1.0)
                            .height_px(16.0)
                            .margin_x(4.0)
                            .bg(theme.border.default)
                            .flex_shrink(0.0)
                    },
                )
                Node(
                    test_id: "ks-topbar-breadcrumb",
                    show_on: MediaQuery::min_width(640),
                    class: "flex-row items-center gap-1.5 min-w-0 shrink",
                ) {
                    Text(
                        move || {
                            let grp = handle.with_state(|st| st.active_section.group().label());
                            copy(grp, pseudo_memo.get())
                        },
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.label.size)
                                .font_weight(400)
                                .color(theme.text.tertiary)
                        },
                    )
                    Node(class: "flex-row items-center shrink-0") {
                        {ks_icon(icons::CHEVRON_RIGHT, 12.0, |t| t.text.tertiary)}
                    }
                    Text(
                        move || {
                            let sec = handle.with_state(|st| st.active_section.short_label());
                            copy(sec, pseudo_memo.get())
                        },
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.label.size)
                                .font_weight(500)
                                .color(theme.text.primary)
                        },
                    )
                }
            }

            // Right cluster: compact search filter + single quiet Workbench popover
            Node(class: "flex-row items-center gap-2 shrink-0") {
                Node(
                    style: move || {
                        let theme = use_theme();
                        let w = if theme.text_scale >= 1.5 {
                            theme.scaled_control_px(160.0).min(240.0)
                        } else {
                            176.0
                        };
                        TypedStyle::new()
                            .width_px(w)
                            .min_width_px(0.0)
                            .at(MediaQuery::max_width(639), RowPatch::new().width_px(124.0))
                    },
                ) {
                    Input(
                        test_id: "ks-search-input",
                        accessibility_label: "Filter gallery components",
                        nv_style: TypedStyle::new()
                            .height_px(28.0)
                            .min_height_px(28.0)
                            .padding_xy(8.0, 2.0),
                        value: move || search_query.get(),
                        placeholder: move || copy("Filter...", pseudo_memo.get()),
                        on_change: move |v: String| search_query.set(v),
                    )
                }

                KitchenSinkWorkbench(handle: handle, pseudo_memo: pseudo_memo)
            }
        }
    }
}
