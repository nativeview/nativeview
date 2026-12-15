# Native View Engine reassessment

15 December 2026 · baseline `9ea977c8b` · macOS, Apple M1 Ultra

**Hold the broad external release claim.** A new Rust developer can fail at dependency resolution, compilation of the published SDK, and compilation of the current starter source for three independent reasons. After entry, ordinary operations can crash a renderer, redirect state changes or lose committed work. Each has a small reproducer. None requires a rewrite to address.

My product recommendation is to make the first promise narrower and testable. A Rust team should be able to add a stateful screen to an existing app, ship it on two platforms and keep user state correct through edits, backgrounding and upgrades. Preserve the many rendering options while measuring how much application code and behavior that promise actually shares. Evidence here establishes engineering risks. It cannot establish market demand.

Read the [platform analysis](platform.md) for the event traces and source locations, [experiments](experiments.md) for runnable probes and [design review](design.md) for alternatives, research and strategy. No fixes are implied by this report.

## Release findings

### R1 · The published dependency graph changes after publication

From outside the workspace create a fresh edition 2024 binary with an empty main for each row and run `cargo check`. The package registry is time dependent. Keep each resolved graph with the release evidence.

| Dependency on nativeview | Observed outcome |
|---|---|
| Version 0.1 with desktop, as in README.md line 93 | Only 0.1.0-rc.1 matched the package name. Cargo excluded it from the stable requirement. |
| Exact =0.1.0-rc.1 with desktop | E0063 in nativeview-motion 0.1.0-rc.1 at src/interpolate.rs line 58. VisualSnapshot gained five fields in the resolved tables 0.1.0. |
| Exact RC, default features, referencing NvSceneView as in scripts/smoke-release.sh lines 97–112 | Same failure |
| Desktop RC plus exact RC tables | Additional incompatible config initializers and a nonexhaustive Dimension match |
| Desktop RC seeded with Cargo.lock from the published nativeview RC crate | Passed |

