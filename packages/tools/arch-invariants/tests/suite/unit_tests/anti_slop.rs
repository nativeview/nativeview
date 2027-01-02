//! Mutation tests of `[INV:module-foreign-leaf-thin]`, `[INV:ui-composes-primitives]` and
//! `[INV:no-duplicate-host-runtime]`: every bypass each guard must see through, and what it must
//! leave alone.

use std::collections::BTreeMap;

use nativeview_arch_invariants::guards::ui_primitives::{check_ui_composes_primitives_in, SourceFile, Widgets, PRIMITIVES_SRC_DIR, UI_COMPONENTS_DIR};
use nativeview_arch_invariants::host_runtimes::duplicates::{check_duplicate_host_runtime_in, decls::type_decls};
use nativeview_arch_invariants::placement::module_leaves::{
    check_module_foreign_leaf_ceilings, foreign_leaf_of, measure_module_foreign_leaves_in, unknown_leaf_extensions,
    MODULE_FOREIGN_LEAF_DEFAULT_CEILING, MODULE_FOREIGN_LEAF_SLACK,
};
use nativeview_arch_invariants::rust_modules::RustFileKinds;
use nativeview_arch_invariants::source_lexer::Lang;
use nativeview_arch_invariants::{SourceTree, Violation};

struct MemTree(BTreeMap<String, String>);

impl SourceTree for MemTree {
    fn read_text(&self, rel: &str) -> Option<String> {
        self.0.get(rel).cloned()
    }
    fn is_file(&self, rel: &str) -> bool {
        self.0.contains_key(rel)
    }
    fn files_under(&self, dir: &str) -> Vec<String> {
        self.0.keys().filter(|k| k.starts_with(dir)).cloned().collect()
    }
    fn dirs_in(&self, _dir: &str) -> Vec<String> {
        Vec::new()
    }
}

#[test]
fn every_module_directory_is_a_foreign_leaf() {
    for leaf in [
        "android", "android-fcm", "android-live", "apple", "compose", "cxx", "dart", "flutter", "gtk", "js", "linux", "qt",
        "shaders", "src", "swiftui", "ts", "watchos", "web", "windows", "invented-tomorrow",
    ] {
        assert_eq!(foreign_leaf_of(&format!("packages/modules/camera/{leaf}/deep/a.cpp")), Some(("camera", leaf)));
    }
    assert_eq!(foreign_leaf_of("packages/modules/camera/loose.cpp"), Some(("camera", ".")));
    for rel in [
        "packages/modules/camera/web/src/lib.rs",
        "packages/modules/camera/docs/a.ts",
        "packages/modules/camera/example/ios/App.swift",
        "packages/modules/camera/tests/a.cpp",
        "packages/modules/camera/cxx/third_party/vendor.c",
        "packages/modules/camera/apple/fixtures/sample.swift",
        "packages/modules/camera/Package.swift",
        "packages/modules/widgets/chrono-archive/Package.swift",
        "packages/backends/gtk/a.cpp",
    ] {
        assert_eq!(foreign_leaf_of(rel), None, "{rel}");
    }
}

#[test]
fn foreign_leaves_count_production_lines_of_every_language() {
    let java = "packages/modules/foo/android/src/main/java/io/github/nativeview/foo";
    let files: BTreeMap<String, String> = [
        ("packages/modules/foo/apple/Host.swift".to_string(), "// comment\nlet a = 1\nlet b = 2\n\n"),
        ("packages/modules/foo/apple/Host.generated.swift".to_string(), "let g = 1\n"),
        ("packages/modules/foo/apple/Tests/Host.swift".to_string(), "let t = 1\n"),
        (format!("{java}/generated/Abi.java"), "class Abi { int x; }\n"),
        (format!("{java}/Host.java"), "class Host {\n  int y;\n}\n"),
        ("packages/modules/foo/gtk/Host.cpp".to_string(), "int a;\n"),
        ("packages/modules/foo/shaders/glow.wesl".to_string(), "// note\nfn f() {}\n/* a\nb */\n"),
        ("packages/modules/foo/flutter/shaders/glow.frag".to_string(), "void main() {}\n"),
        ("packages/modules/foo/gtk/README.md".to_string(), "text\n"),
    ]
    .map(|(rel, text)| (rel, text.to_string()))
    .into();
    let paths: Vec<String> = files.keys().cloned().collect();
    let measured = measure_module_foreign_leaves_in(&MemTree(files), &RustFileKinds::default(), &paths);
    let got: Vec<(&str, usize)> = measured.iter().map(|((_, leaf), loc)| (leaf.as_str(), *loc)).collect();
    assert_eq!(got, [("android", 3), ("apple", 2), ("flutter", 1), ("gtk", 1), ("shaders", 1)]);
}

