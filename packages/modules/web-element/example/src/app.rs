//! Interactive `view!` UI mounting a custom `<nv-status-card>` element via `WebElement` and
//! `WebElementAttrs`, exercising live attribute updates, unsafe attribute stripping, attribute
//! removal and handoff back to core, and ADR-019 custom-element `classList` preservation.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ThemeConfig,
    ThemeProvider, use_theme,
};
use nativeview_view::{AriaProps, View, component, table_effect, view};
use nativeview_web_element::{WebElement, WebElementAttrs};

/// Custom element tag mounted by [`WebElementShowcaseApp`].
pub const STATUS_CARD_TAG: &str = "nv-status-card";

/// Stable `data-testid` for the custom element host node.
pub const STATUS_CARD_TEST_ID: &str = "status-card";

/// Core `Accessibility::label` fallback restored when `WebElementAttrs` releases `aria-label`.
pub const CORE_FALLBACK_ARIA_LABEL: &str = "Core fallback status card";

/// Element-owned `aria-label` applied while optional element attributes are active.
pub const ELEMENT_OWNED_ARIA_LABEL: &str = "Element-owned status card";

/// Status tone reflected onto `<nv-status-card tone="...">`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusTone {
    Info,
    Success,
    Warning,
}

impl StatusTone {
    /// Returns the attribute value written to `<nv-status-card tone="...">`.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Success => "success",
            Self::Warning => "warning",
        }
    }

    /// Returns the human-readable tone name shown in UI controls.
    #[inline]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Info => "Info",
            Self::Success => "Success",
            Self::Warning => "Warning",
        }
    }

    /// Returns the `label` attribute text for the current tone.
    #[inline]
    pub const fn card_label(self) -> &'static str {
        match self {
            Self::Info => "Build queue idle",
            Self::Success => "All checks passed",
            Self::Warning => "High memory pressure",
        }
    }

    /// Advances to the next tone in order (`Info` -> `Success` -> `Warning` -> `Info`).
    #[inline]
    pub const fn next(self) -> Self {
        match self {
            Self::Info => Self::Success,
            Self::Success => Self::Warning,
            Self::Warning => Self::Info,
        }
    }
}

/// Builds the [`WebElementAttrs`] payload attached to `<nv-status-card>`.
///
/// Always includes an intentionally unsafe `onclick` attribute so both SSR and live DOM sync
/// verify that `WebElementWebSystem` strips event-handler attributes.
pub fn build_status_card_attrs(
    tone: StatusTone,
    count: u32,
    include_optional_attr: bool,
) -> WebElementAttrs {
    let mut pairs = vec![
        ("tone".to_owned(), tone.as_str().to_owned()),
        ("label".to_owned(), tone.card_label().to_owned()),
        ("count".to_owned(), count.to_string()),
        // Intentionally unsafe attribute that WebElementWebSystem must strip.
        (
            "onclick".to_owned(),
            "window.__nvUnsafeClick = true".to_owned(),
        ),
    ];
    if include_optional_attr {
        pairs.push(("data-state".to_owned(), "active".to_owned()));
        pairs.push((
            "aria-label".to_owned(),
            ELEMENT_OWNED_ARIA_LABEL.to_owned(),
        ));
    }
    WebElementAttrs::from_pairs(pairs)
}

fn card_host_style(emphasized: bool) -> TypedStyle {
    let (bg, border, pad) = if emphasized {
        (
            ColorRgba::rgb(23, 37, 84),
            ColorRgba::rgb(56, 189, 248),
            18.0,
        )
    } else {
        (
            ColorRgba::rgb(15, 23, 42),
            ColorRgba::rgb(51, 65, 85),
            12.0,
        )
    };
    TypedStyle::col()
        .width_pct(100.0)
        .padding(pad)
        .radius(12.0)
        .bg(bg)
        .border(2.0, border)
}

