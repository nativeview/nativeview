# `nve-adaptive-paint`

Standalone opt-in NVE adaptive paint capability module (`packages/modules/adaptive-paint`).

- Owns `AdaptivePaint` (`nve.adaptive_paint`, 4-word sparse table), `SystemColor`, `SemanticTone`, `AdaptiveColor`, and `AdaptivePaintSpec`.
- Emits generated C/C++, Swift, Java, Dart, and TypeScript table mirrors via `nve codegen abi`.
- Optional `dioxus` feature implements `nve_dioxus::StyleExtension` and `AdaptiveStyleExt` for `TypedStyle` without coupling `packages/core/*` to this module.