#[test]
fn an_unclassified_extension_in_a_leaf_fails() {
    let files = [
        "packages/modules/foo/apple/kernel.zig",
        "packages/modules/foo/apple/kernel.metal",
        "packages/modules/foo/apple/notes.md",
        "packages/modules/foo/apple/Tests/data.zig",
        "packages/modules/foo/tests/fixtures/data.tsv",
        "packages/modules/foo/example/data.zig",
    ]
    .map(String::from);
    let v = unknown_leaf_extensions(&RustFileKinds::default(), &files);
    assert_eq!(v.iter().map(|v| v.path.as_str()).collect::<Vec<_>>(), ["packages/modules/foo/apple/kernel.zig"]);
}

#[test]
fn foreign_leaf_ceilings_enforce_default_growth_slack_and_staleness() {
    let default = MODULE_FOREIGN_LEAF_DEFAULT_CEILING;
    let check = |alpha: usize, beta: usize, gamma: usize| {
        let measured = [("alpha", "apple", alpha), ("beta", "gtk", beta), ("gamma", "web", gamma)]
            .map(|(module, leaf, loc)| ((module.to_string(), leaf.to_string()), loc))
            .into();
        check_module_foreign_leaf_ceilings(&[("alpha", "apple", 400), ("beta", "gtk", 310)], &measured)
    };
    let one = |v: Vec<Violation>, what: &str| assert!(v.len() == 1 && v[0].reason.contains(what), "{what}: {v:#?}");
    assert!(check(400, 310, default).is_empty());
    assert!(check(400 - MODULE_FOREIGN_LEAF_SLACK, 310, 0).is_empty());
    one(check(400, 310, default + 1), "unlisted foreign module leaf");
    one(check(401, 310, 0), "grew past its ceiling");
    one(check(399 - MODULE_FOREIGN_LEAF_SLACK, 310, 0), "lower MODULE_FOREIGN_LEAF_LOC_CEILINGS");
    one(check(default, 310, 0), "stale row");
    one(check(400, 0, 0), "stale row");

    let table = |rows: &[(&'static str, &'static str, usize)]| {
        let measured = rows.iter().map(|&(m, l, loc)| ((m.to_string(), l.to_string()), loc.max(300))).collect();
        check_module_foreign_leaf_ceilings(rows, &measured)
    };
    one(table(&[("beta", "gtk", 300), ("alpha", "apple", 300)]), "must stay sorted");
    one(table(&[("alpha", "apple", 300), ("alpha", "apple", 300)]), "duplicate row");
    one(table(&[("alpha", "apple", default)]), "stale row");
}

