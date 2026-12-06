//! Permanent `[INV:no-text-input-in-core-or-backends]` mechanical guard (Slice M6-2b-6).
//!
//! Now that all 13 backends and 5 static host runtimes have evicted `TextInput`, `InputKind`,
//! `InputMode`, `AutofillHint`, `TextInputEvent`, `SceneFact::ValueGeneration`,
//! `NodeKind::TextInput`, and `host-cxx/controlled_text.hpp` into `packages/modules/text-input/*`,
//! this guard enforces zero tolerance for NV text-input symbols, definitions, or table keys in
//! production source under `packages/core/**` and `packages/backends/**` across every language.
//!
//! Legitimate non-NV-text-input identifiers (WAI-ARIA `AriaRole::TextBox` / `SearchBox`,
//! `ScrollInputKind`, `InputKinds`, Android `softInputMode`, and keyboard-capture
//! `Interaction::captures_text_keys`) remain allowed without false positives.

use crate::{RepoIndex, Violation};

use super::{run_eviction_check, scan_eviction_source, EvictionSpec};

const SPEC: EvictionSpec = EvictionSpec {
    inv_id: "no-text-input-in-core-or-backends",
    capability: "TextInput",
    owner_hint: "packages/modules/text-input/*",
    exact_idents: &[
        "TextInput",
        "InputKind",
        "InputMode",
        "AutofillHint",
        "TextInputEvent",
        "TextInputValue",
        "TextInputTable",
        "TextInputData",
        "TextInputSnapshot",
        "TextInputEventId",
        "TextInputEventBufExt",
        "TextInputInteraction",
        "ValueGeneration",
        "value_generation",
        "valueGeneration",
        "valueGenerationAt",
        "VALUE_GENERATION",
        "S_FACT_VALUE_GENERATION",
        "SCENE_FACT_VALUE_GENERATION_ID",
        "ControlledText",
        "controlled_text",
        "ControlledAnswer",
        "ControlledEdit",
        "NvControlledText",
        "NvControlledTextState",
        "NvTextInputEvent",
        "NvInputKind",
        "NvInputMode",
        "NvAutofillHint",
        "NvTextInputTables",
        "NvTextInputValues",
        "NvTextInputHints",
        "NvTextInputRow",
        "NV_TABLE_TEXT_INPUT",
        "TABLE_TEXT_INPUT",
        "nvTableTextInput",
        "nativeview_text_input",
        "text_input_event",
        "push_text_change",
        "pushTextChange",
        "push_composition",
        "pushComposition",
        "dispatch_controlled_edit",
        "input_hints",
    ],
    ident_prefixes: &[
        "NV_TABLE_TEXT_INPUT_",
        "NV_TEXT_INPUT_EVENT_",
        "TEXT_INPUT_EVENT_",
        "NV_INPUT_KIND_",
        "NV_INPUT_MODE_",
        "NV_AUTOFILL_HINT_",
        "SCENE_FACT_VALUE_GENERATION",
        "nv_text_input_",
    ],
    qualified_spells: &[
        "NodeKind::TextInput",
        "NodeKind.TextInput",
        "NodeKind.TEXT_INPUT",
        "Kind.INPUT",
        ".textChange(",
        "EventRingWriter textChange(",
        "fun textChange(",
        "void textChange(",
    ],
    string_keys: &[
        "\"nv.text_input\"",
        "'nv.text_input'",
        "\"value_generation\"",
        "'value_generation'",
        "nv/text_input/",
        "controlled_text.hpp",
        "text_input_hints.hpp",
        "nv_text_input_tables.generated.h",
    ],
    rust_item_names: &[
        "TextInput",
        "InputKind",
        "InputMode",
        "AutofillHint",
        "TextInputEvent",
        "TextInputValue",
        "ControlledText",
    ],
    rust_mod_names: &["text_input", "input_hints"],
    non_rust_type_names: &["TextInput", "ControlledText"],
    enum_variants: &[
        ("NodeKind", &["TextInput", "TEXT_INPUT"]),
        ("Kind", &["INPUT"]),
    ],
};

/// Enforces `[INV:no-text-input-in-core-or-backends]` over every tracked production source file
/// under `packages/core/` and `packages/backends/`.
pub fn check_no_text_input_in_core_or_backends(idx: &RepoIndex) -> Vec<Violation> {
    run_eviction_check(idx, &SPEC)
}

/// Scans one production source file (any language supported by `source_lexer`) for evicted NV
/// text-input symbols, table keys, or definitions.
pub fn scan_text_input_eviction_source(rel: &str, raw: &str, out: &mut Vec<Violation>) {
    scan_eviction_source(&SPEC, rel, raw, out);
}

#[cfg(test)]
mod tests {
    use super::scan_text_input_eviction_source;

    fn scan(rel: &str, src: &str) -> Vec<String> {
        let mut out = Vec::new();
        scan_text_input_eviction_source(rel, src, &mut out);
        out.into_iter().map(|v| v.reason).collect()
    }

