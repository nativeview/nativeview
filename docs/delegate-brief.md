# Delegate brief lines

Every implementation brief (see `AGENTS.md`, *Delegation & landing*) includes:

> **Placement:** new capability logic → module leaf via an extension point (see [design/archive/backend-slimming.md](design/archive/backend-slimming.md) §3.2); shared policy → `packages/core` + scene fact / Direct-FFI / generated constants. Backend or host edits beyond rendering/glue need a reviewed `BACKEND_SUBMODULES` entry with justification (`packages/tools/arch-invariants/src/placement/`); no hand-copied constants in hosts. A slice that moves code out lowers the LOC ceilings and deletes stale placement rows in the same commit.
>
> **Landing:** commit and `land` immediately in small slices, even when tests fail (seconds, no gate); then run `test_changed` and land fixes for your failures forward. Never hold finished work for green checks. Never run `scripts/check-all.sh` or the workspace suite and never wait for verification; a red you caused arrives in your thread as a fix request: fix it forward, never revert.
>
> **Existing machinery:** before hand-writing any FFI struct/header, wire codec, constant table, policy, or test harness, audit what `nativeview-abi` (`#[derive(NvAbi)]` / `abi_consts!` / `abi_callbacks!`), `nativeview-codegen` (`spec/*.nv.rs`, `nv_policy!`, `NvTable`, `SceneFacts`), `nativeview-codec`, and `nativeview-test-support` already generate or provide, and extend them instead (`[INV:single-source-generated-abi]`).
>
> **Craft & docs honesty:** optimize for real user value and long-term quality — never chase arbitrary metrics or L0–L4 grades (they evolve passively from real shipped work, never as targets or marketing badges). Write user-facing docs and READMEs for app developers using verified APIs from live examples/tests, plain factual prose without promotional adjectives (`flagship`, `high-performance`, `seamless`, `blazing`, `world-class`), and without irrelevant internal plumbing (hex service IDs, raw word counts). Read your rendered output as a first-time user before landing.
>
> **Live OS verification:** whenever implementing or extending any UI, rendering, or OS capability feature, verify it live on every locally runnable OS host (Web Chrome CDP with visual screenshot inspection, Skia desktop, macOS AppKit/SwiftUI, iOS Simulator and Android Emulator via T3 `device_*` tools, Flutter) and fix real OS layout/focus/interaction/styling issues exposed — do not stop at unit or mock tests alone.