fn primitives() -> Vec<SourceFile> {
    [
        ("lib.rs", "pub mod widgets;\npub use widgets::forms::combobox;\npub use widgets::rotary_dial::{use_rotary_dial, Knob};\n"),
        ("hover_intent.rs", "pub fn use_hover_intent() {}"),
        ("widgets/mod.rs", "pub mod accordion;\npub mod forms;"),
        ("widgets/accordion.rs", "pub fn Root() {}"),
        ("widgets/dialog.rs", "pub fn Root() {}"),
        ("widgets/menu/mod.rs", "mod sub;\npub fn Root() {}"),
        ("widgets/menu/sub.rs", "pub fn Sub() {}"),
        ("widgets/radio_group.rs", "pub fn Root() {}"),
        ("widgets/rotary_dial.rs", "pub fn use_rotary_dial() {}\npub fn Knob() {}"),
        ("widgets/sheet/mod.rs", "pub mod dock;\npub fn Root() {}"),
        ("widgets/sheet/dock.rs", "pub fn Dock() {}"),
        ("widgets/switch.rs", "pub fn Root() {}"),
        ("widgets/tooltip.rs", "pub fn Root() {}"),
        ("widgets/geometry.rs", "pub fn clamp() {}"),
        ("widgets/forms/mod.rs", "//! Group.\npub mod combobox;\npub mod dropzone;"),
        ("widgets/forms/combobox/mod.rs", "mod view;\npub use view::{Root, Item};"),
        ("widgets/forms/combobox/view.rs", "pub fn Root() {}\npub fn Item() {}"),
        ("widgets/forms/dropzone.rs", "pub fn Root() {}"),
        ("widgets/brand_new_group/mod.rs", "pub mod carousel;"),
        ("widgets/brand_new_group/carousel.rs", "pub fn Root() {}"),
    ]
    .map(|(rel, text)| (format!("{PRIMITIVES_SRC_DIR}/{rel}"), text.to_string()))
    .into()
}

/// `(file, widget)` of every bypass among `files`.
fn bypasses(files: &[(&str, &str)]) -> Vec<(String, String)> {
    let ui: Vec<SourceFile> = files.iter().map(|(rel, text)| (format!("{UI_COMPONENTS_DIR}/{rel}"), text.to_string())).collect();
    let report = check_ui_composes_primitives_in(&primitives(), &ui, &[], &[], &[]);
    report
        .violations
        .iter()
        .map(|v| {
            let widget = v.reason.split('`').nth(1).expect("the reason names the widget");
            (v.path.strip_prefix(&format!("{UI_COMPONENTS_DIR}/")).expect("ui path").to_string(), widget.to_string())
        })
        .collect()
}

#[track_caller]
fn assert_bypasses(files: &[(&str, &str)], expected: &[(&str, &str)]) {
    let got = bypasses(files);
    let got: Vec<(&str, &str)> = got.iter().map(|(rel, widget)| (rel.as_str(), widget.as_str())).collect();
    assert_eq!(got, expected, "{files:#?}");
}

#[test]
fn widgets_are_discovered_without_a_list_of_groups() {
    let widgets = Widgets::collect(&primitives());
    let names: Vec<&str> = widgets.names().iter().map(String::as_str).collect();
    assert_eq!(names, ["accordion", "carousel", "combobox", "dialog", "dropzone", "menu", "radio_group", "rotary_dial", "sheet", "switch", "tooltip"]);
    for (name, widget) in [
        ("Dialog", "dialog"), ("BottomSheet", "sheet"), ("bottom_sheet", "sheet"), ("NativeSwitch", "switch"), ("DropZone", "dropzone"),
        ("Combobox", "combobox"), ("ComboBox", "combobox"), ("DropdownMenu", "menu"), ("dropdown", "menu"), ("RadioGroup", "radio_group"),
        ("radio", "radio_group"), ("Disclosure", "accordion"),
    ] {
        assert_eq!(widgets.matching(name), Some(widget), "{name}");
    }
    for name in ["SheetDock", "Menubar", "DialogState", "Button", "Group", "Tooltips"] {
        assert_eq!(widgets.matching(name), None, "{name}");
    }
}

