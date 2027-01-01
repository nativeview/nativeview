//! Integration tests for the `/download` Companion Shell page and `DocsWorkbench` handoff
//! inside `examples/nativeview-docs-site`.
#![cfg(test)]

use nativeview_docs::DocsViewport;
use nativeview_docs_site::render_nv_docs_ssr;

mod support;
use support::InteractiveHarness;

#[test]
fn download_page_renders_all_five_companion_platforms_and_cli_instructions() {
    let ssr = render_nv_docs_ssr("/download", "", DocsViewport::desktop_default())
        .expect("download page SSR");
    for needle in [
        "Download Native View Companion",
        "macOS",
        ".dmg",
        "iOS",
        "TestFlight",
        "Android",
        ".apk",
        "Windows",
        ".msix",
        "Linux",
        ".AppImage",
        "https://github.com/nativeview/nativeview/releases",
        "cargo nv dev --companion",
        "SignPath.io",
        "SignPath Foundation",
        "https://signpath.io",
        "https://signpath.org",
    ] {
        assert!(
            ssr.html.contains(needle),
            "expected /download SSR HTML to contain `{needle}`"
        );
    }

    let mut h = InteractiveHarness::mount("/download");
    assert!(h.maybe_find("download-page").is_some());
    for platform in ["macos", "ios", "android", "windows", "linux"] {
        assert!(
            h.maybe_find(&format!("download-card-{platform}")).is_some(),
            "missing platform card for {platform}"
        );
        assert!(
            h.maybe_find(&format!("download-link-{platform}")).is_some(),
            "missing release link for {platform}"
        );
    }

    // Interactive links and copy rows must be keyboard-focusable (`Interaction::focusable`).
    use nativeview_tables::tables::Interaction;
    for focusable_id in [
        "download-all-releases",
        "download-pairing-guide",
        "download-link-macos",
        "download-cmd-default",
    ] {
        let node = h.find(focusable_id);
        assert!(
            h.surface
                .store()
                .try_row::<Interaction>(node)
                .is_some_and(|i| i.focusable()),
            "expected `{focusable_id}` to be keyboard-focusable"
        );
    }

    // Copy action on `cargo nv dev --companion` updates button label to `Copied`.
    assert!(h.text_of("download-cmd-default").contains("Copy"));
    h.press("download-cmd-default");
    assert!(h.text_of("download-cmd-default").contains("Copied"));
}

#[test]
fn docs_workbench_on_docs_site_navigates_to_download_and_emits_nv_open_link() {
    use nativeview_linking::Link as LinkTable;

    let mut h = InteractiveHarness::mount("/docs/modules/camera");
    h.press("docs-workbench-toggle");

    let open_id = h.find("docs-workbench-open-companion");
    let open_href = h
        .surface
        .store()
        .try_row::<LinkTable>(open_id)
        .expect("nv://open link row")
        .href();
    assert_eq!(
        open_href,
        "nv://open?url=https%3A%2F%2Fnativeview.org%2Fdocs%2Fmodules%2Fcamera"
    );

    assert!(
        h.maybe_find("docs-workbench-handoff-toggle").is_some(),
        "expected DeviceHandoffQr inside DocsWorkbench"
    );

    h.press("docs-workbench-download-companion");
    assert!(
        h.maybe_find("download-page").is_some(),
        "pressing Get Companion App in DocsWorkbench must navigate to /download"
    );
}
