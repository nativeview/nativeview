# Upstream Issues (`docs/UPSTREAM.md`)

Known bugs, quirks, and footguns discovered in upstream dependencies or platform toolkits, along with our local mitigations. Whenever an agent or delegate hits a real upstream issue, append a concise entry here with exact version/file/workaround details.

---

### React Native Yoga (`yogacore`)

- **`StyleValuePool` float-to-int overflow UB on large scalars**
  - **Observed**: Passing finite floats with large magnitude (`|v| > 1e7f`) into Yoga style setters triggers signed integer overflow UB inside Yoga's `StyleValuePool` under UBSan.
  - **Mitigation**: `cxx/nve-fabric-bridge/src/command_decoder.hpp` (`is_valid_scalar`) rejects non-finite values and scalars with `|v| > 1e7f` before they reach Yoga.
- **Detached `YGNodeRef` returns `NaN` layout metrics**
  - **Observed**: Reading `YGNodeLayoutGet{Left,Top,Width,Height}` on a node that was never laid out or was detached returns `NaN`, which triggers AppKit's `_NSViewValidateGeometry` `SIGTRAP` if forwarded into `NSView.frame`.
  - **Mitigation**: `cxx/nve-fabric-bridge/src/fabric_adapter.cpp` sanitizes non-finite layout outputs to `0.0f`, and `hosts/apple-common/NveAppleComponentHost.mm` guards `frame` geometry.

### Dioxus (`dioxus-core 0.7.10`)

- **Nested `Text` wrapper/leaf split for inline literals**
  - **Observed**: `text { style: "...", "literal" }` emits a styled parent `Text` element wrapping an unstyled child `Text` leaf node, so host shells that don't inherit text styles render invisible or unstyled leaves.
  - **Mitigation**: `crates/nve-dioxus/src/lib.rs` and `cxx/nve-fabric-bridge/src/fabric_adapter.cpp` propagate `text_color` and `font_size` from styled parent `Text` nodes down to unstyled child `Text` leaves; native hosts mount wrapper `Text` nodes with children as containers and leaf `Text` nodes as native text labels.
- **Event attribute `"on"` prefix mismatch**
  - **Observed**: `WriteMutations` delivers event attributes prefixed with `"on"` (e.g., `"onclick"`), while `VirtualDom::runtime().handle_event` expects the unprefixed name (`"click"`).
  - **Mitigation**: `crates/nve-dioxus/src/lib.rs` strips the leading `"on"` via `attr.name.get(2..)`.

### Dioxus `subsecond 0.7.10` (via `dioxus-core 0.7.10`)

- **Unconditional wasm32 dependency on wasm-bindgen/js-sys/web-sys/wasm-bindgen-futures**
  - **Observed**: `dioxus-core` depends on `subsecond` non-optionally, and `subsecond` pulls the whole wasm-bindgen stack on `wasm32` for its browser patch loader. A wasm built *without* the wasm-bindgen CLI keeps every js-sys `__wbindgen_describe_*` export: counter 299 KB → 521 KB raw (+38 % brotli). Every Dioxus wasm user is forced through wasm-bindgen.
  - **Mitigation**: `hosts/web-raw/patches/subsecond` (root `[patch.crates-io]`) moves the loader and those deps behind an opt-in `wasm-patching` feature. Upstream candidate. See `docs/research/wasm-size/boundary.md`.

### wasm-bindgen `0.2.130` + Cargo `strip = "symbols"`

- **`target_features` section stripped → retptr glue**
  - **Observed**: `strip = "symbols"` makes wasm-ld drop `target_features`, so wasm-bindgen cannot see multivalue, warns, and emits the shadow-stack `retptr` return ABI (JS glue 58 KB → 64 KB raw).
  - **Mitigation**: use `strip = "debuginfo"` and strip custom sections after wasm-bindgen (`wasm-tools strip -a`). Upstream: wasm-bindgen PRs #5205/#5382.

### rustc 1.98.1 `wasm-ld` (wasm32-unknown-unknown)