#[test]
fn only_a_real_production_use_of_the_widget_composes_it() {
    let composes = [
        "use nativeview_primitives::dialog;\npub fn Dialog() { dialog::Root(); }",
        "use nativeview_primitives::dialog as prim;\npub fn Dialog() { view! { <prim::Root/> } }",
        "use nativeview_primitives as\n  prim;\npub fn Dialog() { prim::dialog::Root(); }",
        "use nativeview_primitives::{self, tooltip};\npub fn Dialog() { nativeview_primitives::dialog::Root(); }",
        "use nativeview_primitives::{dialog::{Root as R}, tooltip};\npub fn Dialog() { R::builder(); }",
        "use nativeview_primitives::widgets::dialog::Root;\npub fn Dialog() { Root(); }",
        "pub fn Dialog() { nativeview_primitives::dialog::Root(); }",
        "pub use nativeview_primitives::dialog::DialogState;\npub fn Dialog(s: DialogState) {}",
    ];
    for source in composes {
        assert_bypasses(&[("overlays/dialog.rs", source)], &[]);
    }
    let bypassing = [
        "//! nativeview_primitives::dialog::Root\npub fn Dialog() { let s = \"nativeview_primitives::dialog::Root\"; }",
        "pub fn Dialog() {}\n#[cfg(test)]\nmod tests { use nativeview_primitives::dialog; fn t() { dialog::Root(); } }",
        "#[allow(unused_imports)]\nuse nativeview_primitives;\npub fn Dialog() {}",
        "#[allow(unused_imports)]\nuse nativeview_primitives::dialog;\npub fn Dialog() { let dialog = 1; }",
        "use nativeview_primitives::dialog::Root as _;\npub fn Dialog() {}",
        "pub use nativeview_primitives::dialog::Root;\npub fn Dialog() {}",
        "use nativeview_primitives::tooltip;\npub fn Dialog() { tooltip::Root(); }",
        "use nativeview_primitives::use_hover_intent;\npub fn Dialog() { use_hover_intent(); }",
        "use my_nativeview_primitives::dialog;\npub fn Dialog() { dialog::Root(); }",
        "use other::dialog;\npub fn Dialog() { dialog::Root(); x.nativeview_primitives::dialog; }",
    ];
    for source in bypassing {
        assert_bypasses(&[("overlays/dialog.rs", source)], &[("overlays/dialog.rs", "dialog")]);
    }
    // Items the crate root re-exports from a widget are that widget's.
    assert_bypasses(&[("inputs/dial.rs", "use nativeview_primitives::use_rotary_dial;\npub fn RotaryDial() { use_rotary_dial(); }")], &[]);
}

#[test]
fn components_match_by_exported_name_in_any_file() {
    let forms = "use nativeview_primitives::switch;\npub fn Switch() { switch::Root(); }\npub fn FancyDialog() {}\npub(crate) fn Tooltip() {}\nfn Combobox() {}";
    assert_bypasses(&[("inputs/forms.rs", forms)], &[("inputs/forms.rs", "dialog")]);
    // A component directory is one component; its `mod.rs` answers for all of it.
    let dir = |parts: &'static str| [("overlays/sheet/mod.rs", "mod parts;\npub fn Sheet() {}"), ("overlays/sheet/parts.rs", parts)];
    assert_bypasses(&dir("pub(super) fn body() { nativeview_primitives::sheet::Root(); }"), &[]);
    assert_bypasses(&dir("pub(super) fn body() {}"), &[("overlays/sheet/mod.rs", "sheet")]);
    // A category `mod.rs` does not borrow the uses of its siblings.
    let category = [("overlays/mod.rs", "pub fn Dialog() {}"), ("overlays/confirm.rs", "pub fn c() { nativeview_primitives::dialog::Root(); }")];
    assert_bypasses(&category, &[("overlays/mod.rs", "dialog")]);
}

#[test]
fn rendering_a_composing_component_composes_but_bypasses_do_not_vouch_for_each_other() {
    let bottom = ("overlays/bottom_sheet.rs", "use crate::overlays::Sheet;\npub fn BottomSheet() { Sheet::builder(); }");
    assert_bypasses(&[bottom, ("overlays/sheet.rs", "pub fn Sheet() { nativeview_primitives::sheet::Root(); }")], &[]);
    assert_bypasses(
        &[bottom, ("overlays/sheet.rs", "use crate::overlays::BottomSheet;\npub fn Sheet() { BottomSheet::builder(); }")],
        &[("overlays/bottom_sheet.rs", "sheet"), ("overlays/sheet.rs", "sheet")],
    );
    let unused = ("overlays/bottom_sheet.rs", "use crate::overlays::Sheet;\npub fn BottomSheet() {}");
    assert_bypasses(
        &[unused, ("overlays/sheet.rs", "pub fn Sheet() { nativeview_primitives::sheet::Root(); }")],
        &[("overlays/bottom_sheet.rs", "sheet")],
    );
}

