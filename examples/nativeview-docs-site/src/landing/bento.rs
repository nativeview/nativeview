//! Bento Architecture & Verified Benchmark Grid.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::{DocsRoute, navigate_to, use_docs_state};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{link_href_modifier, with_pressable_states};
use nativeview_view::{component, AnyView, AriaProps, Node, Text, View};

use crate::landing::PillBadge;

const HOST_TARGETS: [&str; 10] = [
    "macOS AppKit",
    "iOS UIKit",
    "Windows RNW/D2D",
    "Android Compose",
    "Skia Metal/Vulkan/D3D12",
    "Qt 6",
    "GTK4",
    "SwiftUI",
    "Flutter",
    "Web WASM SSR",
];

/// Bento grid of verified NV architectural & Criterion/C++20 benchmark numbers.
#[component]
pub fn BentoArchitectureGrid() -> impl View {
    let state = use_docs_state();
    let config = state.config();

    let mobile_col_row = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .gap(16.0)
        .at(MediaQuery::max_width(959), RowPatch::new().flex_col());
    let bench_href = config.resolve_href("/benchmarks");

    let host_pills: Vec<AnyView> = HOST_TARGETS
        .into_iter()
        .map(|host| {
            AnyView::new(
                Node::new()
                    .style(move || {
                        let theme = state.theme();
                        TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(6.0)
                            .padding_xy(10.0, 6.0)
                            .radius(8.0)
                            .bg(theme.surface.subtle)
                            .border(1.0, theme.border.default)
                    })
                    .child(Node::new().style(move || {
                        TypedStyle::new()
                            .width_px(6.0)
                            .height_px(6.0)
                            .radius(999.0)
                            .bg(state.theme().status.accent.text)
                    }))
                    .child(Text(host).style(move || {
                        TypedStyle::new()
                            .font_size(12.0)
                            .font_weight(600)
                            .color(state.theme().text.primary)
                    })),
            )
        })
        .collect();

    Node::new()
        .test_id("landing-bento")
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(20.0))
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::FlexEnd)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(12.0),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_col().gap(6.0).max_width_px(760.0))
                        .child(Text("ARCHITECTURE & MEASURED BASELINES").style(move || {
                            TypedStyle::new()
                                .font_size(12.0)
                                .font_weight(700)
                                .color(state.theme().text.link)
                        }))
                        .child(
                            Node::new()
                                .aria(AriaProps::new().role(AriaRole::Heading).level(2))
                                .child(
                                    Text("Zero-VM performance, measured on real silicon.").style(
                                        move || {
                                            TypedStyle::new()
                                                .font_size(28.0)
                                                .font_weight(800)
                                                .color(state.theme().text.primary)
                                        },
                                    ),
                                ),
                        ),
                )
                .child(
                    Node::new()
                        .test_id("landing-bento-bench-link")
                        .aria(AriaProps::new().role(AriaRole::Link))
                        .with(link_href_modifier(bench_href))
                        .style(move || {
                            let theme = state.theme();
                            with_pressable_states(
                                TypedStyle::new()
                                    .padding_xy(12.0, 7.0)
                                    .radius(8.0)
                                    .bg(theme.surface.base)
                                    .border(1.0, theme.border.default),
                                &theme,
                                theme.surface.base,
                                false,
                            )
                        })
                        .on_press(move |_| navigate_to(state, DocsRoute::new("/benchmarks")))
                        .child(Text("Live Benchmarks Dashboard →").style(move || {
                            TypedStyle::new()
                                .font_size(13.0)
                                .font_weight(600)
                                .color(state.theme().text.link)
                        })),
                ),
        )
        .child(
            Node::new()
                .style(mobile_col_row.clone())
                .child(BentoMetricCard::new(
                    "bento-abi",
                    "MODULAR C ABI",
                    "0.98 ns",
                    "nv_get_interface vtable dispatch",
                    "Single exported C symbol resolves SURFACE, LAYOUT, COMPONENT, DEV, and HOST tables with catch_unwind panic isolation and 1.33 ns render-slice dispatch.",
                    vec!["nv_get_interface(1..=5)", "catch_unwind", "Zero JS VM"],
                ))
                .child(BentoMetricCard::new(
                    "bento-ir",
                    "BINARY IR & SCENE SLAB",
                    "21.17 µs",
                    "CommandBuffer + 32B NvNodeRow",
                    "Stack-packed 1,000-node frame encode (18.05 µs streaming decode at ~4.7 GiB/s) paired with a zero-copy NvSceneView over 32-byte NvNodeRow slabs (17.09 ns direct FFI value read).",
                    vec!["NV02 Frame", "32-byte rows", "Zero-Copy ABI"],
                ))
                .child(BentoMetricCard::new(
                    "bento-vlist",
                    "VIRTUALIZATION & SSR",
                    "100,000 rows",
                    "O(log N) Fenwick VirtualList @ 60fps",
                    "Instant prefix-sum jump & filter across 100k items, 1.77 ms Taffy 1,000-row layout, 3.62 µs hit-test, and 12.45 µs semantic HTML5 SSR.",
                    vec!["Fenwick Tree", "Taffy / Yoga", "12.45 µs SSR"],
                )),
        )
        .child(
            Node::new()
                .style(mobile_col_row)
                .child(
                    Node::new()
                        .test_id("bento-hosts")
                        .style(move || {
                            let theme = state.theme();
                            TypedStyle::new()
                                .flex_grow(3.0)
                                .flex_shrink(1.0)
                                .flex_basis_pct(0.0)
                                .min_width_px(0.0)
                                .flex_col()
                                .justify_content(FlexJustify::SpaceBetween)
                                .gap(16.0)
                                .padding(22.0)
                                .radius(14.0)
                                .bg(theme.surface.base)
                                .border(1.0, theme.border.default)
                        })
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_col().gap(8.0))
                                .child(
                                    Node::new()
                                        .style(
                                            TypedStyle::new()
                                                .flex_row()
                                                .justify_content(FlexJustify::SpaceBetween)
                                                .align_items(FlexAlign::Center)
                                                .gap(8.0),
                                        )
                                        .child(Text("10 NATIVE, GPU & WEB HOSTS").style(
                                            move || {
                                                TypedStyle::new()
                                                    .font_size(11.0)
                                                    .font_weight(700)
                                                    .color(state.theme().text.link)
                                            },
                                        ))
                                        .child(
                                            PillBadge::new("One Binary ABI".to_string())
                                                .accent(true),
                                        ),
                                )
                                .child(
                                    Text("Real platform views everywhere — from one Rust core.")
                                        .style(move || {
                                            TypedStyle::new()
                                                .font_size(19.0)
                                                .font_weight(700)
                                                .color(state.theme().text.primary)
                                        }),
                                )
                                .child(
                                    Text("Native accessibility, IME, scrolling physics, and GPU swapchains across desktop, mobile, embedded, and zero-flicker Web SSR.")
                                        .style(move || {
                                            TypedStyle::new()
                                                .font_size(13.0)
                                                .color(state.theme().text.secondary)
                                                .line_height_ratio(1.5)
                                        }),
                                ),
                        )
                        .child(
                            Node::new()
                                .test_id("bento-host-pills")
                                .style(
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .flex_wrap(FlexWrap::Wrap)
                                        .gap(8.0),
                                )
                                .children(host_pills),
                        ),
                )
                .child(
                    Node::new()
                        .test_id("bento-pairing")
                        .style(move || {
                            let theme = state.theme();
                            TypedStyle::new()
                                .flex_grow(2.0)
                                .flex_shrink(1.0)
                                .flex_basis_pct(0.0)
                                .min_width_px(0.0)
                                .flex_col()
                                .justify_content(FlexJustify::SpaceBetween)
                                .gap(16.0)
                                .padding(22.0)
                                .radius(14.0)
                                .bg(theme.surface.base)
                                .border(1.0, theme.border.default)
                        })
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_col().gap(8.0))
                                .child(Text("LIVE PAIRING & LOCAL-FIRST SYNC").style(move || {
                                    TypedStyle::new()
                                        .font_size(11.0)
                                        .font_weight(700)
                                        .color(state.theme().status.info.text)
                                }))
                                .child(Text("5.18 KB/s").style(move || {
                                    TypedStyle::new()
                                        .font_size(28.0)
                                        .font_weight(800)
                                        .color(state.theme().text.primary)
                                }))
                                .child(Text("NvWireFrame Streaming + Binary CRDTs").style(
                                    move || {
                                        TypedStyle::new()
                                            .font_size(15.0)
                                            .font_weight(700)
                                            .color(state.theme().text.primary)
                                    },
                                ))
                                .child(
                                    Text("Stream 60fps binary deltas to zero-cdylib thin clients over QUIC/WS, boot Frame 0 from NV02 keyframes + Taffy layout in < 2 ms, and converge offline state via binary NvCrdtDelta CRDTs.")
                                        .style(move || {
                                            TypedStyle::new()
                                                .font_size(13.0)
                                                .color(state.theme().text.secondary)
                                                .line_height_ratio(1.5)
                                        }),
                                ),
                        )
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0))
                                .child(PillBadge::new("NvWireFrame".to_string()).secondary(true))
                                .child(PillBadge::new("NvCrdtDelta".to_string()).secondary(true))
                                .child(PillBadge::new("< 2 ms Frame-0 Boot".to_string())),
                        ),
                ),
        )
}