- **Padded 5-byte LEB128 relocations in the final binary**
  - **Observed**: the linked wasm keeps padded relocation LEBs. wasm-bindgen (walrus) and wasm-opt re-encode silently, so a pipeline without them is 7.4 % larger (counter 277 KB → 299 KB raw, +1.25 KB brotli).
  - **Mitigation**: `-C link-arg=--compress-relocations` (no debuginfo) or any binaryen round trip.

### Browsers (Chrome 13x): synchronous events inside DOM mutations

- **Removing a focused `<input>` fires `blur` synchronously, mid-mutation**
  - **Observed**: a host that dispatches DOM events into Rust immediately gets re-entered while a frame is still being applied. With `RefCell` this is a `BorrowMutError` panic (`unreachable` under panic=abort).
  - **Mitigation**: `hosts/web-shell` uses `try_borrow_mut`, so the event waits until the next pump. `hosts/web-raw/nve_dom.js` queues events raised during `apply` and flushes them afterwards.

### Rust `std` on `wasm32-unknown-unknown`

- **`std::time::Instant::now()` panics at runtime**
  - **Observed**: Calling `std::time::Instant::now()` inside `DioxusSurface::render_frame` causes an immediate runtime panic when booted in browser WASM (`hosts/web-shell`).
  - **Mitigation**: Target-gated `FrameTimer` in `crates/nve-dioxus/src/lib.rs` (real `Instant` on native, no-op on `wasm32`).

### Xcode 27 / CoreSimulator

- **`Simulator.app` replaced by `DeviceHub.app`**
  - **Observed**: In Xcode 27, `/Applications/Xcode.app/Contents/Developer/Applications/Simulator.app` is absent (`open -a Simulator` fails with `Unable to find application named 'Simulator'`); the Simulator GUI lives at `/Applications/Xcode.app/Contents/Applications/DeviceHub.app`.
  - **Mitigation**: `hosts/ios-shell/run-simulator.sh` checks `$DEV_DIR/Applications/Simulator.app` first, falls back to `$DEV_DIR/../Applications/DeviceHub.app`, and keeps GUI launch non-fatal so `xcrun simctl install` and `launch` always succeed.

### GTK 4 (`gtk4 4.24.2`)

- **`gtk_fixed_get_child_position` returns `(0, 0)` on unmapped widgets**
  - **Observed**: In GTK 4.24.2, `gtk_fixed_get_child_position` delegates to `gtk_widget_compute_point`, which returns `(0, 0)` for unmapped/offscreen widgets (such as headless CTest fixtures).
  - **Mitigation**: Read child translation from `gtk_fixed_get_child_transform` + `gsk_transform_to_translate` (see `hosts/gtk-shell/tests/gtk_shell_test.cpp`).

### Eclipse OpenJ9 (`openj9 0.59.0` / OpenJDK 25.0.3) + Android SDK `d8` (`build-tools 36.0.0`)

- **Scavenger GC assertion crash (`ScavengerRootScanner.hpp:105`) during `d8` dexing**
  - **Observed**: When Eclipse OpenJ9 0.59.0 is the default `java` on `PATH` on macOS arm64, Android `build-tools/36.0.0/d8` crashes inside `ForkJoinPool` (`com/android/tools/r8/internal/n30.<init>(I)V`) with `Misaligned object` / `j9mm.479 ** ASSERTION FAILED ** at .../openj9/runtime/gc_glue_java/ScavengerRootScanner.hpp:105` and hangs for ~70s writing multi-GB core/javacore/snap dumps.
  - **Mitigation**: `hosts/android-shell/run-emulator.sh` detects OpenJ9 and automatically switches `JAVA_HOME`/`PATH` to an installed HotSpot/JBR JDK (e.g., Android Studio JBR or Adoptium Temurin) before invoking `javac`/`d8`/`apksigner`, falling back to `-JXgcpolicy:optthruput -JXdump:none` if no HotSpot JDK is installed.

### iOS 27 Simulator SDK (`iPhoneSimulator27.0.sdk`)