#[test]
fn native_leaves_are_verified_not_exempt() {
    let leaf = "use nativeview_toggle::Toggle;\nuse nativeview_view::LeafNode;\npub fn NativeSwitch() { LeafNode::new(Toggle::KEY); }";
    assert_bypasses(&[("inputs/native/switch.rs", leaf)], &[]);
    let shared = "use nativeview_toggle::ToggleValue;\nuse crate::parts::build_native_toggle_leaf;\npub fn NativeSwitch() { build_native_toggle_leaf(ToggleValue::default()); }";
    assert_bypasses(&[("inputs/native/switch.rs", shared)], &[]);
    let expected = [("inputs/native/switch.rs", "switch")];
    for source in [
        "pub fn NativeSwitch() {}".to_string(),
        leaf.replace("nativeview_toggle", "nativeview_dialog"),
        leaf.replace("LeafNode", "Node"),
        leaf.replace("NativeSwitch", "Switch"),
        format!("{leaf}\npub fn FancySwitch() {{}}"),
    ] {
        assert_bypasses(&[("inputs/native/switch.rs", &source)], &expected);
    }
}

#[test]
fn ui_and_docs_allowlists_are_exact() {
    let ui = [(format!("{UI_COMPONENTS_DIR}/a.rs"), "pub fn Dialog() {}\npub fn Switch() { nativeview_primitives::switch::Root(); }".to_string())];
    let a = ui[0].0.as_str();
    let docs = ["d/one.rs".to_string(), "d/two.rs".to_string()];
    let check = |ui_rows: &[(&str, &str)], docs_rows: &[&str]| check_ui_composes_primitives_in(&primitives(), &ui, &docs, ui_rows, docs_rows).violations;
    assert!(check(&[(a, "dialog")], &["d/one.rs", "d/two.rs"]).is_empty());
    let one = |v: Vec<Violation>, what: &str| assert!(v.len() == 1 && v[0].reason.contains(what), "{what}: {v:#?}");
    one(check(&[(a, "dialog"), (a, "switch")], &["d/one.rs", "d/two.rs"]), "stale row");
    one(check(&[], &["d/one.rs", "d/two.rs"]), "hand-rolls the headless `dialog`");
    one(check(&[(a, "dialog")], &["d/one.rs"]), "shadow primitive");
    one(check(&[(a, "dialog")], &["d/one.rs", "d/three.rs", "d/two.rs"]), "stale row");
}

/// `owner.name` of every declaration, private ones in parentheses.
fn decls(lang: Lang, text: &str) -> Vec<String> {
    type_decls(lang, text)
        .into_iter()
        .map(|d| {
            let path = if d.owner.is_empty() { d.name } else { format!("{}.{}", d.owner, d.name) };
            if d.is_private { format!("({path})") } else { path }
        })
        .collect()
}