    #[test]
    fn catches_text_input_definitions_symbols_keys_and_node_kinds() {
        for (rel, snippet) in [
            ("packages/core/tables/src/tables/text.rs", "pub struct TextInput { pub value: u32 }"),
            ("packages/core/tables/src/input_hints.rs", "pub enum InputKind { Text }"),
            ("packages/core/tables/src/input_hints.rs", "pub enum InputMode { Text }"),
            ("packages/core/tables/src/input_hints.rs", "pub enum AutofillHint { Email }"),
            ("packages/core/tables/src/lib.rs", "pub mod input_hints;"),
            ("packages/backends/skia/src/lib.rs", "mod text_input;"),
            (
                "packages/core/abi/src/runtime/scene_facts.rs",
                "pub enum SceneFact { ValueGeneration }",
            ),
            (
                "packages/core/abi/src/runtime/scene_facts.rs",
                "const K: &str = \"value_generation\";",
            ),
            (
                "packages/core/host-cxx/include/nv/host/scene_nodes.hpp",
                "enum class NodeKind { View, TextInput }; void f() { auto k = NodeKind::TextInput; }",
            ),
            (
                "packages/core/host-cxx/include/nv/host/scene_nodes.hpp",
                "#include <nv/host/controlled_text.hpp>",
            ),
            (
                "packages/core/host-cxx/include/nv/host/scene.hpp",
                "uint32_t g = value_generation();",
            ),
            (
                "packages/core/host-java/src/main/java/io/github/nativeview/host/SceneSemantics.java",
                "public enum Kind { CONTAINER, TEXT, INPUT }",
            ),
            (
                "packages/core/host-java/src/main/java/io/github/nativeview/host/Scene.java",
                "int g() { return valueGenerationAt(0); }",
            ),
            (
                "packages/core/host-ts/src/scene.ts",
                "const F = S_FACT_VALUE_GENERATION;",
            ),
            (
                "packages/core/host-dart/lib/src/scene.dart",
                "int f() => valueGeneration;",
            ),
            (
                "packages/backends/web/src/lib.rs",
                "const KEY: &str = \"nv.text_input\";",
            ),
            (
                "packages/backends/skia/src/lib.rs",
                "use nativeview_text_input::TextInputEvent;",
            ),
            (
                "packages/backends/skia-desktop/src/a11y.rs",
                "events.push_text_change(s, n, t, v);",
            ),
            (
                "packages/backends/gtk/src/a.cpp",
                "#include <nv/text_input/text_input_hints.hpp>",
            ),
            (
                "packages/backends/apple/NativeViewApple.mm",
                "NvControlledTextState *s = nil;",
            ),
            (
                "packages/core/host-swift/Sources/NativeViewHost/NvTables.swift",
                "let k = NvInputKind.email",
            ),
            (
                "packages/backends/compose/src/main/kotlin/io/github/nativeview/compose/A.kt",
                "val k = NvAbi.TABLE_TEXT_INPUT",
            ),
            (
                "packages/core/host-dart/lib/src/abi.dart",
                "const int k = nvTableTextInput;",
            ),
            (
                "packages/core/host-java/src/main/java/io/github/nativeview/host/A.java",
                "int e = NvAbi.TEXT_INPUT_EVENT_CHANGE;",
            ),
            (
                "packages/core/host-java/src/main/java/io/github/nativeview/host/EventRingWriter.java",
                "public EventRingWriter textChange(int id, long ts, String s) { return this; }",
            ),
            (
                "packages/backends/compose/src/main/kotlin/io/github/nativeview/compose/NvSurfaceController.kt",
                "ring.textChange(id, ts, value)",
            ),
            (
                "packages/core/host-java/src/main/java/io/github/nativeview/host/SceneSemantics.java",
                "class KindHolder { public enum Kind { CONTAINER, INPUT } }",
            ),
        ] {
            assert!(
                !scan(rel, snippet).is_empty(),
                "expected violation for {rel}: {snippet}"
            );
        }
    }

    #[test]
    fn allows_unrelated_input_and_aria_identifiers_and_comments() {
        let ok_cases = [
            (
                "packages/core/tables/src/tables/interaction.rs",
                "pub enum AriaRole { TextBox = 8, SearchBox = 9 }\n// TextInput lives in packages/modules/text-input",
            ),
            (
                "packages/core/layout/src/scene/scroll/physics.rs",
                "pub enum ScrollInputKind { Instant, DiscreteLines }",
            ),
            (
                "packages/core/engine/src/ext/input/mod.rs",
                "pub type InputKinds = EventSet<InteractionEvent>;",
            ),
            (
                "packages/backends/android/src/main/java/io/github/nativeview/android/NvWindowInsetsBridge.java",
                "static boolean detectOsAdjustsResize(int softInputMode) { return softInputMode != 0; }",
            ),
            (
                "packages/backends/web/src/events/replay.rs",
                "let _ = registry.push_submit_replay(store, state, sid, nid, ts, val, out);",
            ),
            (
                "packages/backends/compose/src/main/kotlin/io/github/nativeview/compose/A.kt",
                "val textChange = false\nfun onTextChange() {}\nval other = NvAbi.TABLE_INTERACTION\nclass KindHolder { int INPUT = 1; public enum Kind { CONTAINER, TEXT } }",
            ),
        ];
        for (rel, src) in ok_cases {
            let hits = scan(rel, src);
            assert!(hits.is_empty(), "false positive on {rel}: {hits:?}");
        }
    }
}