/// Root interactive `view!` component for the `nativeview-web-element` showcase.
#[component]
pub fn WebElementShowcaseApp() -> impl View {
    let tone = LocalSignal::new(StatusTone::Info);
    let count = LocalSignal::new(0u32);
    let include_optional_attr = LocalSignal::new(true);
    let emphasized_style = LocalSignal::new(false);

    let web_element_modifier = table_effect(
        move || (tone.get(), count.get(), include_optional_attr.get()),
        move |tx, node, &(cur_tone, cur_count, cur_optional)| {
            let attrs = build_status_card_attrs(cur_tone, cur_count, cur_optional);
            tx.edit::<WebElement>(node)
                .tag(STATUS_CARD_TAG)
                .attrs(Some(&attrs));
        },
    );

    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "web-element-showcase-root",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .max_width_px(760.0)
                        .padding(20.0)
                        .gap(16.0)
                        .radius(14.0)
                        .bg(theme.surface.base)
                        .border(1.0, theme.border.default)
                },
            ) {
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::SpaceBetween)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Text(
                        "NativeView Web Element Showcase",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(20.0)
                                .font_weight(700)
                        },
                    )
                    Node(style: TypedStyle::row().align(FlexAlign::Center).gap(6.0)) {
                        Badge(
                            test_id: "badge-tone",
                            variant: BadgeVariant::Accent,
                            label: move || format!("tone: {}", tone.get().as_str()),
                        )
                        Badge(
                            test_id: "badge-count",
                            variant: BadgeVariant::Success,
                            label: move || format!("count: {}", count.get()),
                        )
                        Badge(
                            test_id: "badge-style",
                            variant: BadgeVariant::Neutral,
                            label: move || {
                                if emphasized_style.get() {
                                    "style: emphasized".to_owned()
                                } else {
                                    "style: default".to_owned()
                                }
                            },
                        )
                    }
                }

                Text(
                    "Mounts a custom <nv-status-card> Web Component through WebElement + WebElementAttrs, strips unsafe event attributes, hands released attributes back to core, and preserves custom-element classList tokens across core style updates.",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .color(theme.text.secondary)
                            .font_size(13.0)
                    },
                )

                Node(
                    test_id: STATUS_CARD_TEST_ID,
                    aria: AriaProps::new().label(CORE_FALLBACK_ARIA_LABEL),
                    with: web_element_modifier,
                    style: move || card_host_style(emphasized_style.get()),
                )

                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Button(
                        test_id: "btn-cycle-tone",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Primary,
                        on_press: move |()| tone.set(tone.peek().next()),
                    ) {
                        Text(move || format!("Cycle Tone ({})", tone.get().title()))
                    }

                    Button(
                        test_id: "btn-increment-count",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        on_press: move |()| count.set(count.peek().saturating_add(1)),
                    ) {
                        Text(move || format!("Increment Count ({})", count.get()))
                    }

                    Button(
                        test_id: "btn-toggle-attr",
                        size: ButtonSize::Sm,
                        variant: move || {
                            if include_optional_attr.get() {
                                ButtonVariant::Secondary
                            } else {
                                ButtonVariant::Outline
                            }
                        },
                        on_press: move |()| {
                            include_optional_attr.set(!include_optional_attr.peek());
                        },
                    ) {
                        Text(move || {
                            if include_optional_attr.get() {
                                "Remove data-state"
                            } else {
                                "Add data-state"
                            }
                        })
                    }

                    Button(
                        test_id: "btn-toggle-style",
                        size: ButtonSize::Sm,
                        variant: move || {
                            if emphasized_style.get() {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Outline
                            }
                        },
                        on_press: move |()| emphasized_style.set(!emphasized_style.peek()),
                    ) {
                        Text(move || {
                            if emphasized_style.get() {
                                "Style: Emphasized"
                            } else {
                                "Style: Default"
                            }
                        })
                    }
                }

                Node(
                    test_id: "telemetry-summary",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(12.0)
                            .gap(4.0)
                            .radius(8.0)
                            .bg(theme.surface.sunken)
                            .border(1.0, theme.border.default)
                    },
                ) {
                    Text(
                        move || {
                            format!(
                                "Tag: <{STATUS_CARD_TAG}> | tone={} | count={} | data-state={} | style={}",
                                tone.get().as_str(),
                                count.get(),
                                if include_optional_attr.get() {
                                    "active"
                                } else {
                                    "removed"
                                },
                                if emphasized_style.get() {
                                    "emphasized"
                                } else {
                                    "default"
                                },
                            )
                        },
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        "Sanitizer guard: onclick is supplied in WebElementAttrs and stripped by WebElementWebSystem before SSR or DOM commit.",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                }
            }
        }
    }
}