#[test]
fn type_declarations_of_every_language() {
    let swift = "
        @MainActor public final class SceneReader { enum State { case idle }; class func make() -> Int { struct Local {}; return 1 } }
        public distributed actor SurfaceHost {}
        private struct Hidden { struct Inner {} }
        public class `Transport` {}
        extension Foo.Bar: P where T == Int { struct BinReader {} }
        private(set) var x = 1
        struct AfterVar<T: P>: Q {}
        // class Commented {}
        ";
    assert_eq!(
        decls(Lang::Swift, swift),
        ["SceneReader", "SceneReader.State", "SurfaceHost", "(Hidden)", "(Hidden.Inner)", "Transport", "Foo.Bar.BinReader", "AfterVar"]
    );
    let java = "
        @pkg.Ann(value = 1) private class Hidden {}
        private @pkg.Ann static final class StillHidden {}
        public final class Runtime { static class Reader { void f() { class Local {} } } record P(int x) {} @interface Mark {} Object k = Foo.class; }
        ";
    assert_eq!(decls(Lang::Java, java), ["(Hidden)", "(StillHidden)", "Runtime", "Runtime.Reader", "Runtime.P", "Runtime.Mark"]);
    let kotlin = "
        @file:JvmName(\"X\")
        enum class BinTag { NULL }
        data class Point(val x: Int)
        fun local() { class Local }
        class `SceneReader` @Inject private constructor(a: Int) : Base(a) { class Nested; companion object { class InCompanion } }
        object Internal { val r = object : Runnable { override fun run() {} }; private class Reader }
        val anon = object : Runnable { override fun run() {} }
        ";
    assert_eq!(
        decls(Lang::Kotlin, kotlin),
        ["BinTag", "Point", "SceneReader", "SceneReader.Nested", "SceneReader.InCompanion", "Internal", "(Internal.Reader)"]
    );
    let dart = "sealed class Transport {}\nmixin class DirtyRect {}\nclass _Hidden {}\nextension type const BinMark(int x) {}\nextension type Id(int x) {}\nextension Ext on Foo {}\nmixin M on X {}\nclass A = B with C;";
    assert_eq!(decls(Lang::Dart, dart), ["Transport", "DirtyRect", "(_Hidden)", "BinMark", "Id", "M", "A"]);
    let cxx = "
        class Forward;
        struct Forward2 *make(struct Arg a) { struct Local {}; return 0; }
        namespace nv::host { template <class T> class SceneReader final : public Base<T> { struct Hidden {}; public: struct Open {}; private: enum class Mode : int { A }; }; }
        namespace { struct Anonymous {}; }
        extern \"C\" { typedef struct { int x; } Rect; typedef struct Tagged { int x; } Tagged; }
        enum class [[nodiscard]] NV_API Kind : unsigned { A };
        static struct Foo value = {1};
        ";
    assert_eq!(
        decls(Lang::Cpp, cxx),
        ["SceneReader", "(SceneReader.Hidden)", "SceneReader.Open", "(SceneReader.Mode)", "(Anonymous)", "Rect", "Tagged", "Kind"]
    );
    let objc = "@interface NvHost : NSObject\n@end\n@interface NvHost (Category)\n@end\n@protocol Later;\n@protocol NvSink <NSObject>\n@end\n@implementation NvHost\n- (void)f { }\n@end\n";
    assert_eq!(decls(Lang::Cpp, objc), ["NvHost", "NvSink"]);
    let ts = "export class SceneReader extends Base { m() { class Local {} } }\nexport default class {}\ninterface Sink<T> { a: { b: 1 } }\ntype Shape<T> = { a: T };\ntype Alias = SceneReader;\nconst enum Kind { A }\nfunction f() { class Local {} }";
    assert_eq!(decls(Lang::Script, ts), ["SceneReader", "Sink", "Shape", "Kind"]);
}

const HOST: &[(&str, &str)] = &[
    ("packages/core/host-cxx/include/nv/host/scene_reader.hpp", "namespace nv { class SceneReader {}; }"),
    ("packages/core/host-dart/lib/src/bin.dart", "class SceneReader {}\nextension type const BinMark(int x) {}\nclass _CoreOnly {}"),
    ("packages/core/host-java/src/main/java/HybridRuntime.java", "public final class HybridRuntime { public enum HybridStatus { OK } enum State { A } private static class CoreOnly {} }\nclass FontSettings {}"),
    ("packages/core/host-swift/Sources/SceneReader.swift", "public final class SceneReader {}\nprivate struct CoreOnly {}"),
    ("packages/core/host-ts/src/scene.ts", "export class SceneReader {}"),
];

fn duplicates_with(consumers: &[(&str, &str)], allowlist: &[(&str, &str)]) -> Vec<Violation> {
    let sources: Vec<(String, String)> = HOST.iter().chain(consumers).map(|(rel, text)| (rel.to_string(), text.to_string())).collect();
    check_duplicate_host_runtime_in(&sources, allowlist)
}

fn duplicates(rel: &str, text: &str) -> Vec<String> {
    duplicates_with(&[(rel, text)], &[]).into_iter().map(|v| v.snippet).collect()
}

#[test]
fn duplicate_host_types_are_found_behind_every_disguise() {
    let none: [&str; 0] = [];
    let swift = "packages/backends/watchos/Sources/A.swift";
    assert_eq!(duplicates(swift, "enum Runtime { public struct SceneReader {} }"), ["Runtime.SceneReader"]);
    assert_eq!(duplicates(swift, "extension Foo { private struct NvSceneReader {} }"), ["Foo.NvSceneReader"]);
    assert_eq!(duplicates(swift, "class `SceneReader` {}"), ["SceneReader"]);
    assert_eq!(duplicates(swift, "struct NvBinValueTag {}"), ["NvBinValueTag"], "a core abstraction the host runtime does not define itself");
    assert_eq!(duplicates(swift, "struct CoreOnly {}\ntypealias SceneReader = Host.SceneReader"), none);
    let kotlin = "packages/backends/compose/src/main/kotlin/A.kt";
    assert_eq!(duplicates(kotlin, "object Internal { class `NvFontSettings` }"), ["Internal.NvFontSettings"]);
    assert_eq!(duplicates(kotlin, "enum class HybridStatus { OK }"), ["HybridStatus"], "a nested type moved to the top level");
    assert_eq!(duplicates(kotlin, "class NvHybridRuntime2 { enum class State { A } class CoreOnly }"), none, "a nested `State` elsewhere is unrelated");
    assert_eq!(duplicates(kotlin, "class HybridRuntime { enum class State { A } }"), ["HybridRuntime", "HybridRuntime.State"]);
    assert_eq!(duplicates(kotlin, "sealed interface State { class A : State }"), none, "one word means nothing without its owner");
    assert_eq!(duplicates(kotlin, "class NvFontSettings(x: Int) : io.host.FontSettings(x) {}"), none, "a subclass uses the host type");
    let dart = "packages/packs/standard-flutter/lib/a.dart";
    assert_eq!(duplicates(dart, "final class _SceneReader {}\nextension type NvBinMark(int x) {}\nclass CoreOnly {}"), ["NvBinMark", "_SceneReader"]);
    assert_eq!(duplicates("packages/backends/qt/src/a.cpp", "namespace x { struct SceneReader {}; }\nclass SceneReader;"), ["SceneReader"]);
    assert_eq!(duplicates("hosts/qt-shell/main.cpp", "struct SceneReader : nv::host::SceneReader { int x; };"), none);
    assert_eq!(duplicates("packages/backends/apple/a.mm", "@interface NVSceneReader : NSObject\n@end"), ["NVSceneReader"]);
    assert_eq!(duplicates("hosts/web-kit/src/a.ts", "class NvSceneReader {}\nimport { SceneReader } from 'host';"), ["NvSceneReader"]);
    // Another language's type of that name, examples and vendored code are no copies.
    assert_eq!(duplicates("packages/backends/web/js/a.ts", "class FontSettings {}"), none);
    assert_eq!(duplicates("hosts/ios-shell/example/A.swift", "class SceneReader {}"), none);
    assert_eq!(duplicates("packages/modules/camera/apple/A.swift", "class SceneReader {}"), none);
}

#[test]
fn duplicate_host_type_allowlist_is_exact() {
    let rel = "packages/backends/watchos/Sources/A.swift";
    let consumer = [(rel, "struct SceneReader {}\nenum R { struct BinReader {} }")];
    assert!(duplicates_with(&consumer, &[(rel, "R.BinReader"), (rel, "SceneReader")]).is_empty());
    let one = |v: Vec<Violation>, what: &str| assert!(v.len() == 1 && v[0].reason.contains(what), "{what}: {v:#?}");
    one(duplicates_with(&consumer, &[(rel, "R.BinReader")]), "redeclares the host runtime's `SceneReader`");
    one(duplicates_with(&consumer, &[(rel, "R.BinReader"), (rel, "SceneReader"), (rel, "Transport")]), "stale row");
    one(duplicates_with(&consumer, &[(rel, "SceneReader"), (rel, "R.BinReader")]), "must stay sorted");
}
