# `nativeview-adaptive-paint`

Standalone opt-in NV adaptive paint capability module (`packages/modules/adaptive-paint`).

- Owns `AdaptivePaint` (`nv.adaptive_paint`, 4-word sparse table), `SystemColor`, `SemanticTone`, `AdaptiveColor`, and `AdaptivePaintSpec`.
- Emits generated C/C++, Swift, Java, Dart, and TypeScript table mirrors via `nv codegen abi`.
- Optional `dioxus` feature implements `nativeview_dioxus::StyleExtension` and `AdaptiveStyleExt` for `TypedStyle` without coupling `packages/core/*` to this module.
