# `NativeViewSwiftUI` — Native View Engine Host Kit for SwiftUI / UIKit / AppKit

Swift Package Manager library that embeds any **Native View Engine (NV)** Rust component directly into SwiftUI on **iOS 16+** (`UIViewRepresentable`) and **macOS 13+** (`NSViewRepresentable`).

## Features

Every surface runs on **`libnv_runtime`** (`NvRuntimeApi`, linked into the app; resolved with
`dlsym("nv_runtime_get_interface")`): the runtime owns the app, reconcile, layout (with native
CoreText measurement), scroll state, hit testing, and pairing; Swift paints its zero-copy
`NvSceneView` through `NativeViewHost.SceneReader` and the generated `NvTables` specs.

- **`NvSurfaceRepresentable`**: one SwiftUI `View` on iOS, macOS, tvOS, watchOS, and visionOS: paints the scene (`NvSceneCanvasView`), negotiates intrinsic size via the app's `NvLayoutApi::measure`, and pushes deduplicated props (`set_props`).
- **`NvSurfaceController`**: attaches an app (`nv_get_interface`: explicit, `NvStaticInterfaceTable`, or `dlopen`), forwards props / input / hot patches (`apply_hot_patch`), Tier-2 reloads with `snapshot_state` / `restore_state`, drains outbound app events, and pairs with `nv dev` (`pair_connect`).
- **`NvRuntimeSession`**: RAII Swift wrapper over every `NvRuntimeApi` slot (wake + text-measurer trampolines, `withScene` borrows).
- **`NvSceneStore` / `NvRuntimeTables` / `NvSceneRenderer`**: zero-copy scene reads (visual, inherited typography, text, text input, scroll, accessibility, `z_index` order, plus opt-in `NvSwiftUIPaintComponent` leaves).
- **`NvChannelClient`**: Thread-safe pub/sub and retained shared-state bridge to `NvChannelBus`.

Generated inputs (`cargo run --locked -p nativeview-cli -- codegen abi`): `CNvAbi` imports
`packages/core/host-cxx/include/nv/host/{nativeview_abi,nv_runtime_abi}.generated.h` in place, and
`Sources/NativeViewSwiftUI/NvTables.generated.swift` holds the table / enum mirrors.

## Usage Example

```swift
import SwiftUI
import NativeViewSwiftUI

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

`nativeview-codegen` (`export_swiftui`) generates typed SwiftUI `View` wrappers targeting `import NativeViewSwiftUI` and `NvSurfaceRepresentable` directly.
