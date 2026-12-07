//! Top live controls toolbar for `KitchenSinkShell`: brand title, search filter,
//! theme/density/text-scale/locale/pseudo/reduced-motion controls, and layout inspector toggle.

use nativeview_abi::{EdgeInsets, FlexAlign, FlexJustify};
use nativeview_interop::traits::{use_trait, SafeAreaInsets};
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_tables::{MediaQuery, RowPatch, StylePatchExt};
use nativeview_ui::{use_theme, Button, ButtonSize, ButtonVariant, Input};
use nativeview_view::{component, view, View};

use crate::i18n_copy::copy;
use crate::sections::{self, caption_muted_style, title_text_style};
use crate::shell::AppHandle;
use crate::state::{
    density_id, density_label, next_theme_mode, DensityPreset, LocalePreset, TextScalePreset,
    ThemeMode,
};

#[component]
pub(crate) fn KitchenSinkToolbar(
    handle: AppHandle,
    search_query: LocalSignal<String>,
    pseudo_memo: Memo<bool>,
) -> impl View {
    let toolbar_controls_style = TypedStyle::new()
        .flex_row()
        .flex_wrap(FlexWrap::Wrap)
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::FlexEnd)
        .gap(8.0)
        .flex_grow(1.0)
        .min_width_px(0.0)
        .at(
            MediaQuery::max_width(899),
            RowPatch::new().justify_content(FlexJustify::FlexStart),
        );

    let wrap_row_4 = TypedStyle::new()
        .flex_row()
        .flex_wrap(FlexWrap::Wrap)
        .align_items(FlexAlign::Center)
        .gap(4.0);

    view! {
        Node(
            test_id: "ks-toolbar",
            with: sections::tv_focus_group("ks-toolbar"),
            style: move || {
                let theme = use_theme();
                let safe = use_trait::<SafeAreaInsets>();
                let toolbar_insets = EdgeInsets {
                    top: 10.0 + safe.top,
                    right: 16.0 + safe.right,
                    bottom: 10.0,
                    left: 16.0 + safe.left,
                };
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(10.0)
                    .padding_insets(toolbar_insets)
                    .bg(theme.surface.raised)
                    .flex_shrink(0.0)
                    .at(
                        MediaQuery::max_width(639),
                        RowPatch::new()
                            .padding_insets(EdgeInsets {
                                top: 8.0 + safe.top,
                                right: 12.0 + safe.right,
                                bottom: 8.0,
                                left: 12.0 + safe.left,
                            })
                            .gap(6.0),
                    )
            },
        ) {
            // Brand & title
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .gap(10.0)
                    .min_width_px(0.0),
            ) {
                Node(
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .padding_xy(8.0, 4.0)
                            .radius(6.0)
                            .bg(theme.status.accent.solid)
                    },
                ) {
                    Text(
                        "NV",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.caption.size)
                                .line_height_ratio(theme.typography.caption.line_height)
                                .font_weight(700)
                                .color(theme.status.accent.on_solid)
                        },
                    )
                }
                Node(style: TypedStyle::new().flex_col().gap(1.0).min_width_px(0.0)) {
                    Text(
                        move || copy("NV Kitchen Sink", pseudo_memo.get()),
                        test_id: "ks-brand-title",
                        style: title_text_style,
                    )
                    Text(
                        move || copy("Component & Engine Gallery", pseudo_memo.get()),
                        show_on: MediaQuery::min_width(640),
                        style: caption_muted_style,
                    )
                }
            }

            // Live search + Theme / Density / Locale / Pseudo / Reduced Motion controls
            Node(style: toolbar_controls_style) {
                Node(
                    style: move || {
                        let theme = use_theme();
                        if theme.text_scale >= 1.5 {
                            TypedStyle::new()
                                .flex_grow(1.0)
                                .flex_basis_px(theme.scaled_control_px(210.0).min(380.0))
                                .max_width_pct(100.0)
                                .min_width_px(0.0)
                        } else {
                            TypedStyle::new()
                                .width_px(210.0)
                                .min_width_px(0.0)
                                .at(
                                    MediaQuery::max_width(639),
                                    RowPatch::new().width_pct(100.0),
                                )
                        }
                    },
                ) {
                    Input(
                        test_id: "ks-search-input",
                        accessibility_label: "Filter gallery components",
                        value: move || search_query.get(),
                        placeholder: move || copy("Filter components...", pseudo_memo.get()),
                        on_change: move |v: String| search_query.set(v),
                    )
                }

                // Theme toggle
                Button(
                    test_id: "ks-theme-toggle",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        handle.update(|st| st.theme_mode = next_theme_mode(st.theme_mode));
                    },
                ) {
                    Text(move || {
                        let mode = handle.with_state(|st| st.theme_mode);
                        copy(
                            match mode {
                                ThemeMode::System => "Theme: Auto",
                                ThemeMode::Dark => "Theme: Dark",
                                ThemeMode::Light => "Theme: Light",
                            },
                            pseudo_memo.get(),
                        )
                    })
                }

                // Density selector (Compact / Comfortable / Spacious)
                Node(test_id: "ks-density-group", style: wrap_row_4.clone()) {
                    for preset in DensityPreset::ALL {
                        Button(
                            test_id: format!("ks-density-{}", density_id(preset)),
                            variant: move || {
                                if handle.with_state(|st| st.density) == preset {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Outline
                                }
                            },
                            size: ButtonSize::Sm,
                            on_press: move |()| handle.update(|st| st.density = preset),
                        ) {
                            Text(move || copy(density_label(preset), pseudo_memo.get()))
                        }
                    }
                }

                // Dynamic Type scale selector (100% / 150% / 200% / 300%)
                Node(test_id: "ks-text-scale-group", style: wrap_row_4.clone()) {
                    for preset in TextScalePreset::ALL {
                        Button(
                            test_id: format!("ks-text-scale-{}", preset.id()),
                            variant: move || {
                                let theme = use_theme();
                                let ov = handle.with_state(|st| st.text_scale_override);
                                if ov == Some(preset)
                                    || (ov.is_none()
                                        && (theme.text_scale - preset.scale()).abs() < 0.05)
                                {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Outline
                                }
                            },
                            size: ButtonSize::Sm,
                            on_press: move |()| {
                                let next =
                                    (preset != TextScalePreset::Scale100).then_some(preset);
                                handle.update(|st| st.text_scale_override = next);
                            },
                        ) {
                            Text(preset.label())
                        }
                    }
                }

                // Locale switcher (en-US / de-DE / ar-EG / ja-JP) + PseudoLocalizer
                Node(test_id: "ks-locale-group", style: wrap_row_4) {
                    for loc in LocalePreset::ALL {
                        Button(
                            test_id: format!("ks-locale-{}", loc.tag()),
                            variant: move || {
                                if handle.with_state(|st| st.locale) == loc {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                }
                            },
                            size: ButtonSize::Sm,
                            on_press: move |()| handle.update(|st| st.locale = loc),
                        ) {
                            Text(loc.tag())
                        }
                    }
                    Button(
                        test_id: "ks-pseudo-toggle",
                        variant: move || {
                            if pseudo_memo.get() {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Outline
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            handle.update(|st| st.pseudo_locale = !st.pseudo_locale);
                        },
                    ) {
                        Text(move || {
                            if pseudo_memo.get() {
                                "Pseudo: ON"
                            } else {
                                "Pseudo"
                            }
                        })
                    }
                }

                // Reduced Motion toggle
                Button(
                    test_id: "ks-reduced-motion-toggle",
                    variant: move || {
                        if handle.with_state(|st| st.reduced_motion) {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        handle.update(|st| st.reduced_motion = !st.reduced_motion);
                    },
                ) {
                    Text(move || {
                        let reduced = handle.with_state(|st| st.reduced_motion);
                        let p = pseudo_memo.get();
                        if reduced {
                            copy("Reduced Motion: ON", p)
                        } else {
                            copy("Reduced Motion: OFF", p)
                        }
                    })
                }

                // Live Visual Layout Inspector toggle (routes via SERVICE_WINDOW on Web & Skia)
                Button(
                    test_id: "ks-inspector-toggle",
                    accessibility_label: "Toggle visual layout inspector",
                    accessibility_hint: "Shortcut: F12 or Cmd/Ctrl+Shift+I",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| handle.toggle_inspector(),
                ) {
                    Text(move || copy("Inspector", pseudo_memo.get()))
                }
            }
        }
    }
}
