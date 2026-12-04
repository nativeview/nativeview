# `nve-text-input` (`packages/modules/text-input`)

Standalone, zero-backend-dependency capability module owning the `nve.text_input` word table,
its event enum (`TextInputEvent`), semantic input hints (`InputKind`, `InputMode`, `AutofillHint`),
and cross-language host foundations:

- **Rust (`src/`)**: `TextInput` (`nve.text_input`, sparse,
  `publish | no_inline_context | inherits_typography`, priority 40, `events = TextInputEvent`,
  13-word row with `value_gen: u32`), `TextInputEvent`, `InputKind`, `InputMode`, and
  `AutofillHint` (`nve-store` + `nve-abi` only).
- **C++20 (`cxx/`, `nve::text_input_cxx`)**: header-only `controlled_text.hpp` (`ControlledText`,
  `ControlledAnswer`, `ControlledEdit`, `dispatch_controlled_edit`, explicit reset `value_gen` sync) and
  `text_input_hints.hpp` consuming generated `nve_text_input_tables.generated.h`.
- **SwiftPM (`Package.swift` + `apple/`, `NveTextInputApple`)**: `NveControlledTextState` and
  `NveTextInputHints` consuming generated `NveTextInputTables.generated.swift` and
  `NveTextInputValues.generated.swift`.
- **Android Gradle (`android/`, `dev.nve:nve-text-input-android`)**: `NveTextInputHints` consuming
  generated `NveTextInputTables` and `NveTextInputValues`.
- **Pure Dart (`dart/`, `nve_text_input_dart`)**: generated `TextInputTable` / `NveInputKind` /
  `NveInputMode` / `NveAutofillHint` plus pure-Dart controlled-text and input-hint helpers (VM +
  `dart2js`).

Regenerate cross-language mirrors with:

```bash
cargo run --locked -p nve-cli -- codegen abi
```
