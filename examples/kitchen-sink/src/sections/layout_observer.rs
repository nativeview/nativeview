//! Live per-node `LayoutEvent::Layout` (`use_node_rect` + `.on_layout(...)`) showcase driven by
//! `WebBackend`'s lazy shared `ResizeObserver` on Web and native layout engines elsewhere.

use nativeview_abi::{FlexAlign, FlexJustify, ValidatedEvent};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, Button, ButtonSize, ButtonVariant, Card, CardVariant,
};
use nativeview_view::{
    component, use_node_rect, use_node_ref, view, EventCx, Prop, View,
};

use crate::i18n_copy::copy;
use crate::sections::{caption_muted_style, title_text_style, ui_text_style};

#[component]
pub fn LayoutObserverShowcase(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let mounted = LocalSignal::new(true);
    let expanded = LocalSignal::new(false);
    let on_layout_count = LocalSignal::new(0u32);
    let last_on_layout = LocalSignal::new(Option::<(f32, f32)>::None);

    let target_ref = use_node_ref();
    let rect_sig = use_node_rect(target_ref);

    view! {
        Card(
            test_id: "ks-layout-observer-card",
            variant: CardVariant::Outlined,
            padding: 16.0,
            gap: 10.0,
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
            ) {
                Text(
                    move || copy("Layout Observer (use_node_rect & on_layout)", pseudo.get()),
                    style: title_text_style,
                )
                Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                    Button(
                        test_id: "ks-lo-toggle-grow",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |()| expanded.set(!expanded.peek()),
                    ) {
                        Text(move || if expanded.get() { "Shrink Content" } else { "Grow Content" })
                    }
                    Button(
                        test_id: "ks-lo-toggle-mount",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |()| mounted.set(!mounted.peek()),
                    ) {
                        Text(move || if mounted.get() { "Unmount Box" } else { "Mount Box" })
                    }
                }
            }
            Text(
                move || {
                    let rect_str = match rect_sig.get() {
                        Some(r) => format!("rect={:.1}x{:.1}@{:.0},{:.0}", r.width, r.height, r.x, r.y),
                        None => "rect=none".to_owned(),
                    };
                    let cb_str = match last_on_layout.get() {
                        Some((w, h)) => format!("on_layout={w:.1}x{h:.1}"),
                        None => "on_layout=none".to_owned(),
                    };
                    format!("{rect_str} · {cb_str} · events={}", on_layout_count.get())
                },
                test_id: "ks-lo-readout",
                style: caption_muted_style,
            )
            if mounted.get() {
                Node(
                    test_id: "ks-lo-target",
                    node_ref: target_ref,
                    on_layout: move |cx: &mut EventCx<'_, ValidatedEvent<'_>>| {
                        let ev = cx.event();
                        on_layout_count.set(on_layout_count.peek() + 1);
                        last_on_layout.set(Some((ev.width(), ev.height())));
                    },
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .width_px(240.0)
                            .padding(10.0)
                            .radius(8.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.subtle)
                            .flex_col()
                            .gap(6.0)
                    },
                ) {
                    Text(
                        "Measured box observed via ResizeObserver.",
                        style: ui_text_style,
                    )
                    if expanded.get() {
                        Text(
                            "Line 2: dynamic content growth expands the measured border box.",
                            style: caption_muted_style,
                        )
                        Text(
                            "Line 3: on_layout and use_node_rect update in a single batched event.",
                            style: caption_muted_style,
                        )
                        Text(
                            "Line 4: unmounting disconnects the lazy ResizeObserver immediately.",
                            style: caption_muted_style,
                        )
                    }
                }
            }
        }
    }
}
