use std::collections::BTreeMap;

use super::{manifest_includes, module_of, scan_namespaced_includes, source_includes};

/// Repository files every case shares: module headers in and out of `include/` namespaces.
const REPO: &[(&str, &str)] = &[
    ("packages/modules/linking/linux/NvLinkingLinux.hpp", ""),
    ("packages/modules/linking/linux/include/nv/linking/linux/host.hpp", ""),
    ("packages/modules/linking/linux/core.h", ""),
    ("packages/modules/linking/cxx/include/nv/linking/validate.hpp", ""),
    ("packages/modules/clipboard/windows/NvClipboardWin.hpp", ""),
    ("packages/modules/clipboard/apple/NativeViewClipboardApple.h", ""),
    ("packages/backends/qt/NvQtHost.hpp", ""),
    ("packages/backends/qt/internal.hpp", ""),
    ("packages/core/host-cxx/tests/support/nv/host/testing/recorder.hpp", ""),
    ("hosts/qt-shell/NvQtDirectModules.hpp", ""),
];

/// `(path, line, target)` of every violation in `file` (`path`, `text`) over [`REPO`].
fn scan(path: &str, text: &str) -> Vec<(String, usize, String)> {
    let mut files: BTreeMap<&str, &str> = REPO.iter().copied().collect();
    files.insert(path, text);
    let paths: Vec<&str> = files.keys().copied().collect();
    scan_namespaced_includes(&paths, |rel| files.get(rel).map(|t| (*t).to_owned()))
        .into_iter()
        .map(|v| (v.path, v.line, v.snippet))
        .collect()
}

fn lines(path: &str, text: &str) -> Vec<usize> {
    scan(path, text).into_iter().map(|(_, line, _)| line).collect()
}

#[test]
fn namespaced_includes_below_include_dirs_pass() {
    let text = "#include <nv/linking/linux/host.hpp>\n#include \"nv/linking/validate.hpp\"\n#import <nv/linking/linux/host.hpp>\n";
    assert_eq!(lines("hosts/gtk-shell/main.cpp", text), Vec::<usize>::new());
}

#[test]
fn module_root_and_platform_dir_searches_are_flagged() {
    let text = "\
#include <windows/NvClipboardWin.hpp>
#include <linux/NvLinkingLinux.hpp>
#import \"apple/NativeViewClipboardApple.h\"
#include \"NvQtHost.hpp\"
#include <linux/core.h>
";
    assert_eq!(lines("cxx/os-modules/c_api.cpp", text), [1, 2, 3, 4, 5]);
}

#[test]
fn nv_prefix_outside_an_include_dir_is_flagged() {
    // `tests/support/nv/…` is reachable as `nv/…` only because `tests/support` is on the path.
    let text = "#include <nv/host/testing/recorder.hpp>\n";
    assert_eq!(lines("hosts/qt-shell/tests/basic.cpp", text), [1]);
}

#[test]
fn same_module_relative_includes_pass() {
    // Sibling, parent directory, and climbing out of `include/` within one module.
    let sibling = "#include \"core.h\"\n#include \"NvLinkingLinux.hpp\"\n";
    assert_eq!(lines("packages/modules/linking/linux/NvLinkingLinux.cpp", sibling), Vec::<usize>::new());
    let parent = "#include \"../NvQtDirectModules.hpp\"\n";
    assert_eq!(lines("hosts/qt-shell/tests/window_manager.cpp", parent), Vec::<usize>::new());
    let up = "#include \"../cxx/include/nv/linking/validate.hpp\"\n";
    assert_eq!(lines("packages/modules/linking/linux/core.c", up), Vec::<usize>::new());
}

#[test]
fn relative_includes_into_another_module_are_flagged() {
    let text = "#include \"../../../backends/qt/NvQtHost.hpp\"\n#include \"../../clipboard/windows/NvClipboardWin.hpp\"\n";
    assert_eq!(lines("packages/modules/linking/qt/file_open.cpp", text), [1, 2]);
}

#[test]
fn angle_includes_of_siblings_are_flagged() {
    // `<…>` never searches the includer's directory: it only works through an include dir.
    assert_eq!(lines("packages/backends/qt/NvQtHost.cpp", "#include <internal.hpp>\n"), [1]);
    assert_eq!(lines("packages/backends/qt/NvQtHost.cpp", "#include \"internal.hpp\"\n"), Vec::<usize>::new());
}

#[test]
fn system_generated_and_template_targets_are_ignored() {
    let text = "\
#include <vector>
#include <windows.h>
#include <linux/input.h>
#import <Foundation/Foundation.h>
#include <nv/generated/nv_abi.generated.h>
#include \"../../../../core/host-cxx/include/nv/generated/nv_abi.generated.h\"
#include \"nv/{{snake}}/linux/core.h\"
#include \"Nv{{pascal}}Linux.hpp\"
";
    assert_eq!(lines("packages/modules/linking/apple/Sources/LinkingHybridAbi/abi.c", text), Vec::<usize>::new());
}

#[test]
fn has_include_probes_and_templates_are_scanned() {
    let probe = "#if defined(__cplusplus) && __has_include(\"NvQtHost.hpp\")\n#endif\n";
    assert_eq!(lines("packages/modules/canvas/qt/paint.cpp", probe), [1]);
    assert_eq!(lines("packages/tools/scaffold/templates/qt/host.cpp.tmpl", "#include <NvQtHost.hpp>\n"), [1]);
}

#[test]
fn non_sources_are_not_scanned() {
    assert_eq!(lines("docs/guide.md", "#include <linux/NvLinkingLinux.hpp>\n"), Vec::<usize>::new());
    assert_eq!(lines("packages/modules/linking/README.md", "#include \"NvQtHost.hpp\"\n"), Vec::<usize>::new());
}

#[test]
fn manifest_catalog_includes_must_be_namespaced() {
    let toml = "\
[package.metadata.nativeview.direct_host.linux]
include = \"<linux/NvLinkingLinux.hpp>\"
[package.metadata.nativeview.component.windows]
header = \"\\\"NvClipboardWin.hpp\\\"\"
[package.metadata.nativeview.component.qt]
header = \"<nv/linking/linux/host.hpp>\"
include = [\"Cargo.toml\", \"src/**\"]
header = \"<vector>\"
";
    assert_eq!(lines("packages/modules/linking/Cargo.toml", toml), [2, 4]);
}

#[test]
fn directive_parsing() {
    let incs = source_includes("  #  include   <a/b.h> // c\n#import \"x.h\"\n#include_next <y.h>\n#define include <z.h>\n");
    let got: Vec<_> = incs.iter().map(|i| (i.line, i.target.as_str(), i.quoted)).collect();
    assert_eq!(got, [(1, "a/b.h", false), (2, "x.h", true)]);
    let toml = manifest_includes("header = \"\\\"a.h\\\"\"\ninclude = \"<nv/b.h>\"\nname = \"<c.h>\"\n");
    let got: Vec<_> = toml.iter().map(|i| (i.line, i.target.as_str(), i.quoted)).collect();
    assert_eq!(got, [(1, "a.h", true), (2, "nv/b.h", false)]);
}

#[test]
fn modules() {
    assert_eq!(module_of("packages/modules/linking/linux/core.c"), "packages/modules/linking");
    assert_eq!(module_of("hosts/qt-shell/tests/basic.cpp"), "hosts/qt-shell");
    assert_eq!(module_of("examples/demo/src/a.c"), "examples/demo");
    assert_eq!(module_of("cxx/os-modules/c_api.cpp"), "cxx");
    assert_eq!(module_of("packages/modules"), "packages/modules");
}