Cargo [allows a prerelease requirement to select compatible stable releases](https://doc.rust-lang.org/cargo/reference/specifying-dependencies.html#pre-releases). The published motion manifest lines 73–74 allow this. Pinning the facade leaves its dependency edges free. A successful check at publication can subsequently expire. The existing external check is worth retaining.

**Decision.** Generate exact requirements on release-coupled internal edges from the publishing source. Exercise the resulting graph in a staged registry with a newer sibling version present before publishing. Retain normal ranges for genuinely independent packages. For the existing RC, publish a corrected cohort and verify its instructions with empty consumer projects and fresh resolution. A workspace lockfile alone cannot protect downstream libraries. Also check the literal README command whenever any member publishes. Record which releases remain installable.

### R2 · The umbrella API leaks the macro implementation crate

Create an external binary with only a path dependency on packages/nativeview and feature headless. Copy packages/nativeview/examples/01_counter_headless.rs to src/main.rs. Both component and view expansion report E0433 for nativeview_view. Adding packages/core/view as a direct dependency alone produced a seven-node tree with Count 0 and the increment button.

An independent library containing the literal lib_rs template from packages/tools/cli/src/new.rs with its core and ui features and defaults disabled failed the same way. Adding the same dependency cleared compilation. This exercised the native template source, excluding web configuration and CLI execution.

The macro emits absolute implementation paths, including packages/core/view-macros/src/component/builder.rs lines 60–87 and 251–259 and view_macro/interp.rs line 118. The umbrella crate itself has that dependency. Its consumer does not inherit the name.

**Decision.** Resolve one supported macro expansion root per invocation and qualify generated support paths through it. Support the actual imported facade name including Cargo renames. Keep direct view usage valid. A documented second dependency is simpler but leaks version coordination into every app. Test emitted projects in isolation, including a renamed dependency, component props, interpolations, an event and an actual rerender. Checking generated strings cannot establish name resolution.

### R3 · CoreText fallback crashes two applications

The Kitchen Sink suite trapped during styling showcase rasterization. A serial rerun trapped in the theme and dynamic type test. Studio trapped in its Markdown editor. All three OS reports identified CFRelease(NULL) through resolve_family_paths. Running serially excludes concurrent test execution as a necessary condition.

In packages/backends/skia/src/text/apple.rs lines 65–77, `then_some(Self(ptr))` eagerly constructs an owner even for null. Discarding that value runs Drop. The query at lines 166–215 expects missing results to permit fallback. Extracting imports at lines 9–12 and definitions at 19–215 into a Rust 2024 binary and calling `resolve_family_paths("UnlistedFamilyZXQ987")` reproduced SIGTRAP. Changing only the constructor to lazy `then(|| Self(ptr))` in the isolated copy returned Helvetica. Helvetica, Times and Menlo also resolved.

**Decision.** Make non-null ownership structural using NonNull at construction and distinguish borrowed references. Exercise a missing family in a subprocess so a future trap leaves the suite diagnosable. Then rerun both complete application suites. The isolated control demonstrates the mechanism only.

### R4 · Reactive handles can write another application's state

Two independent ReactiveRuntime instances allocated their first i32 signals at 0@1. With no runtime entered the first handle correctly reported NoCurrentRuntime. In the empty second runtime it reported Disposed. Once that runtime allocated its first signal the foreign handle compared equal, read 22 and changed it to 99. A split writer changed it again to 77. Reentering the first runtime returned the original 11. A LocalSignal also changed the other runtime's value. Sending the flat handle to a new thread changed a third runtime's 33 to 88. Debug and release agreed.

See packages/core/reactive/src/signal/mod.rs lines 25–49 and 337–347, state_slab/mod.rs lines 270 and 337, runtime/mod.rs lines 15–21 and 329–333. The slot generation protects reuse inside a slab. The current thread supplies the slab. Even Trigger's explicit owner checks in signal/handles.rs are debug-only.

**Decision.** Separate compact local slots from public owner-qualified handles. Check the owner before access, subscription, comparison and disposal in optimized builds. Preserve identity through split and erased handles. Keep serialized keys independent of process-local ownership and rebind explicitly on restoration. Thread affinity alone misses nested runtimes. Measure handle density and read latency against a generatively scoped API before committing to a representation. This is demonstrated logical cross-talk. No claim of memory unsafety or frequency in single-runtime applications follows.

### R5–R9 · Ordering, text and platform semantics

| Finding | Evidence | Required outcome |
|---|---|---|
| R5 Widget snapshot advances past unsettled operations | Reproduced value reversal and loss of one committed operation out of 258 | Drain preserves the fold at fixed time, including noncommuting operations |
| R6 Text reset matches an old echo | Java probe and contradictory cross-language test expectations | Explicit replacement wins even when its text equals an intermediate edit |
| R7 Windows queued accessibility target loses epoch | Conditional source trace | Replacement between enqueue and execution cannot redirect an action |
| R8 Generic accessibility projection and disclosure semantics | Source comparison | Preserve generic live announcements and make repeated Expand idempotent |
| R9 Live presentation cancellation scope differs | Documented behavior with a composition hazard | Distinguish cancellation by owner from cancellation across the package |

See [platform analysis](platform.md) for counterarguments, severity and verification plans. A documented package-wide cancel can be correct in isolation while remaining surprising when both modules are installed.

## Engineering feedback

**R10 · Stale artifact contaminates a restoration test.** Studio's tier2_cdylib test failed in isolation at examples/studio-workspace/tests/suite/app.rs line 489 with SchemaMismatch. Lines 461–474 build only if the hardcoded target/debug library is absent. Rebuilding nativeview-studio-workspace and running the identical test executable passed. Use the actual Cargo artifact of the test run and separately test incompatible snapshots as an intentional negative case. This evidence does not establish a hot-reload algorithm defect.

**R11 · History insertion costs depend on batching.** The controller forwards each prepend through SizeModel to FenwickSizeTree, where non-tail insertion moves the suffix, inserts bits and rebuilds the tree (packages/framework/virtual-list/src/fenwick.rs lines 344–365). At 100,000 rows, 50 individual prepends took 27.91 ms versus 0.59 ms for one page. At one million the corresponding samples were 292.78 ms and 6.06 ms. Release binary, every seventh item measured, one warmup, sample 16 of 30 sorted durations. Assertions cover total extent, measured count and the first measured index. Setup and rendering excluded.

Preserve the existing batch API. Trace actual pagination first. If incremental arrivals must remain independently visible, compare a segmented prefix index with the current tree on random queries, memory, resizing and anchor stability. The probe does not show real applications issue 50 individual mutations or drop frames.

## Verification boundary

Ran cargo test --locked with --tests for nativeview-reactive, nativeview-query, nativeview-ssr and nativeview-virtual-list. All 219 passed, including streaming hydration, reentrant cancellation and virtualized fling coverage. The Issues API, client and server targets passed 32 tests. Kitchen Sink and Studio suites stopped at the traps above. Component tests and static platform comparisons cannot certify screen-reader output, device lifecycle, OS delivery or browser behavior.

This is a risk-directed assessment. It includes a real registry consumer, local external consumers, application suites, native CoreText, Rust and Java probes and source comparisons. It does not cover every public API, live host, hardware configuration or an independent developer study. The priorities reflect consequence and reproducibility, not prevalence.
