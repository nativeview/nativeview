# Upstream Issues (`docs/UPSTREAM.md`)

Known bugs, quirks, and footguns discovered in upstream dependencies or platform toolkits, along with our local mitigations. Whenever an agent or delegate hits a real upstream issue, append a concise entry here with exact version/file/workaround details.

---

### React Native Yoga (`yogacore`)

- **`StyleValuePool` float-to-int overflow UB on large scalars**
  - **Observed**: `StyleValuePool::isIntegerPackable` does `static_cast<int32_t>(f)` before its range check, so any setter value with `|v| >= 2^31` (or `±inf` on number setters such as `flexGrow`) is float-cast-overflow UB (`StyleValuePool.h:182` under UBSan).
  - **Upstream**: fixed by react/yoga#2075 (`3a201ff4`, 2026-11-26), not yet in a release (v3.2.2) nor in React Native's vendored copy.
  - **Mitigation**: `packages/modules/layout-yoga/c_api/yoga_shim.cpp` only forwards finite, non-negative size values into Yoga setters. Style scalars with `|v| >= 2^31` are not range-clamped there yet: keep them out of Yoga-laid-out trees (the default Taffy engine is unaffected) until the upstream fix ships.
- **Detached `YGNodeRef` returns `NaN` layout metrics**
  - **Observed**: Reading `YGNodeLayoutGet{Left,Top,Width,Height}` on a node that was never laid out or was detached returns `NaN`, which triggers AppKit's `_NSViewValidateGeometry` `SIGTRAP` if forwarded into `NSView.frame`.
  - **Mitigation**: `packages/modules/layout-yoga/c_api/yoga_shim.cpp` (`sanitize_finite`) maps non-finite `YGNodeLayoutGet*` results to `0.0f` before they become `NvLayoutRect`s, so hosts never see `NaN` frames.

### `web-transport-quinn 0.14.0` vs `rind-rustls 0.23.4`

- **Observed**: `rind-rustls 0.23.4` changed `rind_rustls::default_provider()` from returning `Option<CryptoProvider>` to returning `CryptoProvider` directly, breaking `web-transport-quinn 0.14.0` (`src/crypto.rs:61`, `.map(Arc::new)`) on fresh lockfile resolves.
- **Mitigation**: `packages/core/wire/Cargo.toml` constrains `rind-rustls = ">=0.23.0, <0.23.4"` so crates.io consumers resolve `0.23.3` until `web-transport-quinn` ships a compatible release.

### Dioxus (`dioxus-core 0.7.10`)

- **Nested `Text` wrapper/leaf split for inline literals**
  - **Observed**: `text { style: "...", "literal" }` emits a styled parent `Text` element wrapping an unstyled child `Text` leaf node, so host shells that don't inherit text styles render invisible or unstyled leaves.
  - **Mitigation**: `packages/core/dioxus/src/lib.rs` propagates `text_color` and `font_size` from styled parent `Text` nodes down to unstyled child `Text` leaves, and `nv::host::inherit_text_style` (`packages/core/host-cxx`) plus the other `host-*` readers resolve inherited typography; native hosts mount wrapper `Text` nodes with children as containers and leaf `Text` nodes as native text labels.
- **2 unavoidable heap allocations per bubbling event**
  - **Observed**: `Event::new` boxes `Rc<RefCell<EventMetadata>>` (the field is `pub(crate)`, so it cannot be reused) and `Runtime::handle_bubbling_event` collects listeners into a fresh `vec![]` per event.
  - **Mitigation**: `packages/core/dioxus/src/events.rs` reuses all NV-side payload `Rc<T>` slots and string capacity; `packages/core/dioxus/tests/zero_alloc.rs` pins exactly 2 allocs per bubbling event so any NV-side regression fails. A fork patch (metadata/listener scratch reuse in `nativeview/dioxus`) would reach 0.
- **Event attribute `"on"` prefix mismatch**
  - **Observed**: `WriteMutations` delivers event attributes prefixed with `"on"` (e.g., `"onclick"`), while `VirtualDom::runtime().handle_event` expects the unprefixed name (`"click"`).
  - **Mitigation**: `packages/core/dioxus/src/lib.rs` strips the leading `"on"` via `attr.name.get(2..)`.
