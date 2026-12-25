<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-widgets-view`

[![crates.io](https://img.shields.io/crates/v/nativeview-widgets-view.svg)](https://crates.io/crates/nativeview-widgets-view)
[![docs.rs](https://docs.rs/nativeview-widgets-view/badge.svg)](https://docs.rs/nativeview-widgets-view)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-widgets-view) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/widgets/view)

Lean `nativeview-view` integration leaf for `packages/modules/widgets`.

Exposes:
- [`producer`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=producer): [`ViewWidgetProducer`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=ViewWidgetProducer), [`ViewWidgetProducerBuilder`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=ViewWidgetProducerBuilder),
  [`ViewWidgetBatchSession`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=ViewWidgetBatchSession), [`WidgetEntryState`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=WidgetEntryState), and [`use_widget_entry`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=use_widget_entry) /
  [`try_use_widget_entry`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=try_use_widget_entry).
- [`frame`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=frame): heap-pinned, `Send + Sync` [`OwnedWidgetFrame`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=OwnedWidgetFrame) snapshots of `NvSceneView`.
- [`worker`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=worker) (non-wasm): optional zero-Tokio single-thread [`WidgetLocalWorker`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=WidgetLocalWorker) with LRU
  session cache and configurable idle TTL eviction.
- [`widget_style`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=widget_style): [`widget_style()`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=widget_style) / [`WidgetStyleBuilder`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=WidgetStyleBuilder) / [`widget_style_modifier`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=widget_style_modifier)
  writing `nv.widget.style` directly via `nativeview_view::Modifier` or `&mut Transaction`.
- [`action`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=action): [`WidgetActionCallExt`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=WidgetActionCallExt), [`WidgetActionModifier`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=WidgetActionModifier), [`widget_action_effect`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=widget_action_effect),
  [`WidgetDomainDispatcher`](https://docs.rs/nativeview-widgets-view/latest/nativeview_widgets_view/?search=WidgetDomainDispatcher), and press/toggle/RPC action modifiers writing `nv.widget.action`
  directly onto `NodeStore`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
