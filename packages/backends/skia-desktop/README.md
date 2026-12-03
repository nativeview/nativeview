# `nve-backend-skia-desktop`

Module-free Skia desktop windowing, GPU swapchain presentation, input/IME/scroll/drag routing,
hot-reload, and multi-window host runtime built on `winit` and `nve-backend-skia`.

Optional capabilities (OS host services, component table systems, accessibility tree adapters,
debug overlays, and native pasteboards) are injected by thin runnable shells such as
`hosts/skia-shell` through [`DesktopHostBridge`], [`A11yWindowAdapter`], [`DebugOverlayHost`],
and [`TextExchange`].
