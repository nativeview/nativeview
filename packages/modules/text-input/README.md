# `nve-text-input` (`packages/modules/text-input`)

Standalone, zero-backend-dependency capability module owning the `nve.text_input` word table,
its event enum (`TextInputEvent`), semantic input hints (`InputKind`, `InputMode`, `AutofillHint`),
and cross-language host foundations:

- **Rust (`src/`)**: `TextInput` (`nve.text_input`, sparse, `publish | no_inline_context`, priority 40,
  `events = TextInputEvent`, exact 12-word transitional schema-hash parity with core
  `nve_tables::tables::TextInput` until M6-2b-6 deletes core `TextInput` and `SceneFact::ValueGeneration`
  atomically), `TextInputEvent`, `InputKind`, `InputMode`, and `AutofillHint` (`nve-store` + `nve-abi` only).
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

## Transitional Qualification (`M6-2b-2..5`)

Because `shared_value_sets = ["InputKind", "InputMode", "AutofillHint"]` emits `NveInputKind`,
`NveInputMode`, and `NveAutofillHint` in `nve-text-input` while core `NveTables` still retains
transitional copies until `M6-2b-6` evicts `nve_tables::tables::TextInput`, downstream leaves that
import both core host bindings and `nve-text-input` should qualify or hide the duplicates:

- **Swift**: qualify module types when importing both `NveHost` and `NveTextInputApple` — e.g.
  `NveTextInputApple.NveInputKind`, `NveTextInputApple.NveInputMode`, and
  `NveTextInputApple.NveAutofillHint`.
- **Dart**: import core with `hide NveInputKind, NveInputMode, NveAutofillHint` (or import
  `package:nve_text_input_dart/nve_text_input_dart.dart` with an `as` prefix) so `NveInputKind`,
  `NveInputMode`, and `NveAutofillHint` resolve unambiguously until `M6-2b-6` drops the core copies.

Regenerate cross-language mirrors with:

```bash
cargo run --locked -p nve-cli -- codegen abi
```
