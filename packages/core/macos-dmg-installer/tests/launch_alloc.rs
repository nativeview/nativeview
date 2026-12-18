//! The launch-path classification the installer runs before the first frame must not allocate.

use std::path::Path;

use nativeview_macos_dmg_installer::{is_app_translocated_path, is_in_applications_dir};

nativeview_test_support::install_counting_allocator!();

#[test]
fn launch_path_checks_do_not_allocate() {
    let home = Path::new("/Users/alice");
    let paths = [
        Path::new("/Applications/Demo.app"),
        Path::new("/Users/alice/Applications/Demo.app"),
        Path::new("/Volumes/Demo 1.0/Demo.app"),
        Path::new("/private/var/folders/xy/T/AppTranslocation/0A1B/d/Demo.app"),
    ];
    let (results, allocs) = nativeview_test_support::count_allocs(|| {
        paths.map(|p| (is_in_applications_dir(p, Some(home)), is_app_translocated_path(p)))
    });
    assert_eq!(allocs, 0);
    assert_eq!(results, [(true, false), (true, false), (false, false), (false, true)]);
}