- **Fatal `SIGTRAP` at launch without `UIScene` lifecycle adoption**
  - **Observed**: Apps linked against `iPhoneSimulator27.0.sdk` that still create a `UIWindow` in `UIApplicationDelegate` without `UIApplicationSceneManifest` / `UIWindowSceneDelegate` trap immediately on launch inside `UIKitCore`'s `___UIApplicationEvaluateRuntimeIssueForNoSceneLifecycleAdoption_block_invoke` (`EXC_BREAKPOINT` / `SIGTRAP`).
  - **Mitigation**: `hosts/ios-shell/Info.plist` declares `UIApplicationSceneManifest` (`NveIosSceneDelegate`) and `hosts/ios-shell/main.mm` creates the `UIWindow` via `initWithWindowScene:` inside `UIWindowSceneDelegate`'s `scene:willConnectToSession:options:`.

### Windows 11 (`afd.sys`) + MSVC `19.51` + Cargo `1.100.0`

- **`afd.sys` `SO_RCVTIMEO` UDP datagram drops & `WSAECONNRESET` bounces**
  - **Observed**: On Windows 11 (`10.0.26200`), calling blocking `recv_from` on a `UdpSocket` with a short `SO_RCVTIMEO` (e.g., 5 ms) cancels pending `IOCTL_AFD_RECV_DATAGRAM` IRPs on each 15.625 ms timer tick, silently dropping incoming loopback datagrams (~75% test flake). Unreachable UDP replies also surface `WSAECONNRESET` (`ErrorKind::ConnectionReset`) on subsequent `recv_from` calls.
  - **Mitigation**: `crates/nve-interop/src/sync_transport/udp.rs` uses `set_nonblocking(true)` with a short sleep on `WouldBlock` and ignores `ErrorKind::ConnectionReset` on `recv_from`.
- **Cargo `1.100.0` per-unit `build-dir` layout + Windows 32 KiB `CreateProcessW` limit (`OS error 206`)**
  - **Observed**: Cargo `1.100.0` places `.rlib`s under `target/<profile>/build/<pkg>/<hash>/out/` instead of flat `target/<profile>/deps/`. Passing every `-L dependency=...` directory on the `rustc` command line exceeds Windows' 32,767-char `CreateProcessW` limit (`ERROR_FILENAME_EXCED_RANGE`).
  - **Mitigation**: `crates/nve-codegen/tests/hybrid_codegen_tests.rs` scans both layouts and passes dependency flags via a `rustc @response_file`.
- **MSVC `link.exe` `LNK2005` duplicate `nve_get_interface` under workspace feature unification**
  - **Observed**: In `cargo test --workspace`, Cargo unifies `default = ["cdylib-export"]` across `examples/counter` and `examples/studio-workspace`. When `nve-web-shell` links both `rlib`s, MSVC `link.exe` rejects duplicate `nve_get_interface` definitions if the export shares the root-module CGU with normal library functions.
  - **Mitigation**: Wrap `export_nve_app!` inside a private `mod cdylib_export` so `rustc` places `nve_get_interface` in its own CGU (`cdylib` DLLs still export it cleanly while multi-app `rlib` test binaries avoid pulling duplicate symbols).
- **MSVC `mspdbsrv.exe` `C1090` RPC failure on concurrent Ninja `/Zi /FS` builds**
  - **Observed**: Running two independent Ninja MSVC builds concurrently in the same session can fail with `C1090` (`0x0000071A` / `0x000006BA`) when one build exits while another writes PDBs.
  - **Mitigation**: Serialize MSVC Ninja builds or use `/Z7` / `Release` without shared PDBs.
- **Windows `core.autocrlf = true` vs LF-only generated ABI drift checks**
  - **Observed**: Checking out generated `.h`/`.dart`/`.java`/`.ts` ABI bindings with CRLF on Windows trips byte-for-byte drift checks against LF generator output.
  - **Mitigation**: `crates/nve-codegen/tests/{codegen_tests,hybrid_codegen_tests}.rs` and `crates/nve-cli/src/codegen.rs` normalize `\r\n` to `\n` before comparison.