- **`anyhow` `std` feature drags backtrace printing + `rustc-demangle` into wasm**
  - **Observed**: dioxus-core depends on `anyhow` (1.0.105) with default features; `std` makes every error capture a `std::backtrace::Backtrace` whose `Debug`/`Display` printer links `rustc-demangle` (~19 KB raw, −12 KB brotli on the counter wasm), reachable through a vtable so it survives fat LTO and `-Cpanic=immediate-abort`, although wasm32-unknown-unknown never captures frames.
  - **Mitigation**: fork `nativeview/dioxus@nativeview/v0.7.10-wasm-size` (commit `6f7e0d1`, pinned by rev `e617997` in the root `[patch.crates-io]`): the dioxus workspace dep is `anyhow = { default-features = false }` and every member that needs `std` opts back in (Cargo ignores a member's `default-features = false` when the workspace dep enables defaults). no_std anyhow uses `core::error::Error`, so no backtrace or demangler is linked and `build.sh` no longer snips anything. Drop the patch once upstream takes it.
- **`HashSet<ReactiveContext>` uses std `RandomState`** (dioxus-core + dioxus-signals): links SipHash-1-3 and random-key init into wasm although `rustc-hash` is already a dependency. Mitigation: `FxHashSet` in the same fork (`91dd6d5`, −0.6 KB br), with a hasher-generic `SubscriberList` impl so external std `HashSet` subscriber lists keep compiling.
- **`subsecond 0.7.10` has an unconditional wasm32 dependency on wasm-bindgen/js-sys/web-sys/wasm-bindgen-futures** (its browser patch loader). A wasm linked *without* the wasm-bindgen CLI keeps every js-sys `__wbindgen_describe_*` export: counter 299 KB → 521 KB raw (+38 % brotli). Mitigation: the fork (`e617997`) puts the loader behind an opt-in `wasm-patching` feature (enabled by dioxus-devtools); without it `apply_patch` returns an explicit `PatchError`.
- **Opt-in `[patch.crates-io]` fork for size-sensitive consumer apps**: Published `nativeview*` crates compile cleanly against upstream crates.io `dioxus-core 0.7.10` with zero git dependencies (neither `nativeview-dioxus` nor `nativeview-ui` forwards `dioxus-core/subsecond`). Consumer workspaces targeting strict WASM Brotli budgets or iOS WidgetKit `.appex` memory ceilings may opt into the `nativeview/dioxus` fork in their own root `Cargo.toml` while the upstream PRs merge:

  ```toml
  [patch.crates-io]
  dioxus-core = { git = "https://github.com/nativeview/dioxus", rev = "482fc36a17352c2a7e40694b5d8c0f2ea9f746f8" }
  dioxus-core-macro = { git = "https://github.com/nativeview/dioxus", rev = "482fc36a17352c2a7e40694b5d8c0f2ea9f746f8" }
  dioxus-core-types = { git = "https://github.com/nativeview/dioxus", rev = "482fc36a17352c2a7e40694b5d8c0f2ea9f746f8" }
  dioxus-rsx = { git = "https://github.com/nativeview/dioxus", rev = "482fc36a17352c2a7e40694b5d8c0f2ea9f746f8" }
  dioxus-signals = { git = "https://github.com/nativeview/dioxus", rev = "482fc36a17352c2a7e40694b5d8c0f2ea9f746f8" }
  generational-box = { git = "https://github.com/nativeview/dioxus", rev = "482fc36a17352c2a7e40694b5d8c0f2ea9f746f8" }
  subsecond = { git = "https://github.com/nativeview/dioxus", rev = "482fc36a17352c2a7e40694b5d8c0f2ea9f746f8" }
  subsecond-types = { git = "https://github.com/nativeview/dioxus", rev = "482fc36a17352c2a7e40694b5d8c0f2ea9f746f8" }
  ```
- **Symbol names can blame a crate that is not linked**: after fat LTO, identical monomorphisations are merged and keep the first instantiating crate's mangled name. The std built by `-Zbuild-std` makes `<[u8]>::starts_with` show up as `…14rustc_demangle` in the name section although its callers are nativeview-dioxus/nativeview-abi and no demangler code ships. Check callers before chasing such a symbol.
- **`subsecond` / `tracing` look heavy in twiggy but cost 0 bytes in release**: `HotFn::try_call` short-circuits on `!cfg!(debug_assertions)` and twiggy names component bodies `<C as subsecond::HotFunction>::call_it`; tracing callsites fold away without a subscriber. No action needed.
- **wasm-split (`0.7.x` / `0.8.0-alpha.1`, fork `e617997`) crashes under fat LTO + `codegen-units = 1`** (walrus GC assertion `!self.dead.contains(&id)`; tracked in DioxusLabs/dioxus PRs `#5668`, `#5795`, `#5991`, `#6042`), and split routes render twice under SSR hydration (discussion `#5287`). Mitigation: not adopted; lazy islands (`packages/modules/island`) load independently built ES/WASM bundles via `document.__nvHost` until upstream `wasm-split` stabilizes.
- **CSS `anchor-scope` browser support**: Safari/WebKit and older Chromium versions lack full `anchor-scope` support for isolating CSS anchor names across multiple surfaces in one document. Mitigation: `packages/backends/web/src/document_host/scope.rs` (`write_scoped_anchor_ident`) and `packages/backends/web/src/overlay_anchor.rs` namespace anchor names per surface `data-nv-scope` + node so multiple surfaces on one page never collide even without `anchor-scope`.
- **`Runtime::spawn(scope, fut)` skips `scope.spawned_tasks` registration**
  - **Observed**: Calling `Runtime::current().spawn(scope, fut)` directly inserts a `LocalTask` into `Runtime.tasks` and enqueues it onto `dirty_tasks`, but does NOT register the task ID in `scope.spawned_tasks`. If `scope` unmounts before the task is polled, `remove_scope` fails to cancel the task and `VirtualDom::pop_task()` panics on `debug_assert!(self.scopes.contains(tasks.order.id.0))` (`scheduler.rs:155`); in release the future is polled after unmount and leaks until the `VirtualDom` drops. Still on main (`dioxus-vdom`). Reported: DioxusLabs/dioxus#6156, fix PR DioxusLabs/dioxus#6157 (repro: `docs/research/upstream-repros/dioxus-runtime-spawn-scope`).
  - **Mitigation**: Always spawn onto an ancestor scope via `Runtime::current().in_scope(scope, || dioxus_core::spawn(fut))` (used in `packages/framework/query-dioxus/src/bridge.rs`), which registers the task in `scope.spawned_tasks` so unmount cancels and drops it cleanly before `pop_work` runs.

### rust-analyzer (`0.4.3133`): string-parsed proc-macro output gets out-of-file spans

- **Observed**: `codeLens/resolve` (impls lens) panics `line-index … invalid offset` on every `#[derive(NvAbi)]` type whose expansion is long. rust-analyzer's proc-macro server `TokenStream::from_str` (`crates/proc-macro-api/src/token_stream.rs`, `SpanLike::derive_ranged`) keeps the call-site anchor but sets each token's range to its byte offset inside the parsed string, so ranges point past the derive and often past EOF. rustc gives such tokens `Span::call_site()`.
- **Upstream**: rust-lang/rust-analyzer#22482 (open); still on master `efc6ca7`. Contradicts `impl FromStr for TokenStream` ("All tokens in the parsed stream get `Span::call_site()` spans").
- **Mitigation**: `packages/core/abi-macros/src/lib.rs` (`parse_at_call_site`) re-spans every parsed token to `Span::call_site()`. Any new proc-macro that emits via `str::parse::<TokenStream>()` must do the same.

### kache (`0.28.1`, global `build.rustc-wrapper` in `~/.cargo/config.toml`): build-script runs replayed across checkouts

- **Observed**: kache's build-script run cache (default on macOS/Linux) did not bind a run to the checkout when its `cargo:rerun-if-changed` inputs were absolute paths, so a run recorded in one worktree was replayed in another together with its `OUT_DIR` files. `nativeview-docs-site`'s `embedded_docs_content.generated.rs` then held `include_str!("<other worktree>/docs/content/…")`, and everything building it (`cargo run -p nativeview-cli -- codegen abi`) failed with 37 `couldn't read …/t3-<deleted worktree>/docs/content/*.mdx` once that worktree was removed; `cargo clean -p` did not help because the cache re-served the output.
- **Upstream**: kunobi-ninja/kache#1420, fixed by PR #1425 (first released in v1.0.0, 2026-10-05). Related: #1853 (replayed paths outside `OUT_DIR` that no longer exist), #1688 (dep-info naming the storing worktree's target dir, cosmetic).
- **Mitigation**: build scripts declare `rerun-if-changed` paths relative to the package and write no absolute path into `OUT_DIR` (`include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../…"))`); `examples/nativeview-docs-site/tests/build_script_outputs.rs` locks both. Upgrade kache to ≥ 1.0.0. Escape hatches for one build: `KACHE_BUILD_SCRIPT_CACHE=0` (build-script run cache only; it has no config-file key), `KACHE_DISABLED=1`, or bypass the wrapper with `RUSTC_WRAPPER= cargo …` / `CARGO_BUILD_RUSTC_WRAPPER= cargo …`.

### kache: workspace crates replayed from another worktree, hangs and incremental sweeps under load

- **Observed (2026-11-29)**: in a fresh scratch `CARGO_TARGET_DIR`, kache served `nativeview-codegen` compiled in another worktree, so `nv codegen abi --check` "verified" with a binary lacking newly added Askama templates. Under heavy parallel load kache hung and swept `incremental.kache-auto` dirs under running builds.
- **Upstream**: kunobi-ninja/kache#2073 (daemon hangs/fails compiles under load, open), #1635 (adaptive incremental dirs), PR #1491 (incremental sweep vs. live builds).
- **Mitigation**: `nativeview-codegen`'s `build.rs` embeds the bytes of every template into the same compilation as the Askama code, and `nv codegen abi` fails via `verify_embedded_templates` when they differ from the checkout's `templates/` (changed / not embedded / removed). Per-worktree `CARGO_TARGET_DIR` and `BUILD_ROOT` ([iteration-speed.md](iteration-speed.md#local-acceleration-configuration)). Reliable escape hatch: `RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo …`.

### Robolectric native graphics (`robolectric 4.14.1`, `@GraphicsMode(NATIVE)`, macOS arm64)

- **Symptom**: the test JVM aborts (exit 134, test shown as `SKIPPED`) with `JniConstants F … Class not found: java/nio/FloatBuffer` (or `ShortBuffer`) when the first native image decode runs on background threads, e.g. the bitmap cache's decode pool.
- **Cause**: the native runtime resolves its `java.nio` classes lazily on first use; concurrent first use off the main thread makes `FindClass` fail fatally. No upstream Robolectric issue found; the same abort is reported downstream (e.g. ivanDsky/PuzzleBox#1325, biskyt/MyTVPlayer#60).
- **Mitigation**: tests inject `ManualExecutor` (`packages/backends/android/src/testFixtures/kotlin/io/github/nativeview/android/`) into `NvBitmapCache`, which runs decodes on the test's main thread at fixed points. That also makes the tests deterministic. Any future Robolectric test that decodes on real worker threads must first decode one image on the main thread.

### Rust `std` on `wasm32-unknown-unknown`

- **`std::time::Instant::now()` panics at runtime**
  - **Observed**: Calling `std::time::Instant::now()` inside `DioxusSurface::render_frame` causes an immediate runtime panic when booted in browser WASM (`hosts/web-shell`).
  - **Mitigation**: Target-gated `FrameTimer` in `packages/core/dioxus/src/lib.rs` (real `Instant` on native, no-op on `wasm32`).

### Xcode 27 / CoreSimulator / Swift 6.4 (`swiftlang-6.4.0.34.1`)

- **`Simulator.app` replaced by `DeviceHub.app`**
  - **Observed**: In Xcode 27, `/Applications/Xcode.app/Contents/Developer/Applications/Simulator.app` is absent (`open -a Simulator` fails with `Unable to find application named 'Simulator'`); the Simulator GUI lives at `/Applications/Xcode.app/Contents/Applications/DeviceHub.app`.
  - **Mitigation**: `cargo nv run -t ios-sim` (`packages/tools/cli/src/build/ios_bundle.rs::resolve_simulator_gui_app`) checks `$DEV_DIR/Applications/Simulator.app` first, falls back to `$DEV_DIR/../Applications/DeviceHub.app`, and keeps GUI launch non-fatal so `xcrun simctl install` and `launch` always succeed.
- **`swift-frontend -O` leaks ~32 GB RAM compiling `Collection` with compile-time `2^32` `endIndex`**
  - **Observed**: Under Apple Swift 6.4 (`swiftlang-6.4.0.34.1`, macOS 27.2.0), compiling a zero-sized `Collection`/`RandomAccessCollection` whose `endIndex` is a computed constant `Int(UInt32.max) + 1` under `-O` or `-Osize` (with or without `-wmo`, even if the type is unreferenced) causes `swift-frontend` to spin at 100% CPU and consume ~32 GB RSS (8 B per element; scales linearly). Cause: SIL `ObjectOutliner.getInitialization` eagerly allocates one slot per tail element of the `alloc_ref [tail_elems $UInt8 * 4294967296]` in the specialized `_copyCollectionToContiguousArray`. Reported: swiftlang/swift#94725 (repro: `docs/research/upstream-repros/swift-collection-endindex-oom`). https://github.com/swiftlang/swift/issues/94725
  - **Mitigation**: Keep `endIndex` as a stored `let endIndex: Int` property (`packages/core/host-swift/Tests/NativeViewHostTests/BinCodecTests.swift`, `HugeBytes(endIndex: Int(UInt32.max) + 1)`), which drops peak `swift-frontend` RSS from ~32 GB to ~155 MB and compile time to ~1.2 s.
- **Synthesized `Equatable` warns on a `Double` field named `nan`**
  - **Observed**: For `struct S: Equatable { var nan: Double }`, the compiler-synthesized `==` compares `lhs.nan == rhs.nan`, and the comparison lint misreads it as the static `.nan` (`<unknown>:0: warning: '.nan' == '.nan' is always false`), so `-warnings-as-errors` fails the build. Generated hybrid structs synthesize `Equatable`, so a spec field `nan: f64` hits it.
  - **Mitigation**: Avoid a `Double` / `Float` field named `nan` (the Swift e2e fixture `packages/core/codegen/tests/fixtures/swift_edge_hybrid.rs` uses `not_a_number`).
- **Clang importer drops C arrays of more than 4,096 elements**
  - **Observed**: `lib/ClangImporter/ImportType.cpp` imports a C array `T a[N]` as an `N`-tuple and returns no type when `N > 4096` (SR-4548, swiftlang/swift#47125), so such a struct field silently vanishes from Swift; `T a[1]` imports as a plain `T` (a 1-tuple), and nested arrays as nested tuples that compile slowly well below the cap.
  - **Mitigation**: hybrid validation caps every `[T; N]` at 4,096 elements with all dimensions multiplied (`MAX_FIXED_ARRAY_ELEMENTS`, `packages/core/hybrid-spec/src/schema/validate/types.rs`); the generated Swift copies C arrays through `withUnsafe(Mutable)Bytes(of:)`, so the `N = 1` scalar import needs no special case.

### macOS 27 SkyLight under AddressSanitizer

- **Intermittent `global-buffer-overflow` creating an `NSWindow`**
  - **Observed**: About 1 in 8 runs of the ASan-instrumented `macos_os_modules_test` aborts inside `-[NSWindow initWithContentRect:…]`. The overflowing read is the private SkyLight's `memcpy` in `SLSCopyRegionSerializedBytes` (← `SLSSetWindowOpaqueShape` ← `SLSNewWindowWithOpaqueShape`), with no NV frame below `NvMacWindowManager openWindowWithSurfaceId:`. No public report was found (searched 2026-11-29). It is the same class as ASan false positives on OS-owned globals (google/sanitizers#274).
  - **Mitigation**: none yet. Re-run the test; do not treat it as an NV memory bug unless an NV frame appears in the stack.

### GTK 4 (`gtk4 4.24.2`)

- **`gtk_fixed_get_child_position` returns the last *allocated* offset, not the put/move position**
  - **Observed**: In GTK 4.24.2 (unchanged on main), `gtk_fixed_get_child_position` uses `gtk_widget_compute_point`, i.e. the child's allocation: it returns `(0, 0)` until the first size-allocate (e.g. headless CTest fixtures) and the old position after `gtk_fixed_move` until the next allocation. Mapping/rooting is irrelevant. The docs promise the put/move translation. Reported: GNOME/gtk#8579 (repro: `docs/research/upstream-repros/gtk-fixed-child-position-unmapped`).
  - **Mitigation**: Read child translation from `gtk_fixed_get_child_transform` + `gsk_transform_to_translate` (see `hosts/gtk-shell/tests/gtk_shell_test.cpp`).
  - https://gitlab.gnome.org/GNOME/gtk/-/work_items/8579
- **macOS GDK backend crashes on `gdk_clipboard_set_content(cb, NULL)`**
  - **Observed**: On macOS (`gtk4 4.24.2`), calling the documented `gdk_clipboard_set_content(cb, NULL)` clear API emits `Gdk-CRITICAL` assertions (`GDK_IS_CONTENT_PROVIDER (provider)`) inside `_gdk_macos_clipboard_claim` and dereferences a `NULL` formats pointer inside `-[GdkMacosPasteboardItemDataProvider types]` (`SEGV` under ASan).
  - **Mitigation**: On `#if defined(__APPLE__)`, `packages/modules/clipboard/gtk/NvClipboardGtk.cpp` (`GtkClipboardHost::clear`) sets an empty union provider (`gdk_content_provider_new_union(nullptr, 0)`) instead of `nullptr`, exposing zero formats/types so `hasText()` returns `false`, `readText()` returns `nullopt`, and `readTextAsync()` resolves to `(OK, nullopt)` cleanly without crashing GDK-macOS; Linux/Wayland/X11 continues calling `gdk_clipboard_set_content(cb, nullptr)`.
- **`g_main_context_invoke_full()` runs callbacks synchronously off-thread when default `GMainContext` is unowned, and `g_cancellable_cancel()` runs `GtkFileDialog` teardown synchronously on the caller's thread**
  - **Observed**: Between `g_main_context_iteration` calls (e.g. pumped hosts or tests), `g_main_context_invoke_full(g_main_context_default(), ...)` temporarily acquires the unowned default context on the calling worker thread and executes UI work off-thread. Similarly, calling `g_cancellable_cancel()` off-thread on a `GtkFileDialog` cancellable synchronously triggers `gtk_native_dialog_hide` / `gtk_file_chooser_native_quartz_hide` -> AppKit `-[NSSavePanel _reallyDoOrderWindow:]` (`SIGTRAP`) off the main thread.
  - **Mitigation**: `cxx/include/nv/os_modules/ui_dispatch_gtk.hpp` always marshals off-thread work and `cancel_g_cancellable_on_gtk_main()` via `g_idle_source_new()` + `g_source_set_priority(..., G_PRIORITY_DEFAULT)` + `g_source_attach(..., g_main_context_default())` so callbacks execute strictly on the thread iterating the default `GMainContext`.

### AppKit (macOS 14+, observed on macOS 27.2)

- **Cooperative activation: a process started from a shell cannot activate itself**
  - **Observed**: `-[NSApplication activate]` (and the deprecated `activateIgnoringOtherApps:`, now a no-op flag) in `applicationDidFinishLaunching:` leaves `NSApp.isActive == NO` and `keyWindow == nil` for `hosts/macos-shell/build/nv_macos_shell` launched from a terminal: the system only grants activation the active app yields or a user action.
  - **Mitigation**: `NvAppleContainerView` returns YES from `acceptsFirstMouse:`, so the first click on the inactive window both activates it and presses (`macos_hit_test_test`). Launching through LaunchServices (`open`) activates normally.
- **AppKit attaches its own `NSControlGestureRecognizer` to `NSTextField`s in a live window**
  - **Observed**: A non-editable label gains a recognizer it was never given once its window handles a click, so a `gestureRecognizers.count > 0` "is pressable" test made pass-through labels swallow hits.
  - **Mitigation**: Pressable views carry `NvAppleNodePressRecognizer`; pass-through views check for that class (`nv::apple::takes_node_presses`).
- **`NSTextFieldCell` pads its text by a private, alignment-dependent inset**
  - **Observed**: A borderless wrapping label lays out its text 2 pt in from each side, but 4 pt per side when the paragraph is centered (`cellSize` = text width + 4 pt left / right / natural / justified, + 8 pt centered; independent of font and size). A measurer adding a fixed 4 pt made every centered label (buttons, badges) wrap its last word or glyph onto a hidden second line: "Compac", "Dange", "en-".
  - **Mitigation**: `NvLabelCell` (`hosts/macos-shell/NvMacLabelField.mm`) sizes and draws on `NvAppleTextLayout`, and selects through its own field editor on the same container and baselines, (`hosts/apple-common`), the zero-inset TextKit layout `native_paragraph_measure` and the hit test use; `macos_text_fit_test` asserts no ink outside the measured box.
- **An unbezeled `NSTextField` lays text out 2 pt inside its cell's drawing rect, and the field editor ignores `drawingRectForBounds:`**
  - **Observed**: `drawingRectForBounds:` reports no horizontal inset for a borderless, unbezeled cell, yet glyphs (drawn and edited) start 2 pt further in (the text field line fragment padding); a cell overriding `drawingRectForBounds:` draws there, but `editWithFrame:` / `selectWithFrame:` place the field editor from the frame they are given.
  - **Mitigation**: `NvInputCell` (`hosts/macos-shell/NvMacInputField.mm`) widens the CSS content box by that padding (`kTextFieldLinePadding`) and shifts the editor's frame by its drawing rect's offset from the stock one; `macos_text_fit_test` pins drawn and edited glyphs to the CSS content box.

### TextKit / Core Animation (macOS + iOS)

- **A fixed line height puts all its leading above the glyphs**
  - **Observed**: With `minimumLineHeight == maximumLineHeight`, TextKit sets the baseline at line height minus the font's natural descent (rounded as TextKit rounds it), so text sits low in its line box; CSS 2.1 §10.8.1 splits the leading evenly. A 15 pt button label at line height 22.5 drew 2.6 pt low. `NSBaselineOffsetAttributeName` is no fix: `boundingRect` / `usedRect` shrink the line by the offset, and negative offsets are ignored.
  - **Mitigation**: `NvAppleTextLayout` is the `NSLayoutManagerDelegate` of its own stack and sets each fixed line's baseline in `layoutManager:shouldSetLineFragmentRect:…baselineOffset:` from the fonts TextKit set on that line (fallbacks included); line rects, and so the measured size, are unchanged, and drawing, hit-testing and the field-editor frame read the same layout. `macos_text_fit_test` checks every line's cap top and baseline (soft-wrapped, hard-broken, `max_lines`, mixed sizes) and hit-test-vs-ink.
- **`NSStringDrawing` and `NSLayoutManager` break justified lines differently**
  - **Observed**: At a container width equal to a justified paragraph's own measured width, `boundingRectWithSize:` keeps a line that an `NSLayoutManager` stack wraps (e.g. "WWW iii 000" at its min-content width), so a box measured with one clips text drawn with the other.
  - **Mitigation**: `attributed_text_size` measures with the very `NvAppleTextLayout` labels draw (about 1–2x the cost of `boundingRect`).
- **`cornerRadius` above half the shorter side draws nothing**
  - **Observed**: A layer whose `cornerRadius` exceeds half its shorter side renders neither background nor border in the window server (`renderInContext:` still draws it), so `radius.full` (999) pills vanished; CSS scales such radii down (Backgrounds 3 §5.5).
  - **Mitigation**: `nv::apple::apply_corner_radius` clamps to half the shorter side, on style application and on every frame change in the reconciler; `macos_shell_test` rejects oversized radii across the kitchen-sink and studio apps.

### Qt 6 (`qtbase` / `qtdeclarative 6.12`, Homebrew split kegs)

- **Software scene graph: nodes added under a plain `QSGNode` render with identity state**
  - **Observed**: `QSGSoftwareRenderableNodeUpdater::updateNodes` seeds a node added after the first frame from `m_stateMap[parent]`, which only transform / opacity / clip / root nodes record (`BasicNodeType` just recurses). A child appended later to a plain `QSGNode` therefore draws at the origin with opacity 1 and no clip (RHI renderers are unaffected).
  - **Mitigation**: Every container whose children change after attachment is an identity `QSGTransformNode` or another state node; renderables are retained and updated in place (`hosts/qt-shell/NvQtSGBuilder.cpp`).
- **Software scene graph: `QSGClipNode` honours `clipRect()` only**
  - **Observed**: Non-rectangular clip geometry (rounded `overflow` clips) is ignored by the software adaptation; RHI backends stencil it.
  - **Mitigation**: None needed at runtime; `QT_QUICK_BACKEND=software` tests assert the clip node's geometry and check corner pixels on RHI backends only (`hosts/qt-shell/tests/qt_quick_test.cpp`).
- **`QAccessible::deleteAccessibleInterface` posts `ObjectDestroyed` itself**
  - **Observed**: Posting it manually before deleting reports every removed node twice; handlers receiving it may query the interface (and its owner) synchronously, including during the owner's destructor.
  - **Mitigation**: Only delete the interface; `NvQtQuickItem::impl()` is null during teardown so node interfaces turn invalid instead of dereferencing it.
- **Split Homebrew kegs: `find_package(Qt6 COMPONENTS Quick)` fails with only `CMAKE_PREFIX_PATH`**
  - **Observed**: Qt6 resolves components next to `Qt6Config.cmake` (qtbase) only; `Qt6Quick` lives in the `qtdeclarative` keg.
  - **Mitigation**: `hosts/qt-shell/CMakeLists.txt` also appends the kegs to `QT_ADDITIONAL_PACKAGES_PREFIX_PATH`.
- **Qt Widgets clip children to their parent for painting and mouse delivery**
  - **Observed**: A `QWidget` child never paints or receives mouse events outside its parent's rect (no `overflow: visible` equivalent), so content overflowing an `overflow: visible` node is neither visible nor hittable in `NvQtWidget` (Qt Quick's host-side `pick_in`, GTK 4's `gtk_widget_do_pick` with `GTK_OVERFLOW_VISIBLE`, Windows' `NvWinVisualTree::hit_test` and Apple's `NvAppleContainerView` all follow CSS).
  - **Mitigation**: None in Qt Widgets; use the Qt Quick item for CSS-exact overflow.
- **`QT_QPA_PLATFORM=offscreen`: `QStyleHints::setColorScheme` is a no-op**
  - **Observed**: Under the `offscreen` QPA plugin (`Qt 6.12`), `QGuiApplication::styleHints()->setColorScheme(Qt::ColorScheme::Dark)` leaves `colorScheme()` at `Qt::ColorScheme::Unknown` and does not emit `colorSchemeChanged`.
  - **Mitigation**: `QtSystemEnvHost` observes both `QStyleHints::colorSchemeChanged` (for real desktop QPA plugins) and `QEvent::ApplicationPaletteChange` (`QPalette::Accent`), and `hosts/qt-shell/tests/qt_direct_modules_test.cpp` tests live `QGuiApplication::setPalette` + `QStyleHints::setColorScheme` when supported by the active QPA.

### Eclipse OpenJ9 (`openj9 0.59.0` / OpenJDK 25.0.3) + Android SDK `d8` (`build-tools 36.0.0`)

- **GC stack-slot assertion (`ScavengerRootScanner.hpp:105`) during `d8` dexing**
  - **Observed**: When Eclipse OpenJ9 0.59.0 is the default `java` on `PATH` on macOS arm64, Android `build-tools/36.0.0/d8` crashes inside `ForkJoinPool` (`com/android/tools/r8/internal/n30.<init>(I)V`) with `Misaligned object` / `j9mm.479 ** ASSERTION FAILED ** at .../openj9/runtime/gc_glue_java/ScavengerRootScanner.hpp:105` and hangs for ~70s writing multi-GB core/javacore/snap dumps.
  - **Cause**: `j9localmap_LocalBitsForPC` (`runtime/stackmap/localmap.c`) always marks slot 0 of every `<init>` as an object, even after R8's `n30.<init>(I)V` legally `istore_0`s an int there; any GC in that frame scans the int. Every GC policy and `-Xint` fail; 0.59.0–0.63.0 and master affected. Reported: eclipse-openj9/openj9#25271 (repro: `docs/research/upstream-repros/openj9-d8-scavenger-assert`).
  - **Mitigation**: `cargo nv build/run -t android` (`packages/tools/cli/src/build/android_tools.rs`) detects OpenJ9 and switches `JAVA_HOME`/`PATH` to an installed HotSpot/JBR JDK (e.g., Android Studio JBR or Adoptium Temurin) before invoking `javac`/`d8`/`apksigner`/`gradlew`, and fails with a clear error when none is installed (no OpenJ9 option avoids the crash).

### iOS 27 Simulator SDK (`iPhoneSimulator27.0.sdk`, iOS 27.0 `24A434`)

- **Fatal `SIGTRAP` at launch without `UIScene` lifecycle adoption**
  - **Observed**: Apps linked against `iPhoneSimulator27.0.sdk` that still create a `UIWindow` in `UIApplicationDelegate` without `UIApplicationSceneManifest` / `UIWindowSceneDelegate` trap immediately on launch inside `UIKitCore`'s `___UIApplicationEvaluateRuntimeIssueForNoSceneLifecycleAdoption_block_invoke` (`EXC_BREAKPOINT` / `SIGTRAP`).
  - **Mitigation**: `packages/tools/cli/src/manifest_emit.rs::emit_ios_info_plist` emits `UIApplicationSceneManifest` (`NvIosSceneDelegate`) + `UILaunchScreen` into generated iOS `Info.plist` bundles, and `hosts/ios-shell/main.mm` creates the `UIWindow` via `initWithWindowScene:` inside `UIWindowSceneDelegate`'s `scene:willConnectToSession:options:`.
- **`WidgetRenderer_Default` interactive widget transition freezes on deep `_ConditionalContent` generic trees and `ProgressView(timerInterval:countsDown:)`**
  - **Observed**: On iOS 27.0 (`24A434`), two separate `WidgetRenderer_Default` interactive transition bugs leave tapped `Toggle(isOn:intent:)` / `Button(intent:)` controls visually dimmed or lagging 1 tap behind mid-blur even though `AppIntent.perform()` and `chronod` archive reloads succeed in ~120 ms: (1) recursive compile-time generic `switch` trees (`NvWidgetDepthStep` depth ≥ 4, expanding `4^N` `_ConditionalContent` branches) break transition diffing; (2) any interactive widget containing `ProgressView(timerInterval:countsDown:)` freezes/lags 1 tap behind on reload (reproduced with a single widget instance and a minimal Apple `StaticConfiguration` widget).
  - **Mitigation**: `NvWidgetNodeView` (`packages/modules/widgets/apple/Sources/NativeViewWidgetsProviderApple/NvWidgetViews.swift`) uses O(1) static-type `AnyView` recursion at container boundaries while keeping `.containerBackground(for: .widget)` and `.widgetURL(_:)` concretely hoisted on `NvWidgetRootView`, attaches `.overlay` / `.privacySensitive(true)` / `.widgetAccentable(true)` only when active (`NvWidgetViewModifiers.swift`), and passes `snapshotEpochS: scene.effectiveEpochS` to `NvProgressView` (`packages/modules/progress/apple/Sources/NativeViewProgressApple/NvProgressView.swift`) when `scene.root.hasInteractiveControls` is `true` so interactive widgets render determinate `ProgressView(value:total:)` while non-interactive widgets and standard apps retain `ProgressView(timerInterval:countsDown:)`.

### UIKit / Core Animation (`CAAnimation`)

- **`layer` holds the target value, not what is on screen**
  - **Observed**: During an animation, `view.layer` (the model layer) already holds the final value. A new animation whose `fromValue` is read from `view.layer` makes an interrupted animation jump to the old target and then animate from there.
  - **Mitigation**: Read `fromValue` from `view.layer.presentationLayer` (`layer.presentation()` in Swift). Fall back to `layer` when it is `nil`, which happens before the first commit. Then set the model value to the new target. This lets any animation be interrupted without a visible jump. To keep velocity across the interruption, use additive animations or a spring that carries the current velocity.

- **No public Qt blur that works under a plain `QGuiApplication`**
  - **Observed**: `QGraphicsBlurEffect` / `QGraphicsDropShadowEffect` need a `QGraphicsScene`, which segfaults without a `QApplication`, and the Qt Quick host runs embedded in `QGuiApplication` apps. `qt_blurImage` is exported from `QtGui` but no public or private header declares it. `MultiEffect` / `RectangularShadow` (`QtQuick.Effects`) are `QQuickItem`s and cannot interleave with one item's `QSGNode` tree. Measured: `QGraphicsBlurEffect` (`QualityHint`) is about Gaussian with `radius ≈ 2.1 sigma` (1.62 without the hint), and a 400×300 blur costs about 40 ms.
  - **Mitigation**: Box shadows blur through Qt SVG's `feGaussianBlur` (Qt ≥ 6.8, `QtGui` only, the SVG 1.1 three-box Gaussian in device pixels, `stdDeviation = blur / 2` exactly). Only a small rounded-rect mask is blurred, cached per style and stretched as a nine-patch (`packages/backends/qt/NvQtShadow.cpp`).
- **Qt SVG 6.7.0 `feGaussianBlur` is off-center, and every version ignores `edgeMode`**
  - **Observed**: In 6.7.0, each of the three box passes uses the same window, `[i - d/2, i + d/2 - 1]`. For an even `d` this shifts the blur by 1.5 device pixels, and the per-pixel loop costs O(d). 6.8.0 adds a summed-area table and the spec's alternating left-biased, right-biased and centered `d + 1` windows. In every version, `edgeMode` is unused and coverage falls off toward the edges of the filter region (`qsvgfilter.cpp`).
  - **Mitigation**: `hosts/qt-shell` requires Qt 6.8; `test_symmetric_blur` pins a centered even window at blur 8. Masks keep a 3-sigma transparent margin inside the filter region.

### GCC (`x86_64-w64-mingw32-g++ 16.2.0`)

- **`-Wdangling-reference` flags a view's span accessor called on a temporary view**
  - **Observed**: `for (const NvOverlayItem& ov : tree.top_layer().overlays())` fails `-Werror`: GCC assumes the returned `std::span` may point into the temporary `TopLayerPolicy`, although it borrows the tree's storage. Known false positive class: GCC PR 109642 / PR 110358; GCC 14 added `[[gnu::no_dangling]]` for it. MSVC and Clang never warn, so only the MinGW cross-build sees it.
  - **Mitigation**: `TopLayerPolicy::overlays()` is marked `NV_BORROWS_VIEWED` (`[[gnu::no_dangling]]` where `__has_cpp_attribute` reports it; Clang rejects the unknown attribute under `-Werror`).
  - https://gcc.gnu.org/bugzilla/show_bug.cgi?id=110358
- **`#pragma once` treats a header rewritten mid-compile as a new file**
  - **Observed**: GCC identifies a `#pragma once` file by its contents plus mtime. When `nativeview-cli codegen abi` (run by a concurrent CMake configure) rewrote `DesktopMenuHybridSpec.generated.hpp` with identical bytes between two includes of one translation unit, the second include was processed again: `multiple definition of 'enum class nv::hybrid::MenuItemKind'`.
  - **Mitigation**: `nativeview-cli codegen abi` writes a generated file only when its content changed (also avoids recompiling every dependent TU per configure).

### Windows 11 (`afd.sys`) + MSVC `19.51` + Cargo `1.100.0`

- **`afd.sys` `SO_RCVTIMEO` UDP datagram drops & `WSAECONNRESET` bounces**
  - **Observed**: On Windows 11 (`10.0.26200`), calling blocking `recv_from` on a `UdpSocket` with a short `SO_RCVTIMEO` (e.g., 5 ms) cancels pending `IOCTL_AFD_RECV_DATAGRAM` IRPs on each 15.625 ms timer tick, silently dropping incoming loopback datagrams (~75% test flake). Unreachable UDP replies also surface `WSAECONNRESET` (`ErrorKind::ConnectionReset`) on subsequent `recv_from` calls.
  - **Mitigation**: `packages/core/interop/src/sync_transport/udp.rs` uses `set_nonblocking(true)` with a short sleep on `WouldBlock` and ignores `ErrorKind::ConnectionReset` on `recv_from`.
- **Cargo `1.100.0` per-unit `build-dir` layout + Windows 32 KiB `CreateProcessW` limit (`OS error 206`)**
  - **Observed**: Cargo `1.100.0` places `.rlib`s under `target/<profile>/build/<pkg>/<hash>/out/` instead of flat `target/<profile>/deps/`. Passing every `-L dependency=...` directory on the `rustc` command line exceeds Windows' 32,767-char `CreateProcessW` limit (`ERROR_FILENAME_EXCED_RANGE`).
  - **Mitigation**: `packages/core/codegen/tests/hybrid_codegen_tests.rs` scans both layouts and passes dependency flags via a `rustc @response_file`.
- **MSVC `link.exe` `LNK2005` duplicate `nv_get_interface` under workspace feature unification**
  - **Observed**: In `cargo test --workspace`, Cargo unifies `default = ["cdylib-export"]` across `examples/counter` and `examples/studio-workspace`. When `nativeview-web-shell` links both `rlib`s, MSVC `link.exe` rejects duplicate `nv_get_interface` definitions if the export shares the root-module CGU with normal library functions.
  - **Mitigation**: Wrap `export_nv_app!` inside a private `mod cdylib_export` so `rustc` places `nv_get_interface` in its own CGU (`cdylib` DLLs still export it cleanly while multi-app `rlib` test binaries avoid pulling duplicate symbols).
- **MSVC `mspdbsrv.exe` `C1090` RPC failure on concurrent Ninja `/Zi /FS` builds**
  - **Observed**: Running two independent Ninja MSVC builds concurrently in the same session can fail with `C1090` (`0x0000071A` / `0x000006BA`) when one build exits while another writes PDBs.
  - **Mitigation**: Serialize MSVC Ninja builds or use `/Z7` / `Release` without shared PDBs.
- **Direct2D effects need an `ID2D1DeviceContext`: legacy render targets reach it only through `QueryInterface`**
  - **Observed**: `ID2D1HwndRenderTarget`, `ID2D1DCRenderTarget` and WIC targets have no `CreateEffect` / `DrawImage`. On Windows 8+ they implement `ID2D1DeviceContext` through `QueryInterface`. One report on a compatibility layer (not Windows itself) has the call fail with `E_NOINTERFACE` (`Univers4craft/winlux#1085`). The `Shadow` effect's color is straight alpha, but `Flood` passes its color on unchanged, so it must already be premultiplied before it reaches `Composite`. `Composite` input 0 is the destination. The Gaussian standard deviation ends at 250 DIPs; `decode_box_shadows` seals blur at 256, which is sigma 128.
  - **Mitigation**: `paint_visual_tree_d2d` queries for `ID2D1DeviceContext` once per frame and paints no shadows without it. `test_shadow_effect_pixels` fails if the query fails. Shadow shapes are recorded into command lists by a second context on the same `ID2D1Device` (no `SetTarget` while layers are pushed). Not yet verified live (`samuel-pc` offline).
- **Windows `core.autocrlf = true` vs LF-only generated ABI drift checks**
  - **Observed**: Checking out generated `.h`/`.dart`/`.java`/`.ts` ABI bindings with CRLF on Windows trips byte-for-byte drift checks against LF generator output.
  - **Mitigation**: `packages/core/codegen/tests/{codegen_tests,hybrid_codegen_tests}.rs` and `packages/tools/cli/src/codegen.rs` normalize `\r\n` to `\n` before comparison.

### WebAssembly size toolchain (rustc nightly 2026-09-28/10-20, wasm-bindgen 0.2.130, binaryen 133, wizer 10, wasm-snip 0.4)

- **`strip = "symbols"` drops `target_features`; wasm-opt then rejects the module and build scripts silently ship unoptimized wasm**
  - **Observed**: wasm-ld `--strip-all` removes the `target_features` custom section. Since Rust 1.87 (LLVM 20) wasm32-unknown-unknown emits bulk-memory and nontrapping-fptoint by default, so `wasm-opt -Oz` fails validation (`memory.copy operations require bulk memory`, rust-lang/rust#141080); our old `build.sh` caught the failure and shipped the unoptimized file. wasm-bindgen 0.2.130 additionally warns and falls back to the non-externref JS glue (+6.5 KB raw).
  - **Mitigation**: `[profile.wasm-release] strip = "debuginfo"`; names are removed by `wasm-opt --strip-debug` after wasm-bindgen (wasm-bindgen#5205/#5382 track detection without the section).
- **binaryen `-Oz`/`-Os`/`-O2+` make brotli/gzip output larger on LLVM `-Oz` input**
  - **Observed**: raw −7 % but brotli +1.1 %, gzip +1.6 %. Culprits measured pass-by-pass: inlining-optimizing, local-cse, memory-packing, coalesce/simplify-locals, const-hoisting, and function reordering (random function order costs +4 KB brotli / +22 KB gzip). binaryen#4322 is open since 2021.
  - **Mitigation**: `hosts/web-shell/build.sh` runs an explicit compression-neutral pass list and sorts functions by size before it.
- **binaryen drops the `name` section unless `-g` is passed** — later name-based tools (function sorting, twiggy) see `$N` indices only. Run name-based rewrites before wasm-opt.
- **wasm-snip 0.4.0 cannot parse externref modules** (`failed to parse code section: found type anyref, expected i32`; its walrus is pre-reference-types). No snipping is needed any more; the remaining name-based rewrite (size-sorted function order) is `hosts/web-shell/tools/wasm-sort-funcs.py` (wasm-tools print/parse round trip).
- **Wizer 10 cannot pre-initialize wasm-bindgen output** (`unsupported ref.null instruction`, reference types unsupported). On the raw pre-bindgen module it runs, but the heap snapshot grows the data section 96 KB → 348 KB (+61 KB brotli) and cannot remove the render code (still needed at runtime). Mitigation: Wizer step removed from `build.sh`.
- **`-Zvirtual-function-elimination` ICEs with `-Zbuild-std`** (`llvm.type.checked.load intrinsic must be lowered by the LowerTypeTests pass`, rust-lang/rust#164267, fix PR #164290). Passing it only to the final crate builds but saves just 0.3 KB brotli; not used.
- **`panic_immediate_abort` build-std feature is gone** (nightly ≥ 2025-09-24): use `-Zunstable-options -Cpanic=immediate-abort` with `-Zbuild-std` (rust-lang/rust#146317). A Cargo profile `panic = "immediate-abort"` additionally needs `-Zpanic-immediate-abort` (cargo 1.101.0-nightly 2026-10-12); `build.sh` passes the rustflag instead so stable Cargo still parses the workspace.
- **rustc ≥ 1.96 no longer passes `--allow-undefined` on wasm32-unknown-unknown**: a raw `unsafe extern "C" { fn f(..); }` import fails with `rust-lld: undefined symbol: f`. Mitigation: `#[link(wasm_import_module = "env")]` on import blocks (rust-lang/rust#149868).
- **wasm-ld keeps padded 5-byte LEB128 relocations in the final binary**: wasm-bindgen (walrus) and wasm-opt re-encode silently, so a pipeline without them is 7.4 % larger raw (+1.25 KB brotli on the counter). Mitigation: `-C link-arg=--compress-relocations` (no debuginfo) or any binaryen round trip.
- **`core::fmt` float printing and `str::parse::<f32>` cost ~30 KB of wasm** (Grisu + Dragon4, Eisel-Lemire + 10 KB pow5 table), pulled in by the style string → f32 → CSS string round trip. Mitigation: never `{}`/`{:.N}` floats or `.parse::<f32>()` in wasm-linked code; a fixed-point codec (prototype `nativeview_abi::num`, −12.7 KB br) or moving CSS formatting to JS removes both.
- **wasm-bindgen 0.2.130 leaves closure descriptor `Debug` strings in `.rodata`** of the final module (~2 KB, e.g. `Closure(Closure { owned: true, function: Function { arguments: [NamedExternref("MouseEvent")] … })`). Disappears with a raw-export boundary.
- **twiggy 0.7 `dominators`/`paths` stop at `table[0]`** for every vtable / fn-pointer reached function, hiding why fmt impls and closures are retained. Mitigation: `docs/research/wasm-size/runtime/why.py` follows `i32.const <slot>` and rodata vtable edges.

### Browsers (Chrome 13x): synchronous events inside DOM mutations

- **Removing a focused `<input>` fires `blur` synchronously, mid-mutation** (spec violation since whatwg/html#8392; Gecko/WebKit comply; tracked as crbug 41484175, fix behind the not-yet-default `OmitBlurEventOnElementRemoval` flag)
  - **Observed**: a host that dispatches DOM events into Rust immediately gets re-entered while a frame is still being applied; with `RefCell` this is a `BorrowMutError` panic (`unreachable` under immediate-abort).
  - **Mitigation**: `hosts/web-shell` uses `try_borrow_mut` so the event waits for the next pump; a JS-side CommandBuffer interpreter must queue events raised during `apply` and flush them afterwards (prototype `nv_dom.js`, branch `t3/reduce-wasm-js-boundary`).

### Browsers without `moveBefore()`: moving an open top-layer element

- **A reorder / retag through `insertBefore()` runs the removing steps** on the moved subtree: a modal `<dialog>` leaves the top layer (keeps `open`, loses `:modal`) and an open `[popover]` is hidden. `moveBefore()` (Chrome 133+) preserves both.
  - **Mitigation**: `nativeview-backend-web` (`dom_move.rs`) uses `moveBefore()` when available, else re-syncs every plugin node of the moved subtree in Step 6 (`queue_connected_sync_subtree`).
  - **Residual (per HTML, Chrome-verified)**: that re-sync must call `showModal()` again, which runs "hide all popovers" and light-dismisses OPEN AUTO popovers elsewhere (manual popovers survive); apps observe it through the bridged target-only `toggle` close, exactly like a user light dismiss.

### Taffy (`taffy 0.16.0`)

- **`compute_leaf_layout` drops `style.aspect_ratio` under `SizingMode::ContentSize`**
  - **Observed**: When Flexbox measures a leaf item's hypothetical cross size (`compute/flexbox.rs` passes `SizingMode::ContentSize` with `known_dimensions` populated from `flex-basis`), `compute/leaf.rs` resets `aspect_ratio` to `None`, so an empty leaf with `flex-basis` + `aspect-ratio` (and `width`/`height: auto`) collapses to `0` on the cross axis.
  - **Upstream**: DioxusLabs/taffy#804 (open; still on main `497de49`; candidate fixes #1081, #1213, #1215). Also hits `flex-grow` + `aspect-ratio`.
  - **Mitigation**: `packages/core/layout/src/taffy_store/layout_view.rs` (`LayoutView::aspect_ratio_content_size`) transfers the single known axis through `aspect_ratio` in the empty-leaf measure function (non-text and empty `TextContent` leaves), matching Taffy's `box-sizing` semantics: border-box transfers then subtracts resolved padding + border, content-box subtracts first and transfers the content size; non-finite results fall back to 0; guarded by `taffy_store/tests.rs::empty_leaf_aspect_ratio_with_flex_basis_and_flex_grow_resolves_the_cross_axis`. (Restored after the DOD NodeStore rewrite `cc116031` dropped the original `taffy_engine.rs` workaround.)
- **No `Display::Contents`**
  - **Observed**: `taffy::Display` has only `Block`/`FlowRoot`/`Flex`/`Grid`/`None`; the low-level `LayoutPartialTree` API has no contents flattening, so a `display: contents` node laid out as a flex box.
  - **Mitigation**: `taffy_store/contents.rs` `BoxChildren` exposes Taffy a flattened child list for parents with contents children (rebuilt with inheritance on structural/`display` changes); contents nodes get a zero rect at the parent box origin, never clip (`snapshot.rs::node_clips_overflow`) or paint a box (`snapshot.rs::box_visual`), are never out of flow, are transparent to hit testing (`hit_test.rs`, hits bubble to them), never stop `mark_dirty`, and keep no hoisted or flattened list.
- **`compute_root_layout` re-runs the root positioning pass for unclaimed `position: fixed` boxes on a full cache hit**
  - **Observed**: `compute/mod.rs` clones the cached root output's `OofCandidates` (`Box<Vec>`) and re-lays out every unclaimed fixed box into fresh `hoisted`/`unclaimed` `Vec`s on every call, even when nothing changed (16 heap allocations/frame for 100 fixed toasts; scales with fixed-box count).
  - **Mitigation**: `packages/core/layout/src/taffy_store/mod.rs` tracks `layout_dirty` (set by every cache invalidation, viewport/root change, measurer swap, `invalidate_all`, reset; cleared only after a completed pass) and skips `compute_root_layout` + the rounding walk on clean frames, returning `false` per the `StoreLayoutEngine::compute_layout` self-gating contract (the single clean-frame gate; `HeadlessBackend::commit` relies on it instead of its own effect scan, which previously already spared it this cost); guarded by `packages/core/layout/tests/taffy_hoisted_zero_alloc.rs` and `taffy_store/clean_frame_tests.rs`. Dirty passes still pay Taffy's per-pass scratch (~241 allocations/frame on the 1k-node `taffy_relayout_1k_hoisted` fixture).

### AccessKit (`accesskit_winit 0.34.2` / `accesskit_unix 0.24.1`)

- **`Adapter::with_event_loop_proxy` panics if the `winit::Window` is already visible**
  - **Observed**: Constructing `accesskit_winit::Adapter::with_event_loop_proxy(event_loop, &window, proxy)` on a visible window triggers an immediate `assert!(!window.is_visible())` panic.
  - **Mitigation**: `hosts/skia-shell/src/window/multi_window.rs` (`build_window_attributes`) creates every OS window with `.with_visible(false)`, attaches `Adapter::with_event_loop_proxy` in `spawn_os_window`, and only then calls `window.set_visible(true)`.
- **`accesskit_unix 0.24.1` pulls `zbus 5.19` with unmaintained standalone `zvariant`/`zvariant_derive`/`zbus_names` advisories**
  - **Observed**: `cargo deny check` reports `RUSTSEC-2026-0370`, `RUSTSEC-2026-0371`, and `RUSTSEC-2026-0372` (`zvariant*`/`zbus_names` merged into `zbus 6.0.0`) with no upstream `accesskit_unix` release on `zbus 6` yet.
  - **Mitigation**: Tracked in `deny.toml` `[advisories].ignore` until `accesskit_unix` upgrades to `zbus 6`.

### Hyper HTTP/2 (`hyperium/h2 0.4.21`)

- **Unconditional `fnv 1.0.7` dependency with no feature flag to disable it**
  - **Observed**: Enabling `hyper/http2` + `hyper-util/server-auto` in `packages/framework/http-hyper` (required for production HTTP/2 live Declarative Shadow DOM streaming in `nativeview-sync-server` without HTTP/1.1 6-connection browser deadlocks) pulls `h2 0.4.21`, which unconditionally depends on `fnv 1.0.7` for internal HTTP/2 stream-ID `HashMap`s with no Cargo feature to swap hashers.
  - **Mitigation**: `packages/tools/arch-invariants/src/rpc_dag.rs` (`check_zero_fnv_crate_dep`) narrows the exemption strictly to the upstream `h2 -> fnv` edge on optional HTTP/2 server transport crates (`packages/framework/http-hyper`, `packages/framework/sync-server`, `packages/framework/ssr`, and `examples/*/server`) ONLY when every active non-dev incoming edge into `fnv` comes exclusively from `h2`. Direct `fnv` dependencies, all other transitive `fnv` edges, all core/backend/module/client/sans-I/O crates, and source-level non-`xxh64` hash implementations remain strictly forbidden.

### macOS Continuity Camera (`AVCapturePhotoOutput`, macOS 27 + iOS 27.2.1 iPhone 15 Pro Max)

- **Embedded `kCGImageAuxiliaryDataTypeHDRGainMap` is unrotated and uncropped relative to the primary JPEG**
  - **Observed**: Capturing a still photo via `AVCapturePhotoOutput` (`[photo fileDataRepresentation]`) from Continuity Camera (which reports `deviceType == AVCaptureDeviceTypeExternal`, not `.continuityCamera`) produces an upright, cropped primary JPEG (`1920×1440`, `Orientation: 1`), while the appended MPF `kCGImageAuxiliaryDataTypeHDRGainMap` (`960×720`, `HDRGainMapHeadroom ≈ 4.7×`) retains the raw 90°-rotated, uncropped sensor frame. On HDR/XDR displays, Preview/Finder/Chromium composite the rotated gain map over the upright image, producing a sideways "burn-in" ghost.
  - **Mitigation**: `packages/modules/camera/apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_photo_exif.m` (`nv_cam_apple_sanitize_photo_data_ns`) strips `kCGImageAuxiliaryDataTypeHDRGainMap` (preserving EXIF when `preserve_exif` is enabled and taking a zero-copy fast path when no gain map is present) unconditionally on macOS (`TARGET_OS_OSX`) and whenever `!opts->enable_hdr` on iOS; covered by `testExifExtractionAndOrientationPreservingStripping` in `NativeViewCameraAppleTests.swift`.

### Chromium / Blink (`@container` size queries)

- **Lower range bounds match up to 1/64px early**
  - **Observed**: Blink compares size-feature bounds with `LayoutUnit::Epsilon()` slack ([Chromium 41299917](https://issues.chromium.org/issues/41299917), [stylex#1970](https://github.com/meta/stylex/pull/1970)): `@container (320px <= width)` matches a 319.984375px (`LayoutUnit`) content box, while `(width < 300px)` still stacks at 299.984375px (live CDP E2E, Chrome DPR 2).
  - **Mitigation**: NV emits half-open range syntax (`(Npx <= width < Mpx)`, no `.98px` dead zone) and evaluates natively with exact `min <= w < max + 1`, so Web and native agree everywhere except the sub-1/64px band below a lower bound. `hosts/web-shell/e2e/container_query_e2e.mjs` probes edges outside that band.
