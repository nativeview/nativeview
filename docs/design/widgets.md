# Cross-Platform Widgets Architecture (`packages/modules/widgets`)

> **Historical design record:** the Dioxus frontend (`nativeview-dioxus`, `DioxusSurface`, `rsx!`, `nativeview-*-dioxus`) referenced below was removed in M5 ([INV:zero-dioxus]); its current equivalents are `nativeview-view` (`ReactiveSurface`, `view!`), `nativeview-reactive` (`SharedAtom`), `nativeview-app` (`ReactiveMultiSurfaceApp`), and the `nativeview-*-view` crates.

> **Status:** Approved (2026-12-02) — Audited through four independent live-code adversarial review passes. Uses Direct-FFI + existing `NvSceneView`/`SceneReader` (`[INV:single-scene-abi]`), scoped multi-entry `NvWidgetBatch` reuse, first-class OS adaptive system colors + custom Light/Dark pairs in `TypedStyle`, module-owned platform leaves (`svg`, `gauge`, `progress`, `date-text`, `toggle`) with zero dependency on `widgets`, crash-safe HLC outbox persistence, and zero widget logic in `packages/core/*` or `hosts/*-shell`.

---

## 1. Core Architectural Decisions

### 1.1 Reuse `NvSceneView` + `SceneReader` With Scoped `NvWidgetBatch` & `WidgetProducer` (`ADR-002`)

Every OS widget provider runs native code in-process (Android `AppWidgetProvider` in the app process, Windows 11 `IWidgetProvider` in your COM `.exe`, Apple WidgetKit `.appex` via a lean widget-only Rust staticlib):

- **Single scene ABI (`[INV:single-scene-abi]`)**: Widget providers read the **exact same `NvSceneView`** through the **exact same `SceneReader`** (`packages/core/host-{swift,java,cxx,ts}`) — **zero custom UI tree wire format, zero duplicate scene readers across 4 languages**.
- **Framework-agnostic `WidgetProducer` + `WidgetBatchSession` (`ADR-002` / `[INV:zero-dioxus]`)**:
  - Pure-spec `packages/modules/widgets/src/producer.rs` defines `Send + Sync` `WidgetProducer` and thread-confined `WidgetBatchSession` (`render_entry(&mut self, &WidgetEntryInput) -> Result<&NodeStore, WidgetError>`).
  - Implemented by **both** `DioxusWidgetProducer` (`nativeview-widgets-dioxus`) **and** bare zero-Dioxus `NodeStore` producers.
- **Scoped multi-entry reuse (`NvWidgetBatch*`) — zero 24× VDOM thrash, zero `!Send` UB, zero self-referential move UB**:
  - `DioxusSurface` / `VirtualDom` is `!Send + !Sync`, and OS callbacks arrive on arbitrary GCD / SwiftUI / Binder / COM MTA threads.
  - Inside one `getTimeline` / `onUpdate` / `UpdateWidget` call on the calling thread, `nv_widget_batch_begin` creates **one** `WidgetBatchSession` (for Dioxus: one `DioxusSurface` with a root `Signal<WidgetEntryState>` + one `NodeStore` + heap-pinned `Box<[NvSceneFact; FACTS]>` + `Box<[u32; FACTS]>` where `const FACTS: usize = SceneFact::ALL.len()`).
  - Entry 0 runs `rebuild`; entries `1..N` mutate the root signal inside `surface.in_root_scope(|| ...)` + `surface.reconcile(frame_id)` (avoiding `NoCurrentRuntime` panics), reusing slabs with ~0 steady-state allocs and returning a borrowed `*const NvSceneView` valid until the next `batch_render` or `batch_end` (zero moving of self-referential pointers).
  - Every `batch_render` and `batch_end` verifies owner `thread_id`; `batch_end` drops `!Send` state on the same thread, leaving **0 idle `.appex` RSS**.
  - **Optional `Send + Sync` persistent worker**: Long-lived Android/Windows processes wanting warm `DioxusSurface`s across separate OS updates can wrap `WidgetProducer` in a zero-Tokio 1-thread `std::sync::mpsc` `WidgetLocalWorker` (LRU with idle eviction, returning heap-pinned `OwnedWidgetFrame`). iOS `.appex` uses `NvWidgetBatch*` directly.
