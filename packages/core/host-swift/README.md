# NativeViewHost (Swift)

Zero-dependency SwiftPM package: the static NV host runtime for Apple platforms. It builds in Swift 6
language mode, so strict concurrency is on.

| File | Contents |
|---|---|
| `codec/Xxh64.swift` | `Xxh64` / `Xxh64Hasher`: canonical XXH64, bit-identical to Rust `nativeview-hash`; an allocation-free value type |
| `codec/Key64.swift` | `Key64`: 64-bit identity key with `(lo, hi)` halves |
| `codec/Bin.swift` | `BinReader` / `BinWriter` (typed `throws(BinError)`), the `NvBinValue` format, `Utf8.isValid` |
| `codec/Dynamic.swift` | `DynamicValue`: one owned `NvBinValue`; `BinWriter.writeAny` converts untyped Swift values (`[String: Any]` props) |
| `scene/TableReader.swift` | `FieldKind` (0..13), `OptEncoding`, `FieldSpec`, `LengthValue`, `GridLineValue`, `Rgba`, `StrSpan`, `TableReader`, `TableViewABI` |
| `scene/Reader.swift` | `SceneReader<View: SceneViewABI>` over `libnv_runtime`'s `NvSceneView` (`NvNodeRow` / `NvLayoutRect` / slabs / tables), typed `NodeId`, inherited-table & per-table `EventSet` helpers: validates once, then O(1) bounds-checked, allocation-free reads |
| `runtime/EventTypes.swift` | Uniform 64-byte `EventRecord`, `EventFlags`, table-scoped event IDs, `EventWire`, `EventValidationError` |
| `runtime/EventCodec.swift` | `EventBatchBuilder` & zero-alloc ingress-validated `EventBatchReader` + `NV0V` v2 wire codec (`NativeViewHostAbi` bridges directly to C `NvEventBatch`) |
| `runtime/BatchEvent.swift` | `BatchEvent`: one event that owns its batch, for handlers that outlive the borrowed one |
| `runtime/Hybrid.swift` | `HybridStatus`, `HostStatus`, `HybridError` |

`NativeViewHostAbi` adds the parts typed by the generated C ABI. A host drives `libnv_runtime` through them:

| File | Contents |
|---|---|
| `runtime/Session.swift`, `runtime/Session+Frames.swift` | `NvRuntimeSession`: one runtime surface over every `NvRuntimeApi` slot; callbacks, scene and resource borrows, props, input, pairing |
| `runtime/Interface.swift` | `NvStaticInterfaceTable` and `NvInterfaceResolver`: where an app's `nv_get_interface` comes from |
| `ValueTree.swift` | `NvValueTree`: the C `NvValue` graph of one call; `withScratch` starts it on the stack |
| `DirectProps.swift` | `NvDirectEncodable` props and the `NvDirectValue` types they hold, written straight into `set_props` entries |
| `scene/LeafMeasure.swift` | `NvLeafTextMeasurer` and the input helpers of intrinsic leaf measurers |
| `scene/Conformances.swift` | The generated C structs as `NativeViewHost` reader types; `NvScene` |

`NativeViewHostAbi` also serves scenes a host writes itself, without `libnv_runtime` (the module
example apps and the SwiftUI test double use it):

| File | Contents |
|---|---|
| `scene/Writer.swift` | `SceneWriter`: node rows, rects, slabs, word-table rows (`edit`, `visual`, `put` / `putI64` / `putStr` through generated `FieldSpec`s), flat resources and node facts |
| `scene/Snapshot.swift` | `PublishedScene`: one frozen frame (`NvSceneView`) owning every pinned buffer it points into |
| `scene/Surface.swift` | `SceneSurface`: a writer served as a surface; `scene_acquire` lends the current frame per thread until `scene_release`, `resource_payload` reads the borrowed frame |
| `scene/Runtime.swift` | `SceneRuntime`: an in-process `NvRuntimeApi` routing sessions to registered surfaces by surface id |

```swift
final class Stage: SceneSurface, @unchecked Sendable {
    func rebuild(width: CGFloat) {
        withLock {
            clearNodes()
            nextFrame()
            let root = addNode(rect: CGRect(x: 0, y: 0, width: width, height: 120))
            visual(root) { SceneWriter.put(&$0, NvTables.Visual.background, Rgba.pack(15, 23, 42)) }
        }
    }
}
// NativeViewWatchOS: a controller whose runtime is `SceneRuntime.api`.
let controller = try NvSurfaceController(scene: stage, components: components)
```

Reading the live scene:

```swift
let session = try NvRuntimeSession(surfaceId: 1)
let frame = try session.withScene { scene in scene.frameId }
```

- `FieldSpec.init` throws for an invalid spec, so every `FieldSpec` is well-formed.
- Wire lengths, offsets and counts are compared as `UInt64` before they become an `Int`, so hostile input
  cannot trap, including on 32-bit `arm64_32` watchOS. The suite compile-checks `arm64_32` when the
  watchOS SDK is present.
- While validating, reads stay inside the container being checked, and strings are validated in place
  without being decoded.
- Container marks carry the writer's generation, so `end` rejects a stale mark (from before
  `clear()`) and a container that is already closed.
- The allocation guard counts every malloc call through libmalloc's `malloc_logger` hook. It runs in
  the release suite (`swift test -c release`); in `-Onone` builds even trivial calls allocate.

`Tests/CNvHostTestABI` is a test-only C mirror of those structs. It proves this conformance in CI.

## Verify

`scripts/host-runtimes.sh swift` runs this suite. `scripts/check-all.sh` runs it too (`--only host-swift` for this one alone).

```bash
swift test --package-path packages/core/host-swift --scratch-path "$TMPDIR/nv-host-swift" -Xswiftc -warnings-as-errors
```
