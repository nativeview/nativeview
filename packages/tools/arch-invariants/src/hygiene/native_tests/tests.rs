use super::*;

const REL: &str = "packages/modules/demo/cxx/tests/player.cpp";

fn registered(rel: &str, build_files: &[(&str, &str)]) -> bool {
    let files: Vec<_> = build_files.iter().map(|(file, text)| ((*file).to_owned(), (*text).to_owned())).collect();
    is_registered(rel, &files)
}

#[test]
fn a_file_nothing_names_is_not_registered() {
    let own = "packages/modules/demo/cxx/CMakeLists.txt";
    assert!(!registered(REL, &[]));
    assert!(!registered(REL, &[(own, "project(nv_demo_cxx)")]));
    // A longer word that contains the stem, and the same file name in another package.
    assert!(!registered(REL, &[(own, "add_executable(player_test tests/x.cpp)")]));
    assert!(!registered(REL, &[("packages/modules/other/cxx/CMakeLists.txt", "add_executable(t tests/player.cpp)")]));
    assert!(!registered(REL, &[("hosts/shell/CMakeLists.txt", "add_executable(t ${M}/other/cxx/tests/player.cpp)")]));
    // A sibling directory of the package may use the word for something else.
    assert!(!registered(REL, &[("packages/modules/demo/qt/CMakeLists.txt", "add_library(player)")]));
}

#[test]
fn a_path_a_foreach_list_or_another_project_registers_the_file() {
    let own = "packages/modules/demo/cxx/CMakeLists.txt";
    assert!(registered(REL, &[(own, "add_executable(t tests/player.cpp)")]));
    assert!(registered(REL, &[(own, "foreach(_suite codec player)")]));
    assert!(registered(REL, &[("packages/modules/demo/CMakeLists.txt", "SOURCES cxx/tests/player.cpp")]));
    assert!(registered(REL, &[("hosts/shell/CMakeLists.txt", "add_executable(t ${M}/demo/cxx/tests/player.cpp)")]));
    // The C project of a package builds the test of a platform directory next to it.
    let linux = "packages/modules/demo/linux/tests/copy.c";
    assert!(registered(linux, &[(own, "add_executable(t ${LINUX_DIR}/tests/copy.c)")]));
}

#[test]
fn client_tests_run_by_convention() {
    assert!(is_module_client_test("packages/modules/demo/cxx/tests/client.cpp"));
    assert!(is_module_client_test("packages/modules/demo/cxx/tests/client_errors.cpp"));
    assert!(!is_module_client_test("packages/modules/demo/cxx/tests/clients.cpp"));
    assert!(!is_module_client_test("packages/modules/demo/linux/tests/client.cpp"));
}

#[test]
fn only_a_definition_of_main_makes_a_test_program() {
    assert!(MAIN.is_match("}\nint main() {\n"));
    assert!(MAIN.is_match("int main(int argc, char** argv) {"));
    assert!(!MAIN.is_match("// int main() is in behavior.cpp"));
}
