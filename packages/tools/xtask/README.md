# `nativeview-xtask`

Monorepo contributor and release maintainer tooling (`publish = false`), invoked via `cargo xtask <command>`.

## Commands

- `cargo xtask codegen abi [--check] [--out <dir>]` — regenerate or drift-check all host ABI, word-table, policy, flat-op codec, and Direct-FFI bindings across C++, Swift, Java/Kotlin, Dart, and TypeScript.
- `cargo xtask inspect` — run the headless `nativeview-view` surface probe and dump layout rects.
- `cargo xtask progress <status|set|snapshot|check>` — inspect and validate `docs/progress.json` and `docs/progress-history.jsonl`.
- `cargo xtask bench [capture|compare|record|check|paired]` — run multi-backend profiler, v2 benchmark regression checks, or paired A/B/B/A comparisons.
- `cargo xtask bench-paired --a <cmd> --b <cmd>` — alternating A/B/B/A hardware-counter paired release benchmark runner with Bonferroni-corrected bootstrap CIs.
- `cargo xtask new <module|scene-fact>` — scaffold new workspace capability modules and scene facts via `nativeview-scaffold`.
- `cargo xtask prerender` — pre-bake Frame-0 `frame0.nv02` keyframes for workspace or external `cdylib` apps.
- `cargo xtask docs-site <check|build|dev>` — run the monorepo `nativeview-docs-site` documentation build and example bundling automation.
