# nv_host_cxx

Header-only, zero-dependency C11 + C++20 NV host runtime. It holds the static half of every
C / C++ / Objective-C++ host binding. Codegen emits only thin data next to it: ABI structs, table
keys, and field specs.

| Header | Language | Contents |
|---|---|---|
| `nv/host/api.h` | C11 / C++20 | `NV_API`, `NV_EXTERN_C_BEGIN/END`, `NV_STATIC_ASSERT`, `NV_ALIGNOF`, `NV_ALIGNAS`, `NV_OFFSETOF`, little-endian guard, alignment-free `nv_load_*_le` / `nv_store_*_le`, bit-field extract / sign-extend |
| `nv/host/xxh64.h` | C11 (`static inline`) / C++20 (`constexpr`) | Canonical XXH64 (`nv_xxh64*`), bit-identical to Rust `nativeview-hash`, and `NvKey64` |
| `nv/host/xxh64.hpp` | C++20 | `nv::host::Xxh64Hasher` and `xxh64()` (`constexpr`); `const_id()` / `Key64::of()` are `consteval` and reject non-UTF-8 names at compile time (runtime names: `nv_key64_of`, which returns 0 for invalid UTF-8) |
| `nv/host/utf8.h` | C11 / C++20 | Allocation-free strict UTF-8 validation (same acceptance as Rust `str::from_utf8`) |
| `nv/host/table_word.h` | C11 / C++20 | `NvFieldKind`, `NvFieldSpec`, `nv_field_valid` / `nv_field_fits`, field / `Length` / RGBA word decoding; every bit helper is total (an invalid range reads 0, never a UB shift) |
| `nv/host/bin_codec.hpp` | C++20 | `BinReader` / `BinWriter`: bounds-checked LE primitives plus the tagged `NvBinValue` format, with sticky errors (`to_string(BinError)` names them), no exceptions, and zero heap allocations on read |
| `nv/host/utf16.hpp` | C++20 | Strict `utf16_to_utf8` / `utf8_to_utf16` (lone surrogates and invalid UTF-8 are `nullopt`) |
| `nv/host/table_reader.hpp` | C++20 | `TableReader` over any `NvTableView`-shaped struct (`std::optional` on every read; specs that do not fit the row read `nullopt`); `field()` is `consteval` and rejects invalid specs at compile time |
| `nv/host/scene_reader.hpp` | C++20 | `SceneReader<View>` over the generated `NvSceneView`. It validates once, then does O(1) bounds-checked reads. |
| `nv/host/hybrid_runtime.hpp` | C++20 | `HybridStatus`, `HostStatus`, `check_schema`, `DynamicValue` (`from_bytes` validates a buffer, `read` a reader's next value with sticky errors); with `bin_codec.hpp`, the runtime of every generated C++ hybrid client and JNI glue (`nv codegen hybrid`) |
| `nv/host/value_tree.hpp` | C++20 (+ generated ABI header) | `NvValueTree`: the C `NvValue` view of a `DynamicValue`, for C signatures that take `NvValue` |
| `nv/host/runtime_session.hpp` | C++20 | `RuntimeSession` / `RuntimeSceneGuard` (borrowed `resource(id)` payloads) / `SceneReader` over `libnv_runtime`'s `NvRuntimeApi`, including the runtime's app files: `load_app_module` (staged `cdylib` copies, state-carrying hot reload) and `save_state_file` / `restore_state_file` / `clear_state_file` (the engine's checksummed, crash-atomic `StateFile`); `scroll_to` (absolute, runtime-clamped scroll) |
| `nv/host/bound_table.hpp` | C++20 | `BoundTable` (a generated `NvTableDesc` resolved in one scene, O(1) node → row; a dense table's row belongs to a node only when its `table_set` bit is set) and `RowRef` (row or defaults); packed `NodeId` helpers |
| `nv/host/scene_nodes.hpp` | C++20 | `SceneTables` (every core table a view host renders) and `read_node` → `NodeData` (kind, absolute / local rects, visual, inherited typography, text, scroll, interaction, accessibility); `aria_role` / `accessible_label` (explicit or kind-native semantics shared by every host) |
| `nv/host/urls.hpp` | C++20 | URL policy: `local_file_path` / `local_decoded_path` (local paths / `file:` URLs on localhost: no UNC or remote hosts) |
| `nv/host/launch_options.hpp` | C++20 | Shared native-shell command line (`--dylib` / `--pair` / `--state` / ... + host flags) and app-state lifecycle (`resolve_launch_state`, `state_action_after_load`: a fallback app never touches the failed app's state) |
| `nv/host/retained_tree.hpp` | C++20 | `RetainedTree<Adapter>`: O(changed) native-view reconciler (removals, `dirty_indices`, typography cascades, generation-checked slot reuse, relinking recreated views; `display: contents` nodes get no view, their children join the nearest box ancestor) |
| `nv/host/session.hpp` | C++20 | `HostSession`: runtime surface + in-process / runtime-loaded `cdylib` (hot reload, `ModuleError` status mapping) / paired app, UI-thread wake poster, `EventFactory` (press / pointer / text / focus / scroll), emitted-event sink, props, app-state files |
| `nv/host/app_state.hpp` | C++20 | App-state path policy only: per-app cache path, `NV_STATE_DISABLE` / `NV_STATE_PATH`, `reset_requested()` (`NV_RESET_STATE`); the file itself is the runtime's |
| `nv/host/nv02_writer.hpp` | C++20 | `Nv02Writer`: `NV02` frames from generated `NV_TABLE_<T>_DESC`s (C++ apps, demos, fixtures) |
| `nv/host/core_resources.hpp` | C++20 | `AriaRelations` codec, box-shadow geometry and the shadow list a host keeps across frames |
| `nv/host/filter_stages.hpp` | C++20 | Filter stage chain a host keeps across frames |
| `nv/host/resource_uri.hpp` | C++20 | Which URI and asset strings a host may load |
| `nv/generated/nv_{mask_image,box_shadows,filter_list}.generated.hpp` | C++20 | Generated readers of those resources |
| `nv/host/demo_counter_app.hpp` | C++20 | Built-in counter demo app (`nv_get_interface`) shared by every native shell and fixture |
| `tests/support/include/nv/host/testing/scripted_app.hpp` | C++20 (tests) | `ScriptedApp`: a C ABI app whose frames a test writes, recording dispatched events (shared by every host suite) |
| `tests/support/include/nv/host/testing/loopback_pair_server.hpp` | C++20 (tests) | `LoopbackPairServer`: in-process `ws://` pairing server (handshake, HelloAck, queued `NV02` keyframes) for live paired round trips (POSIX + Winsock) |
| `nv/host/surface_sessions.hpp` | C++20 | `surface_matches`, the thread-safe `SessionTable<Session, kNotFound>` (`require` / `take_required` throw `NV_MOD_NOT_FOUND`), and `SessionRegistryOps` (close / tear down a surface's sessions) of surface-scoped Direct-FFI modules (video, web view) |
| `nv/host/session_view.hpp` | C++20 | `SessionViewComponent<Handle, Ctx, Traits>`: the `NativeViewComponent` binding a row's Direct-FFI session to a per-node native container (GTK4 / Qt 6 aliases live in the backends' `session_view.hpp`) |
| `nv/host/cancel_tracker.hpp` | C++20 | `CancelTracker`: bounded tracker of in-flight and pre-cancelled async requests (tombstones), shared by share, web-auth and notification hosts |
| `nv/host/jni.hpp` | C++20 (+ `<jni.h>`) | CheckJNI-clean helpers of the generated JNI glue: `throw_java_exception`, strict `direct_buffer_span`, `to_jbyte_array`, and UTF-16 (never Modified UTF-8) `utf8_of` / `java_string` |
| `nv/host/jni_frame_packer.hpp` | C++20 (+ `<jni.h>`) | Shared `CachedDirectBuffer` and `JniFramePacker` packing validated `(SceneReader, NvSceneView)` frames into the generated `NvJniFrame` layout (`hosts/android-shell` and `NvWidgetsAndroid`) |

`BinWriter` records `InvalidUtf8` for strings that are not well-formed UTF-8, and `TooLarge` for a
length above `u32`; a rejected write leaves no bytes at all. `end(mark)` records `InvalidMark`
when the mark:

- is stale: it predates `clear()`, which bumps the mark's generation;
- is already closed;
- does not point just past an `Array` / `Map` tag.

`BinReader` bounds every child read by its container's end, as Rust does: while validating, and
between `begin_array()` / `begin_map()` (which return a `ReadMark` with the entry count) and
`end(mark)`, which also requires the payload to have been read exactly (`TrailingBytes`).

The readers are templates over the generated structs, so the node record layout is never
hard-coded here. A codegen change to `NvNodeRow` / `NvEvent` needs no edit in this package.

## Use

```cmake
add_subdirectory(${NV_ROOT}/packages/core/host-cxx nv_host_cxx)
target_link_libraries(my_target PRIVATE nv::host_cxx)
```

```cpp
#include <nv/host/scene_reader.hpp>
constexpr auto kVisual = nv::host::Key64::of("nv.visual");  // baked at compile time
auto scene = nv::host::SceneReader<NvSceneView>::open(view);  // checks NV_RUNTIME_SCHEMA_HASH
```

## Generated data

`nv codegen abi` writes `include/nv/generated/nv_abi.generated.h` (Core + runtime / scene C ABI with layout `static_assert`s for LP64, ILP32 and i386 System V), `include/nv/generated/nv_tables.generated.h` (table keys, defaults, `NvFieldSpec`s, X-macro lists) and `tests/hash_vectors.generated.h`. All three are gitignored; the CMake helper `cxx/cmake/NvCodegen.cmake` regenerates them when stale. `tests/test_generated.cpp` checks every generated key and field spec at compile time.

## Verify

`scripts/host-runtimes.sh cxx` runs this suite. `scripts/check-all.sh` runs it too (`--only host-cxx` for this one alone).

```bash
cmake -S packages/core/host-cxx -B "$TMPDIR/nv-host-cxx" -G Ninja && cmake --build "$TMPDIR/nv-host-cxx" \
  && ctest --test-dir "$TMPDIR/nv-host-cxx" --output-on-failure
```

The suites build with `-Wall -Wextra -Werror -pedantic -Wconversion -Wsign-conversion -Wshadow`
under ASan and UBSan:

- C11 (`tests/c11.c`)
- C++20 XXH64, including `static_assert` golden vectors (`tests/xxh64.cpp`)
- `BinReader` / `BinWriter` (`tests/bin_codec.cpp`): golden bytes, every truncated prefix, count bombs, depth 64/65, a 20k-case fuzz, and a counting `operator new` that proves reads and steady-state writes do not allocate
- Table / scene layout and bounds (`tests/table_scene.cpp`)
- Negative compile checks (`tests/compile_fail.cpp`): invalid `field()` specs and non-UTF-8 `Key64::of` names must not compile