- **Zero-Taffy `WidgetScenePublisher` (strict `SceneReader::open()` parity)**:
  - Publishes `NodeStore::publish_table_views` (already `pub` & Taffy-free), zeroed `Vec<NvLayoutRect>`, `node_to_paragraph = null` (`paragraph_count = 0`), ascending/empty `dirty_resources`, empty `scroll_offsets`, `scene_epoch >= 1`, monotonic `frame_id`, and an **exhaustive** match over `nativeview_abi::SceneFact::ALL` (`FACTS = SceneFact::ALL.len()`):
    - `BoxKinds`: `Display::None -> NV_BOX_KIND_NONE`, `Display::Contents -> NV_BOX_KIND_CONTENTS`, others `-> NV_BOX_KIND_BOX`.
    - `CloseTarget`, `TopmostModal`: `SceneFactShape::Scalar` (`count = 1`, non-null heap `0u32`).
    - `TopLayerStates`, `Focusable`: zeroed `node_capacity` byte slabs; `ImageDestRect`: zeroed `F32x4` (`16 B/node`); `ValueGeneration`: zeroed `U32` (`4 B/node`).
  - Prunes `nv.toggle` fallback descendants *before* checking `MAX_DEPTH = 8` / `MAX_NODES = 64`; redundant single-child layout wrappers are skipped during platform lowering (no live mutation of `DioxusSurface`'s `NodeStore`).
- **Shared Android JNI frame packer**:
  - Extract `CachedDirectBuffer` + `pack()` from `hosts/android-shell/NvAndroidSceneJni.cpp` into `packages/core/host-cxx/include/nv/host/jni_frame_packer.hpp` (mirroring `jni.hpp`'s JNI-only header pattern) with the required `Placement-Growth: HOST_PROD_LOC packages/core/host-cxx: ...` trailer and a matching ceiling reduction on `hosts/android-shell` (`[INV:host-prod-loc-ratchet]`).
- **Lean `.appex` DAG (iOS 30 MB Jetsam cap)**:
  - **Slice 1 prerequisite**: Patch `nativeview/dioxus` (referenced in root `Cargo.toml`) to put `subsecond` behind an optional Cargo feature (no-op shims when disabled) and bump the `rev`; gate `libloading` + `pub mod loader` behind a default-on `dynamic-loader` feature in `packages/core/engine/Cargo.toml` (with `nativeview-interop`, `nativeview-host-services`, and `nativeview-widgets` depending on `nativeview-engine` with `default-features = false`, enabling `dynamic-loader` only in dylib-loading hosts/runtimes); extract `nv-theme` (or feature-gate `nativeview-layout`/`nativeview-motion`/`nativeview-web-html` in `nativeview-ui`). Enforce via `widgets-appex-lean-dag` that widget extensions pull **zero** `skia-safe`, `taffy`, `subsecond`, `memmap2`, `libloading`, `tokio`, `hyper`, or `serde_json`.

### 1.2 Module-Owned Platform Backends (Zero `is_widget_mode()` Hacks, Zero Coupling onto `widgets`)

Every capability module owns **all** of its platform backends inside its own `{web,skia,apple,android,windows}/` folders, depending **only** on `packages/core/host-{swift,java,cxx}` + OS SDKs — **never** on `packages/modules/widgets`:

- **Core `host-{swift,java,cxx}` stay framework-free**: `NativeViewHost` (Swift 6) stays `Foundation`-only, `host-java` stays pure JVM 11, `host-cxx` stays pure C++20.
- **Core tables already 1:1 in `NodeStore`**: `Col`/`Row` (`nv.layout`), `ZStack`/`Spacer` (added to `packages/framework/ui/src/components/layout.rs`: pure `ZStack` = every child after index 0 has `Position::Absolute`; mixed flow + `Position::Absolute` corner badges lower to `.overlay(alignment:)` / Android `FrameLayout` wrapping `LinearLayout`; `Spacer` = empty `view` with `flex_grow: 1.0`), `Card` (`nv.layout`+`nv.visual`), raw `rsx!` `text`/`img`/`a`/`Svg`, `Separator`, `Button`.
- **Standalone primitive modules (`packages/modules/{gauge,progress,date-text,toggle}/`)**:
  - **Pure-spec, Dioxus-free, `nativeview-ui`-free root crates** (`#[derive(NvTable)]` + value types only), registered in **both** `ALL_MODULE_TABLES` and `module_table_headers()` in `packages/tools/cli/src/codegen.rs` (satisfying `examples_dag.rs`). Note: `packages/framework/timer` (`nativeview-timer`) is solely an async `sleep_ms` future, so `date-text` has zero overlap.
  - **Module-owned leaves**:
    - `web/` (`WebTableSystem`), `skia/` (`SkiaTableSystem`).
    - `apple/` (Swift 6 `Nv<Cap>Apple` depending only on `NativeViewHost` + `CNvAbi`): exports a `Sendable` decoded model + `decode(reader, table, node, resource)` + concrete SwiftUI `View` (`#if canImport(SwiftUI)`). `toggle/apple` exposes `NvToggleWidgetView<Intent: AppIntent>` generic over `Intent`, so `toggle/apple` never imports `widgets` — and the same SwiftUI views work in both `swiftui-kit` and WidgetKit.
    - `android/` (`com.android.library`, `minSdk 24`, zero AndroidX, Gradle `includeBuild` against `io.github.nativeview:nativeview-host-java` — never raw `srcDir` duplication): exports static `RemoteViews` builders (`GaugeRemoteViews`, `SvgRemoteViews`, `ToggleRemoteViews`, …).
    - `windows/` / `cxx/` (header-only C++20 depending only on `nv::host_cxx`): exports Adaptive Card 1.5 JSON fragment emitters (and `nv::svg::write_svg_data_uri`).
  - **Zero-lock registration**: `NativeViewWidgetsProviderApple` / `NvWidgetsAndroid` / `NvWidgetsWindows` accept an immutable map of `Key64 -> @Sendable`/static adapter closures supplied once at widget init — zero circular deps, zero `nonisolated(unsafe)`.
- **`nativeview-ui::Switch` preservation (`core_controls_guard.rs`)**: Keep `Switch`'s `pressable`, `TooltipTriggerContext`, `aria-describedby`, `CheckedFormField` (`use_form_value`), and track/thumb fallback children for non-`nativeview-toggle` hosts. Attach `nv.toggle` carrying **`checked: bool`, `disabled: bool`, `label: Str`** directly on `Switch`'s `pressable` node so widget lowerers read all toggle data in O(1) and skip 100% of children unconditionally.

### 1.3 First-Class OS Adaptive System Colors + Custom Light/Dark Pairs (Works on Raw `view!` & `nativeview-ui`)

Split **adaptive colors** (core, universal across raw `view!` and `nativeview-ui`) from **widget-only rendering hints** (`nv.widget.style`, 1 word):

1. **Core `SystemColor` + `SemanticTone` + sparse `AdaptivePaint` (`nv.adaptive_paint` in `packages/core/tables`)**:
   - `SystemColor` (`#[repr(u8)]`, `WordEnum`, 17 roles): `None`, `SurfaceCanvas`, `SurfaceBase`, `SurfaceElevated`, `SurfaceSubtle`, `LabelPrimary`, `LabelSecondary`, `LabelTertiary`, `BorderSubtle`, `BorderStrong`, `Accent`, `OnAccent`, `AccentSubtle`, `Success`, `Warning`, `Danger`, `Info`.
   - `SemanticTone` (`Default`, `Emphasis`, `Accent`, `Good`, `Warning`, `Attention`).
   - `AdaptivePaint` (`storage = "sparse"`, `flags = "publish"`, **4 words = 16 B**, all fields `#[effect(paint)]` for single-word bitfield packing): `bg_system`, `fg_system`, `border_system`, `bg_tone`, `fg_tone`, `dark_bg: Option<Rgba>`, `dark_fg: Option<Rgba>`, `dark_border: Option<Rgba>`. **0 rows allocated in normal apps.**
   - `WidgetStyle` (`nv.widget.style` in `packages/modules/widgets`) is just **1 word (4 B)**: `flags: u8` (`ACCENTABLE | PRIVACY_SENSITIVE | CONTAINER_RELATIVE_SHAPE`) + `image_accent_mode: ImageAccentMode` (`Auto | FullColor | Desaturated | Accented | AccentedDesaturated`). `nativeview-ui` has **zero** dependency on `nativeview-widgets`.
2. **`AdaptiveColor` in `TypedStyle` (`packages/core/dioxus/src/typed_style/`)**:
   - `enum AdaptiveColor { Fixed(ColorRgba), Dynamic { light, dark, tone }, System { role, light_fallback, dark_fallback } }` with `impl From<ColorRgba>` and `impl From<SystemColor>` (100% source-compatible).
   - Stored as `adaptive_paint: Option<Box<AdaptivePaintSpec>>` on `TypedStyle` (`None` = **0 allocs** for normal `ColorRgba` calls). `merge_opt` merges field-by-field so caller overrides update both Light `Visual` and `AdaptivePaint` atomically; `clear_diff_from` detaches cleanly.
   - Works identically on raw `text { nv_style: TypedStyle::new().color(SystemColor::LabelPrimary) }`, raw custom pairs, and `nativeview-ui` components (`TypedSurfaceStyle`/`TypedTextStyle`). For legacy raw `ColorRgba` nodes matching stock Light `Theme` tokens with no `AdaptivePaint` row, `WidgetScenePublisher` runs a `<500 ns` token-match fallback.
3. **Platform color precedence (identical across all 3 OS leaves)**:
   1. `*_system != None` → real OS adaptive system color (SwiftUI `Color.primary`/`Color.accentColor`/`Color(.secondarySystemBackground)`/etc.; Android API 31+ Material You `@android:color/system_*` or `setColorInt(light, dark)` on API 24–30; Windows AC HostConfig color/style).
   2. Else `dark_*` is `Some` → custom Light/Dark pair (SwiftUI `struct NvAdaptiveColor: ShapeStyle { resolve(in:) }` — never `UIColor(dynamicProvider:)`; Android API 31+ `setColorInt(light, dark)`; Windows AC `*_tone`).
   3. Else → fixed `Visual`/`Typography` RGBA.
4. **Leaf-diffing `TableAttr` (`packages/core/dioxus`) & `nv_table` prop passthrough**:
   - Upgrade `TableAttr` to `Single(Leaf) | Many(Vec<Leaf>)` and update `writer/attributes.rs` to diff **leaf-by-leaf by `leaf.kind_id`** (calling `clear_from` on removed leaves and skipping `write_to` on equal leaves — zero stale-table leaks and zero spurious detach churn). Change `html_invoker_table` to return `Option<TableAttr>` (eliminating unnecessary closure allocs on normal `Button`s).
   - Add `#[props(default)] nv_table: Option<TableAttr>` to `Card`, `Col`, `Row`, `Stack`, `ZStack`, `Separator`, `Button`, `Switch`, `Badge`, `Gauge`, `Progress`, and `DateText` (composing caller `nv_table` via `TableAttr::Many`), so callers can attach `nv.widget.style` hints directly onto any `nativeview-ui` component without extra wrapper `view`s (preserving `MAX_DEPTH = 8` and root `Card` `.containerBackground` hoisting).

### 1.4 Ergonomic `#[widget_action]`, `#[widget_rpc]`, & Decoupled `PressAction`/`ToggleAction`

- **Zero coupling from `nativeview-ui` to `nativeview-widgets` or `nativeview-rpc`**: `nativeview-dioxus` defines `PressAction { table_attr: TableAttr, invoke: Option<Rc<dyn Fn()>> }` and `ToggleAction { table_attr: TableAttr, invoke: Option<Rc<dyn Fn(bool)>> }`. `nativeview-ui::Button` and `Switch` accept `action: Option<PressAction | ToggleAction>` (implementing `From<WidgetActionHandle>` in `nativeview-widgets-dioxus`). Guard `ButtonPressable` and `Switch` `onpress`/`onkeydown` attachments on `on_press.is_some() || action.is_some()` (and `on_change.is_some() || action.is_some()`) so `EVENT_CLICK` cleanly distinguishes raw non-serializable closures from `nv.widget.action`-backed or inert controls.
- **Zero-outbox-plumbing local mutations (`WidgetDomain`) + OS-native async `nativeview-rpc` (`#[widget_rpc]`)**:

```rust
pub trait WidgetDomain: NvEncode + NvDecode + Default + 'static {
    type Op: NvEncode + NvDecode + 'static;
    fn apply(&mut self, op: &Self::Op);
}

// Local mutation: ONE pure op constructor — works identically in app & widget, zero outbox boilerplate
#[widget_action(name = "todos.v1.set_done", reload = "todos")]
pub fn set_todo_done(todo_id: u64, #[toggle_value] done: bool) -> TodoOp {
    TodoOp::SetDone { id: todo_id, done }
}

// Async nativeview-rpc mutation: optional optimistic op + OS-native HTTP (zero tokio/hyper in .appex!)
#[widget_rpc(procedure = CompleteTask, reload = "todos")]
pub fn complete_task(id: u64) -> RpcWidgetIntent<CompleteTask, TodoOp> {
    RpcWidgetIntent::new(CompleteTaskArgs { id, done: true }).optimistic(TodoOp::SetDone { id, done: true })
}

// Identical call site in normal apps AND widgets:
Switch { checked: item.done, action: set_todo_done(item.id), label: item.title }
Button { action: complete_task(item.id), "Complete" }
```

- **Execution**:
  - **Local `#[widget_action]`**: App mode dispatches `TodoOp` straight into the app's live store; widget mode automatically writes `TodoOp` into the crash-safe outbox and reloads (folding `(widget-state.nv + outbox)` through `WidgetDomain::apply`).
  - **Async `#[widget_rpc]`**: App mode resolves `ErasedQueryClient` via non-hook `try_consume_context::<DioxusQueryBridge>()` inside the invoke closure (never `use_action` inside loops, avoiding Rules-of-Hooks panics) and calls `client.execute_action_optimistic::<P, _>(...)`. Widget mode encodes `CompleteTaskArgs` (splicing `#[toggle_value]` when used on `Switch`), writes an optional `Pending(op_id)` optimistic op (with a TTL for stale-pending cleanup if the extension is killed mid-flight), and returns `WidgetActionResult::PerformHttp { op_id, reload_kind, method, path, content_type, body, reload_optimistic }`. The OS host runs native HTTP (`await URLSession.shared.data(for:)` with shared Keychain auth, Android `BroadcastReceiver.goAsync()` + `HttpURLConnection`, WinRT `HttpClient::SendRequestAsync`) and passes a binary-encoded `HttpActionCompletion { op_id, reload_kind, http_status, err_kind, body }` to `nv_widget_complete_http_action(resp_ptr, resp_len, &out_result)` — committing on `2xx` or appending `RollbackOp { target_op_id }` on error/timeout.
- **`WidgetAction` `NvTable` (`nv.widget.action`, 8 words, all `#[effect(events)]`)**: `action_id: u64` (`Key64::of(NAME)`), `schema_hash: u64` (`xxh64(NAME, arg_types...)`), `flags: u8` (`TAKES_TOGGLE_BOOL | OPENS_APP`), `codec: u8` (`NvCodec | RpcCbor`), `route: Str`, `payload: Res<WidgetActionPayload>`.
- **Canonical `WidgetActionPayload` `FlatResource`**: Encoded as `[byte_len: u32, payload_bytes_le_padded_to_4...]` with `FlatResource::validate` checking `byte_len <= MAX_ACTION_PAYLOAD_BYTES` and trailing pad bytes `== 0` (prevents `ResourceStore`'s 4-byte `u32` word padding from corrupting `NvDecode`/CBOR!).
- **Explicit `WidgetActionRouter`**: Sorted-slice `u64` binary search (bans `inventory`/`linkme`/`ctor`); verifies `schema_hash` before decoding (`DispatchError::SchemaMismatch` triggers timeline reload).

### 1.5 Crash-Safe, Clock-Jump-Proof, Zero-`0xdead10cc` Cross-Process State

`StateFile` and `nativeview-storage` have zero cross-process locking, while holding `flock`/`fcntl`/SQLite locks across suspension in an iOS App Group triggers **`SIGKILL` (`0xdead10cc`)**.

- **Monotonic Hybrid Logical Clock `OpId` (16 B)**: `OpId { hlc_ns: u64, logical_seq: u32, writer_nonce: u32 }` computed against `max(snapshot.high_water_hlc, max_outbox_hlc)` — immune to NTP/DST backward clock jumps and PID resets. Filenames: `outbox/<hlc_ns:020>-<logical_seq:010>-<writer_nonce:08x>.nv-op` (written to `.<name>.tmp`, 24 B `NV_OP001`+`len`+`xxh64` envelope, capped at `MAX_PENDING_OPS = 64`, `MAX_OP_BYTES = 4096`).
- **Idempotent crash-safe drain & fold**:
  - `widget-state.nv` carries `snapshot_version: u64`, `high_water_hlc`, and `applied_op_ids: Vec<OpId>` (bounded recent window, `<= 256` IDs).
  - **Main app drain**: (1) scan & sort `outbox/*.nv-op`, skipping IDs already in canonical DB's `applied_op_ids`; (2) apply unseen ops + insert their `OpId`s in **one atomic DB transaction**; (3) atomically write `widget-state.nv` with updated `applied_op_ids`; (4) **only after `rename` + dir `fsync`**, `unlink` only the specific drained filenames.
  - **Widget fold**: read `widget-state.nv` via stateless `StateFile::decode_envelope` (never `StateFile::open` which rotates files), scan `outbox/*.nv-op`, skip any `op.id` present in `snapshot.applied_op_ids` or cancelled by a `RollbackOp`, and fold the remainder. **Zero double-apply under crashes at any line or concurrent publish + reload.**
- **iOS File Protection before write**: On `#[cfg(target_os = "ios")]`, immediately after `create_new` on the temp `fd` (for both `widget-state.nv`, every `outbox/*.nv-op`, and the `outbox/` directory), call `fcntl(fd, F_SETPROTECTIONCLASS, 3 /* CLASS_C = UntilFirstUserAuthentication */)` **before** `write_all` + `sync_all` + `rename` (prevents `EPERM` on locked Lock Screen reloads/taps; zero `NSFileCoordinator`).

---

## 2. Direct-FFI, Stateless Provider C ABI & Packaging (`packages/modules/widgets`)

Splitting `WidgetsHost` (App → OS) from the stateless Provider C ABI (OS Extension → Rust) prevents undefined-symbol linker collisions between the Main App (which links `libnv_runtime` / `lib<app>.dylib`) and iOS `.appex` (which links a lean widget-only `staticlib` with zero `libnv_runtime`):

1. **`src/spec.rs` (`#[nativeview_hybrid_spec(namespace = "widgets")]`) — strictly `impl = "host"` (`WidgetsHost`, `interface_id = 0x001A`)** (codegen'd across all 5 targets):
   - `reload_timelines(&self, kind: Option<String>) -> Result<(), NvModStatus>`
   - `active_widgets(&self) -> Result<Vec<ActiveWidgetInfo>, NvModStatus>`
   - `shared_container_dir(&self) -> Result<String, NvModStatus>`
   - `start_live_activity / update_live_activity / end_live_activity` (taking compact domain `state_bytes: Vec<u8>` **`<= 2,400 B`** so 4/3× base64 = `3,200 B` + APNs JSON fits inside Apple's 4,096 B cap!)
   - `#[event] fn widgets_changed(&self)`
   - `#[event] fn live_activity_push_token(&self, activity_id: String, token_hex: String)`
   - `#[event] fn live_activity_push_to_start_token(&self, token_hex: String)`
2. **Stateless Provider & Batch Scene C ABI (`include/nv/widgets/scene.h`)** (all thread-safe, zero `NvAppHandle`, uses real `NvBufferSlice` & `int32_t` `NvRuntimeStatus`):
   - `int32_t nv_widget_configure_container(const char* container_dir);` *(one-time init in `.appex` / Android / Windows provider pointing Rust at the OS shared container for `widget-state.nv` + `outbox/`)*
   - `int32_t nv_widget_get_timeline(const char* kind, uint8_t family, const uint8_t* cfg, uint32_t cfg_len, NvBufferSlice* out_meta);` *(owned `out_meta`, freed via `nv_widget_free_buffer`)*
   - `int32_t nv_widget_dispatch_action(const uint8_t* req_ptr, uint32_t req_len, NvBufferSlice* out_result);` *(owned `out_result`, freed via `nv_widget_free_buffer`)*
   - `int32_t nv_widget_complete_http_action(const uint8_t* resp_ptr, uint32_t resp_len, NvBufferSlice* out_result);` *(owned `out_result`, freed via `nv_widget_free_buffer`)*
   - `int32_t nv_widget_list_config_options(const char* kind, const char* query, NvBufferSlice* out_options);` *(owned `out_options`, freed via `nv_widget_free_buffer`)*
   - `void nv_widget_free_buffer(NvBufferSlice buf);`
   - `NvWidgetBatch* nv_widget_batch_begin(const char* kind, uint8_t family, const uint8_t* cfg, uint32_t cfg_len, int32_t* out_status);`
   - `const NvSceneView* nv_widget_batch_render(NvWidgetBatch* batch, int64_t effective_epoch_s, const uint8_t* state_ptr, uint32_t state_len, int32_t* out_status);` *(borrowed until next `batch_render`/`batch_end`)*
   - `int32_t nv_widget_batch_resource_payload(const NvWidgetBatch* batch, uint32_t resource_id, uint64_t* out_kind, NvBufferSlice* out_payload);` *(**borrowed** until next `batch_render`/`batch_end` — MUST NOT be passed to `nv_widget_free_buffer`)*
   - `void nv_widget_batch_end(NvWidgetBatch* batch);`
3. **Widget Configuration (v1 Single-Entity Picker; v2 Typed Multi-Field)**:
   - **v1** (`nv_widget_list_config_options` → `Vec<WidgetConfigOption { id, title, subtitle }>`):
     - **Apple (iOS 17+)**: one generic `NvWidgetEntityConfigIntent: WidgetConfigurationIntent` + `NvWidgetOptionQuery: EntityQuery` (zero per-app Swift config intents).
     - **Android**: one `NvWidgetConfigureActivity` (`ACTION_APPWIDGET_CONFIGURE`) persisting `appWidgetId -> config`.
     - **Windows 11**: `IWidgetProvider2::OnCustomizationRequested` (`IsCustomizable="true"`) emitting Adaptive Card `Input.ChoiceSet` + `Action.Execute(verb: "nv.config.save")`.
   - **v2**: Multi-field `#[derive(WidgetConfig)]` code-generated into per-widget Swift `WidgetConfigurationIntent` structs via `nv codegen abi`.

### Directory Layout (`[INV:os-module-single-source]`, `[INV:generated-files-hygiene]`)

```text
packages/modules/
├── gauge/                      # pure-spec `nativeview-gauge` (Dioxus-free) + web/, skia/, apple/, android/, windows/
├── progress/                   # pure-spec `nativeview-progress` + web/, skia/, apple/, android/, windows/
├── date-text/                  # pure-spec `nativeview-date-text` + web/, skia/, apple/, android/, windows/
├── toggle/                     # pure-spec `nativeview-toggle` (`checked`, `disabled`, `label`) + web/, skia/, apple/, android/, windows/
└── widgets/
    ├── Cargo.toml              # pure-spec `nativeview-widgets` (`swift_target = "NativeViewWidgetsHostApple"`, Dioxus-free)
    ├── Package.swift           # 2 products: `NativeViewWidgetsHostApple` (App) + `NativeViewWidgetsProviderApple` (.appex)
    ├── include/nv/widgets/scene.h # stateless provider + scoped `NvWidgetBatch` C ABI
    ├── src/                    # `spec.rs` (`#[nativeview_hybrid_spec]` `WidgetsHost` `0x001A`), `producer.rs`, `WidgetStyle` (1w), `WidgetAction` (8w), `WidgetActionPayload`,
    │                           # `WidgetScenePublisher` (zero-Taffy, exhaustive SceneFact::ALL),
    │                           # `WidgetActionRouter`, HLC crash-safe outbox `store.rs`
    ├── macros/                 # `nativeview-widgets-macros` (`#[widget_action]`, `#[widget_rpc]`)
    ├── dioxus/                 # `nativeview-widgets-dioxus` (`DioxusWidgetProducer`, optional zero-Tokio `WidgetLocalWorker`)
    ├── apple/                  # `NativeViewWidgetsHostApple` + `NativeViewWidgetsProviderApple` (Swift 6)
    ├── android/                # `NvWidgetsAndroid` (zero-AndroidX, shared `jni_frame_packer.hpp`)
    ├── windows/                # `NvWidgetsWindows` (C++/WinRT `IWidgetProvider`/`IWidgetProvider2`)
    └── web/                    # `nativeview-widgets-web` (Studio live multi-family / Light / Dark / Tinted preview)
```

---

## 3. Platform Lowering Rules & Real OS Traps

### 3.1 Hard Cross-Platform Budgets (Enforced by `WidgetScenePublisher`)

| Budget | Cap | Reason |
| :--- | :--- | :--- |
| **Max tree depth** | **`8`** | AOSP `RemoteViews.MAX_NESTED_VIEWS = 10` throws `IllegalArgumentException`; `8` leaves 2 levels for root card + launcher wrapper (`nv.toggle` descendants pruned before check). |
| **Max live nodes** | **`64`** | Bounds Android Binder IPC (<1 MB), Windows AC (~24 KB host drop limit), and SwiftUI archival. |
| **Max `SvgPicture` op stream** | **`2 KiB`** | Bounds Android Bitmap cache, Windows inline SVG data-URI, and SwiftUI `Path` archival. |
| **Live Activity `state_bytes`** | **`2,400 B`** | Base64 expands 4/3× to `3,200 B`, leaving ~896 B for APNs `aps`/`attributes`/`alert` JSON inside Apple's hard `4,096 B` cap. |
| **Inline raw raster bitmaps** | **Banned** | Blows iOS 30 MB Jetsam, WidgetKit image-area limits, Android `1.5*screen*4` bitmap cap, and Windows AC 24 KB limit. Reference pre-downsampled files/URIs or bundled assets only. |

### 3.2 OS-Specific Non-Negotiable Rules

1. **Apple (`NativeViewWidgetsHostApple` + `NativeViewWidgetsProviderApple`, iOS 17+/macOS 14+/watchOS 10+/visionOS 2+, `#if canImport(WidgetKit)` — ActivityKit strictly gated `#if canImport(ActivityKit) && os(iOS)`)**:
   - **Eager `Sendable` lowering & zero `AnyView` archival breaks**: Inside `getTimeline`, eagerly lower each borrowed `SceneReader` into a tiny `Sendable` `indirect enum NvWidgetNode` (~2–4 KB/entry) *before* the next `batch_render`/`batch_end`. Render via concrete `@ViewBuilder struct NvWidgetNodeView: View` + `ForEach` (**never** wrap layout containers, `.containerBackground(for: .widget)`, or `.widgetURL(_:)` in `AnyView`). Hoist `.containerBackground` and the single `.widgetURL` onto the concrete `NvWidgetRootView`.
   - **`AppIntentsPackage` static extraction**: Export `public struct NvWidgetsAppIntentsPackage: AppIntentsPackage`, `NvWidgetActionIntent`, and `NvWidgetEntityConfigIntent` (primitive `@Parameter`s only — never raw `Data`). Every consumer extension target MUST declare `includedPackages: [NvWidgetsAppIntentsPackage.self]` (scaffolded in CLI templates) or Release/TestFlight builds silently drop the intents.
   - **Generic ActivityKit (`NvLiveActivityAttributes`)**: One generic `ActivityAttributes` struct (`kind`, `instanceId`, `ContentState { rev: UInt64, stateB64: String }`) supports multiple Live Activity kinds and iOS 17.2+ Push-to-Start with zero user-authored Swift structs. Interactive buttons conform to `LiveActivityIntent`. (Note: all kinds share one `pushToStartToken` and one `ActivityConfiguration` switching on `kind`; per-instance update tokens stay unique.)
   - **Liquid Glass & Tinted (iOS 18/26)**: Root `Card` lifts to `.containerBackground(for: .widget)`; `Image`/`Icon` apply `.widgetAccentedRenderingMode(...)`; App Group images downsampled via `CGImageSourceCreateThumbnailAtIndex` to `ceil(pt * scale)`.
   - **iOS 18 `ControlWidget`**: Strictly template-based (`SetValueIntent`), intentionally outside arbitrary `SceneReader` layout.

2. **Android (`NvWidgetsAndroid` — Zero-AndroidX Pure `RemoteViews`, NOT Jetpack Glance)**:
   - **Pure `RemoteViews` + ~45–55 tiny static `R.layout.nv_w_*` XML templates** (~15 KB total): Preserves `hosts/android-shell`'s zero-AndroidX / `minSdk 24` baseline, avoids ~2–3 MB Glance/Compose/WorkManager overhead, runs in microseconds in `AppWidgetProvider.onUpdate`, and avoids Glance's 10-child cap.
   - **Verified AOSP `RemoteViews` rules**:
     - `android.widget.Space` is **not** `@RemoteView` — use empty `<View>` `layout_weight="1"` templates (`0dp × 1dp` H / `1dp × 0dp` V) for `Spacer` and `JustifyContent::SpaceBetween`.
     - `TextView.setGravity`/`setTypeface`/`setEllipsize` are **not** `@RemotableViewMethod` — bake `android:ellipsize="end"` into XML, apply bold/italic via `SpannableString` (`StyleSpan`), align via parent `LinearLayout.setGravity` or 3 alignment XML variants.
     - `gap`: API 31+ uses `setViewLayoutMargin(..., COMPLEX_UNIT_DIP)` (0 extra depth); API 24–30 inserts quantized `<View>` spacers (`4/8/12/16dp` H/V). `setViewPadding` converts `dp * density` to px.
     - Bordered `Card`: 2-layer `FrameLayout` (outer `border_color` + `setViewPadding(borderPx)`, inner `background` + API 31 `setViewOutlinePreferredRadius`) or tinted rounded-stroke overlay `ImageView`.
     - API 31+ fast path (`setColorAttr`/`setColorInt`, `RemoteViews(Map<SizeF, RemoteViews>)`, `system_app_widget_*_radius`, native `Switch`/`CheckBox` `RemoteResponse`) + API 24–30 fallbacks; `NvWidgetActionReceiver` checks `intent.hasExtra(RemoteViews.EXTRA_CHECKED)` before falling back to baked `targetValue`.
     - `PendingIntent`: unique `requestCode = hash(widgetId, nodeIdx, actionId)` + unique data URI `nv-widget://action/<widgetId>/<actionId>/<nodeIdx>`, `FLAG_UPDATE_CURRENT | FLAG_IMMUTABLE` (or `FLAG_MUTABLE` with explicit component `Intent(ctx, NvWidgetActionReceiver::class.java)` exclusively for API 31+ `CompoundButton`).
     - Timeline stepping via framework `JobScheduler` / `AlarmManager` (API 24+, **zero AndroidX**); Android 15+ `setWidgetPreview`.

3. **Windows 11 (`NvWidgetsWindows` — MSIX COM `IWidgetProvider`/`IWidgetProvider2` + Adaptive Cards 1.5)**:
   - MSIX/sparse-packaged `com.microsoft.windows.widgets` local COM server; maps `WidgetSize::{Small,Medium,Large}` 1:1 to `WidgetFamily` (rejecting/degrading `ExtraLarge`/`Accessory*`); zero-dep streaming C++ JSON writer (honoring `[INV:zero-runtime-serde-json]`).
   - Emit `Container.showBorder: true` paired with an explicit `style` for borders; always emit `TextBlock.wrap: true` (unless `NoWrap`) with deterministic px → AC enum mapping (`<=12: small`, `13..15: default`, `16..18: medium`, `19..24: large`, `>=25: extraLarge`; weight `<=300: lighter`, `301..599: default`, `>=600: bolder`).
   - `NvSvgPicture` (6 flat opcodes) → `<svg xmlns="..." width="..." height="..." viewBox="...">` base64 data-URI (explicit `width`/`height` avoids WinUI 3 scaling bugs; keep a tiny Direct2D/WIC `<4 KiB` PNG fallback in `svg/windows/` if Widgets Board clips it). Never emit `ms-appx:///`; gate refreshes on `IsActive()`.
   - **Linux / Web**: Linux desktop widgets return honest `NV_MOD_UNSUPPORTED` on `WidgetsHost` (zero coupling to `gtk-shell`/`qt-shell`); Web is Studio preview-only (`nativeview-widgets-web`).

### 3.3 Cross-Platform Lowering & Degradation Matrix

| `NodeStore` Table / Primitive | Apple WidgetKit (`SwiftUI`) | Android (`RemoteViews` 24–35) | Windows 11 (`Adaptive Cards 1.5`) | Enforced Trap / Degradation Rule |
| :--- | :--- | :--- | :--- | :--- |
| **`Layout` (Col / Row)** | `VStack` / `HStack` | Vertical / Horizontal `LinearLayout` + `addView` | `Container` / `ColumnSet`+`Column` | Depth `<= 8`; API 24–30 uses quantized gap `<View>`s. |
| **`Layout` (ZStack / Overlay)** | Pure `ZStack` or `.overlay(alignment:)` | `FrameLayout` (or wrapping `LinearLayout`) | `Container.backgroundImage` (if child 0 is `Image`), else vertical stack | Pure `ZStack` only when all children `> 0` are `Absolute`; mixed children become `.overlay(alignment:)`. |
| **`Layout` (`Spacer`)** | `Spacer` | Empty `<View>` (`weight="1"`, H/V templates) | `Column(width="stretch")` in Row; `verticalContentAlignment` in Col | Never use `<Space>` on Android (`InflateException`). |
| **`Visual` (Card)** | Root: `.containerBackground`; nested: `ContainerRelativeShape` | API 31+: `system_app_widget_*_radius`; bordered: 2-layer `FrameLayout` | `Container` (`style`, `showBorder: true`, `roundedCorners: true`) | Root `Card` lifts to concrete root `.containerBackground`. |
| **`TextContent` + `Typography`** | `Text` (system color / `NvAdaptiveColor`) | `TextView` (`SpannableString`, baked `ellipsize`, `setColorAttr`/`setColorInt`) | `TextBlock` (`wrap: true`, size/weight/color enums) | Precedence: `SystemColor` → `dark_*` pair → fixed RGBA. |
| **`nv.date_text` (`DateText`)** | `Text(timerInterval:countsDown:)` / `Text(date, style:)` | `Chronometer` (API 24+ countdown) | Static formatted text; refreshed while `IsActive()` | Bounded countdown uses `timerInterval`; Android converts `epoch_s` → `elapsedRealtime()`. |
| **`nv.gauge` (`Gauge`)** | `gauge/apple` → SwiftUI `Gauge` | `gauge/android` → `ProgressBar` or cached `Bitmap` | `gauge/windows` → 2-col bar or `<2 KiB` SVG + `TextBlock` | Apple `accessoryInline` extracts first `Icon` + value text. |
| **`nv.progress` (`Progress`)** | `progress/apple` → `ProgressView` | `progress/android` → horizontal `ProgressBar` | `progress/windows` → weighted 2-col `ColumnSet` | Windows AC 1.5 lacks guaranteed native `ProgressBar`. |
| **`nv.image` (`Image`)** | Downsampled `CGImageSource` + `.widgetAccentedRenderingMode` | `FileProvider` `Uri` or bounded `Bitmap` | `https://` or `<8 KiB` data-URI | Fetched via `nv_widget_batch_resource_payload`; zero inline bitmaps. |
| **`nv.svg` (`Svg` / `Icon`)** | `svg/apple` → SwiftUI `Path` (or SF Symbol) | `svg/android` → cached density `Bitmap` | `svg/windows` → `<2 KiB` SVG (or WIC PNG) data-URI | Reuses existing `nv.res.svg_picture` decoder in all 4 hosts. |
| **`nv.interaction` + `nv.widget.action` (`Button`)** | `Button(intent: NvWidgetActionIntent)` | Clickable template + unique `PendingIntent` | `Action.Execute` (`associatedInputs: "none"`) | Canonical length-prefixed `WidgetActionPayload`; `schema_hash` checked before decode. |
| **`nv.toggle` + `nv.widget.action` (`Switch`)** | `toggle/apple` → `Toggle(isOn:intent:)` (`targetValue: !checked`) | `toggle/android` → API 31+ `Switch`/`CheckBox` `RemoteResponse`; pre-31 button | `toggle/windows` → `Container` + `selectAction: Action.Execute` (NOT `Input.Toggle`) | `nv.toggle` carries `label: Str`; lowerers skip 100% of children; Windows `Input.Toggle` does not fire `OnActionInvoked`. |
| **`nv.link` (`Link`)** | `Link` (hoisted to root `.widgetURL` on `Small`/`accessory*`) | `PendingIntent.getActivity(ACTION_VIEW)` | `Action.OpenUrl` | Apple `systemSmall`/`accessory*` ignore inner `Link`. |
| **`nv.widget.style` (`accentable`, `privacy_sensitive`)** | `.widgetAccentable(true)` / `.privacySensitive(true)` | Material You accent / best-effort `KeyguardManager` | AC `accent` style / explicit no-op | 1-word table (`4 B`), 0 dependency from `nativeview-ui` onto `widgets`. |

---

## 4. Planned Invariants & Verification Contract

1. **`widgets-single-scene-abi`**: Widget providers publish strictly `NvSceneView` (exhaustive `SceneFact::ALL` + valid `rects` + `nv_widget_batch_resource_payload`), verified by `SceneReader::open()` across Rust, C++, Swift, and Java with zero custom UI tree wire format.
2. **`widgets-zero-app-overhead`**: `CountingAlloc` + Criterion bench proving normal app rendering (`AdaptiveColor::Fixed`) allocates **0** `nv.adaptive_paint` / `nv.widget.style` rows and **0** extra heap allocations.
3. **`widgets-appex-lean-dag`**: `nativeview-arch-invariants` Cargo metadata DAG test proving a widget extension target pulls **zero** `skia-safe`, `taffy`, `subsecond`, `memmap2`, `libloading`, `tokio`, `hyper`, or `serde_json`, and that `gauge`/`progress`/`date-text`/`toggle` leaves have **zero** dependency on `packages/modules/widgets`.
4. **`widgets-action-and-outbox-safety`**: Unit & stress tests proving (a) arg changes flip `SCHEMA_HASH`, (b) `#[toggle_value]` delivers runtime target `bool`, (c) `WidgetActionPayload` rejects non-canonical/padded bytes, (d) HLC `OpId` ordering survives backward clock jumps, and (e) crash-replay at every step of drain/publish/unlink + concurrent fold produces **zero** double-applies or lost updates.
5. **`widgets-no-static-init-registry`**: Guard banning `inventory`, `linkme`, `ctor`, and `#[used]` link-section registration in `packages/modules/widgets/**`.
6. **Existing repository guards honored throughout**: `[INV:single-scene-abi]`, `[INV:zero-dioxus]`, `[INV:direct-ffi-specs-discovered]`, `[INV:module-and-host-boundaries]`, `[INV:os-module-single-source]`, `[INV:zero-runtime-serde-json]`, `[INV:no-manual-repr-enum-converters]`, `[INV:host-policy-single-source]`, `[INV:host-prod-loc-ratchet]`, `[INV:dynamic-type-no-fixed-text-height]`, `[INV:ui-state-invariant-border-width]`, `[INV:max-650-lines]`.

---

## 5. Phased Vertical-Slice Delivery Plan

| Slice | Deliverables | Honest Non-Mock Verification |
| :--- | :--- | :--- |
| **Slice 1 — Foundations, Adaptive Colors, Shared JNI Packer & Pure-Spec Primitives** | Patch `nativeview/dioxus` to feature-gate `subsecond` (+ bump `Cargo.toml`); gate `libloading`/`loader` behind `dynamic-loader` in `packages/core/engine` (`default-features = false` in `nativeview-dioxus`/`nativeview-interop`/`nativeview-host-services`/`nativeview-widgets`); add `SystemColor`/`SemanticTone`/`AdaptivePaint` (`nv.adaptive_paint`) in `nativeview-tables`, `AdaptiveColor` in `TypedStyle`, leaf-diffing `TableAttr` + `PressAction`/`ToggleAction` in `Option<TableAttr>` from `html_invoker_table`; extract `CachedDirectBuffer` + `pack()` into `packages/core/host-cxx/include/nv/host/jni_frame_packer.hpp` (with `Placement-Growth` trailer + `hosts/android-shell` ceiling drop); extract `nv-theme` (or feature-gate heavy `nativeview-ui` deps); scaffold pure-spec Dioxus-free `packages/modules/{gauge,progress,date-text,toggle}/` (`nv.toggle` with `label: Str`) + `web/` + `skia/` leaves (registering in both `ALL_MODULE_TABLES` & `module_table_headers()`); add `nv_table: Option<TableAttr>` to `nativeview-ui` layout/control components, add `ZStack`/`Spacer`/`Gauge`/`Progress`/`DateText`, attach `nv.toggle` on `Switch` (preserving fallback + `core_controls_guard`), guard `Button`/`Switch` `onpress`. | `nv codegen abi --check`, `nativeview-arch-invariants`, `android-shell` JNI parity test, `TableAttr` leaf-diff no-leak/no-churn tests, `widgets-zero-app-overhead` `CountingAlloc` test, `wasm32` + native Clippy `-D warnings`, Skia/Web golden & browser verification. |
| **Slice 2 — `packages/modules/widgets/` Core, `NvWidgetBatch`, `#[widget_action]`/`#[widget_rpc]` & Studio Preview** | Author `src/spec.rs` (`#[nativeview_hybrid_spec]` `WidgetsHost` `impl = "host"`, `0x001A` incl. ActivityKit push-token events), `include/nv/widgets/scene.h` (stateless provider + `nv_widget_configure_container` + scoped `NvWidgetBatch` using `NvBufferSlice`), `WidgetProducer`/`WidgetBatchSession`, `WidgetStyle` (1w) + `WidgetAction` (8w) registered in both `ALL_MODULE_TABLES` & `module_table_headers()` + canonical length-prefixed `WidgetActionPayload`, zero-Taffy exhaustive `WidgetScenePublisher` (pruning `nv.toggle` children before depth/node caps), `nativeview-widgets-macros` (`#[widget_action]`, `#[widget_rpc]`), `WidgetActionRouter`, HLC crash-safe outbox `store.rs` (pre-write `F_SETPROTECTIONCLASS` on iOS + pending-op TTL), `nativeview-widgets-dioxus` (`DioxusWidgetProducer` + optional zero-Tokio `WidgetLocalWorker`), and `nativeview-widgets-web` Studio preview. | Cross-language `SceneReader::open()` + `resource_payload` tests (Rust/C++/Swift/Java), 24-entry `NvWidgetBatch` reuse alloc bench, crash-replay & clock-jump outbox fuzz/stress tests, `widgets-appex-lean-dag` guard, Studio multi-family Light/Dark/Tinted browser review. |
| **Slice 3 — Apple Leaves (`NativeViewWidgetsHostApple`, `NativeViewWidgetsProviderApple`, & `{svg,gauge,progress,date-text,toggle}/apple`)** | Split `widgets/Package.swift` into App (`NativeViewWidgetsHostApple`) & `.appex` (`NativeViewWidgetsProviderApple`); implement module-owned Swift 6 leaves depending only on `NativeViewHost` + `CNvAbi` (`NvToggleWidgetView<Intent: AppIntent>`, `NvGaugeView`, `NvSvgPathView`, …); eager `SceneReader` → `Sendable` `NvWidgetNode` lowering (zero `AnyView` on layout/background/widgetURL, root-hoisted `.containerBackground`/`.widgetURL`, pure `ZStack` vs `.overlay`), `NvAdaptiveColor` `ShapeStyle` + `SystemColor`, `NvWidgetsAppIntentsPackage` (`NvWidgetActionIntent`, `NvWidgetEntityConfigIntent`), `#if canImport(ActivityKit) && os(iOS)` `NvLiveActivityAttributes` + `URLSession` `PerformHttp`. | `swift test` (Swift 6 strict concurrency, `SceneReader` lowering, `systemSmall` link hoisting, `accessoryInline` extraction, toggle target polarity, `ZStack` vs corner-badge `.overlay`, dark `ShapeStyle`), real iOS Simulator WidgetKit extension + `AppIntent` tap + `PerformHttp` rollback + Light/Dark/Tinted + RSS (<15 MB) verification. |
| **Slice 4 — Android Leaves (`NvWidgetsAndroid` & `{svg,gauge,progress,date-text,toggle}/android`)** | Zero-AndroidX `com.android.library` leaves (`includeBuild` against `io.github.nativeview:nativeview-host-java`); `SceneReader` → pure `RemoteViews` + ~45–55 XML templates (`<View>` spacers, `SpannableString`, baked `ellipsize`, API 31+ `setColorAttr`/`setColorInt`/`Map<SizeF>`/`Switch` `RemoteResponse` + API 24–30 quantized gap spacers & fallbacks), `JobScheduler`/`AlarmManager` stepping, `NvWidgetConfigureActivity`, `jni_frame_packer.hpp` + `resourcePayload` JNI bridge, `NvWidgetActionReceiver` (`goAsync()` `HttpURLConnection`, `hasExtra(EXTRA_CHECKED)`). | Robolectric API 24 + API 34 inflation/depth/PendingIntent-uniqueness tests, `-Xcheck:jni`, Android Emulator pinned widget + configure + tap + async RPC rollback verification. |
| **Slice 5 — Windows Leaves (`NvWidgetsWindows` & `{svg,gauge,progress,date-text,toggle}/windows`)** | C++/WinRT MSIX `IWidgetProvider` / `IWidgetProvider2` (`Input.ChoiceSet` customization), zero-dep streaming Adaptive Cards 1.5 JSON emitter (`showBorder: true`, `wrap: true`, size/weight buckets, explicit `width`/`height` on `<svg>` + WIC PNG fallback), module-owned header-only C++20 fragment emitters, `selectAction` live toggle & `HttpClient` `PerformHttp`, `IsActive()`-gated refresh. | MSVC `/W4 /WX` build + Adaptive Card 1.5 schema validation tests + real Windows 11 Widgets Board verification on `samuel-pc`. |