#[component]
fn BentoMetricCard(
    test_id: &'static str,
    eyebrow: &'static str,
    metric: &'static str,
    title: &'static str,
    body: &'static str,
    tags: Vec<&'static str>,
) -> impl View {
    let state = use_docs_state();

    let tag_views: Vec<AnyView> = tags
        .into_iter()
        .map(|tag| AnyView::new(PillBadge::new(tag.to_string())))
        .collect();

    Node::new()
        .test_id(test_id)
        .style(move || {
            let theme = state.theme();
            TypedStyle::new()
                .flex_1()
                .min_width_px(0.0)
                .flex_col()
                .justify_content(FlexJustify::SpaceBetween)
                .gap(16.0)
                .padding(22.0)
                .radius(14.0)
                .bg(theme.surface.base)
                .border(1.0, theme.border.default)
        })
        .child(
            Node::new()
                .style(TypedStyle::new().flex_col().gap(8.0))
                .child(Text(eyebrow).style(move || {
                    TypedStyle::new()
                        .font_size(11.0)
                        .font_weight(700)
                        .color(state.theme().text.link)
                }))
                .child(Text(metric).style(move || {
                    TypedStyle::new()
                        .font_size(30.0)
                        .font_weight(800)
                        .color(state.theme().text.primary)
                }))
                .child(Text(title).style(move || {
                    TypedStyle::new()
                        .font_size(15.0)
                        .font_weight(700)
                        .color(state.theme().text.primary)
                }))
                .child(Text(body).style(move || {
                    TypedStyle::new()
                        .font_size(13.0)
                        .color(state.theme().text.secondary)
                        .line_height_ratio(1.5)
                })),
        )
        .child(
            Node::new()
                .style(TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0))
                .children(tag_views),
        )
}
