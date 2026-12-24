# `NativeViewWatchOS` — Native View Engine Backend for watchOS

Swift Package Manager library that embeds **Native View Engine (NV)** Rust components on **watchOS 9+** using pure SwiftUI `Canvas` and watchOS controls. (For iOS, iPadOS, macOS, tvOS, and visionOS, use `NativeViewApple` in `packages/backends/apple`.)

## Features

Every surface runs on **`libnv_runtime`** (`NvRuntimeApi`, linked into the app; resolved with
`dlsym("nv_runtime_get_interface")`): the runtime owns the app, reconcile, layout (with native
CoreText measurement), scroll state, hit testing, and pairing; Swift paints its zero-copy
`NvSceneView` through `NativeViewHost.SceneReader` and the generated `NvTables` specs.

- **`NvSurfaceRepresentable`**: SwiftUI `View` for watchOS: paints the scene (`NvSceneCanvasView`), negotiates intrinsic size via the app's `NvLayoutApi::measure`, and pushes deduplicated props (`set_props`).
- **`NvSurfaceController`**: attaches an app (`nv_get_interface`: explicit, `NvStaticInterfaceTable`, or `dlopen`), forwards props / input / hot patches (`apply_hot_patch`), Tier-2 reloads with `snapshot_state` / `restore_state`, drains outbound app events, and pairs with `nv dev` (`pair_connect`).
- **`NvSceneStore` / `NvRuntimeTables` / `NvSceneRenderer`**: zero-copy scene reads (visual, inherited typography, text, text input, scroll, accessibility, `z_index` order, plus opt-in `NvSwiftUIPaintComponent` leaves).

This package holds only SwiftUI rendering and glue. Everything a Swift host needs without SwiftUI comes
from `packages/core/host-swift`: the session (`NvRuntimeSession`), app lookup (`NvStaticInterfaceTable`),
typed and dynamic props (`NvDirectEncodable`, `DynamicValue`), and events (`EventBatchBuilder`, `BatchEvent`).
`onEvent` handlers receive `BatchEvent`s; send input with `controller.dispatchBatch { $0.pushPress(…) }`.

Generated inputs (`cargo xtask codegen abi`): `CNvAbi` imports
`packages/core/host-cxx/include/nv/generated/{nv_abi,nv_runtime_abi}.generated.h` in place.

## Usage Example

```swift
import SwiftUI
import NativeViewWatchOS

struct CounterHostView: View {
    @StateObject private var controller = try! NvSurfaceController(vtableSymbol: "nv_get_interface")
    @State private var count = 0

    var body: some View {
        VStack(spacing: 16) {
            NvSurfaceRepresentable(
                componentName: "NvCounterCard",
                vtableSymbol: "nv_get_interface",
                props: [
                    "title": "SwiftUI + NV",
                    "count": count,
                ],
                controller: controller,
                onEvent: { event in
                    if event.name == "onIncrement" {
                        count += 1
                    }
                }
            )
            Button("Reset") {
                controller.dispatchCommand(name: "reset")
            }
        }
        .padding()
    }
}
```

## Codegen Integration

`nativeview-codegen` (`export_swiftui`) generates typed SwiftUI `View` wrappers targeting `NativeViewWatchOS` on `#if os(watchOS)` and `NativeViewApple` on iOS, iPadOS, macOS, tvOS, and visionOS.
