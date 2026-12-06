# `nativeview-text-input` (`packages/modules/text-input`)

Standalone, zero-backend-dependency capability module owning the `nv.text_input` word table,
its event enum (`TextInputEvent`), semantic input hints (`InputKind`, `InputMode`, `AutofillHint`),
and cross-language host foundations:

- **Rust (`src/`)**: `TextInput` (`nv.text_input`, sparse,
  `publish | no_inline_context | inherits_typography`, priority 40, `events = TextInputEvent`,
  13-word row with `value_gen: u32`), `TextInputEvent`, `InputKind`, `InputMode`, and
  `AutofillHint` (`nativeview-store` + `nativeview-abi` only).
- **C++20 (`cxx/`, `nv::text_input_cxx`)**: header-only `controlled_text.hpp` (`ControlledText`,
  `ControlledAnswer`, `ControlledEdit`, `dispatch_controlled_edit`, explicit reset `value_gen` sync) and
  `nv/text_input/hints.hpp` consuming generated `nv_text_input_tables.generated.h`.
- **SwiftPM (`Package.swift` + `apple/`, `NativeViewTextInputApple`)**: `NvControlledTextState` and
  `NvTextInputHints` consuming generated `NvTextInputTables.generated.swift` and
  `NvTextInputValues.generated.swift`.
- **Android Gradle (`android/`, `io.github.nativeview:nativeview-text-input-android`)**: `NvTextInputHints` consuming
  generated `NvTextInputTables` and `NvTextInputValues`.
- **Pure Dart (`dart/`, `nativeview_text_input_dart`)**: generated `TextInputTable` / `NvInputKind` /
  `NvInputMode` / `NvAutofillHint` plus pure-Dart controlled-text and input-hint helpers (VM +
  `dart2js`).

Regenerate cross-language mirrors with:

```bash
cargo run --locked -p nativeview-cli -- codegen abi
```
