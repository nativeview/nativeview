//! Live headless-Chrome `wasm-bindgen-test` verifying `packages/modules/video/example`:
//! 1. `install_video_web` (`VideoWebSystem`) mounts a real `<video playsinline controls>` element
//!    with live `object-fit` (`contain` / `cover` / `fill`) and `controls` updates.
//! 2. `WebVideo` Direct-FFI (`0x001C`) creates a session, binds `data-nv-video-session`, applies
//!    volume/mute/loop/playbackRate/pause/seek, surfaces exact `InvalidArg` on blocked URIs
//!    (`javascript:`, `data:`) and invalid playback rates (`0.0`, `-1.0`), and reads live
//!    48-byte POD `playback_state` snapshots.
//! 3. Dropping `WebVideoShowcaseHandle` cleanly unmounts the showcase DOM (RAII guard).

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

struct VideoBrowserGuard {
    mount: web_sys::Element,
}

impl VideoBrowserGuard {
    fn new(document: &web_sys::Document, id: &str) -> Self {
        let body = document.body().expect("body");
        let mount = document.create_element("div").expect("create mount div");
        mount.set_id(id);
        body.append_child(&mount).expect("append mount div");
        Self { mount }
    }
}

impl Drop for VideoBrowserGuard {
    fn drop(&mut self) {
        self.mount.remove();
    }
}

fn query_video_el(document: &web_sys::Document, test_id: &str) -> web_sys::Element {
    document
        .query_selector(&format!("[data-testid=\"{test_id}\"]"))
        .expect("query_selector")
        .expect("element with data-testid must exist")
}

fn press_video_id(
    document: &web_sys::Document,
    handle: &nativeview_video_showcase::web_mount::WebVideoShowcaseHandle,
    test_id: &str,
) {
    let el: web_sys::HtmlElement = query_video_el(document, test_id)
        .dyn_into()
        .expect("HtmlElement");
    el.click();
    handle.flush();
}

#[wasm_bindgen_test]
fn browser_video_dom_controls_fit_direct_ffi_snapshot_and_raii_unmount() {
    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let guard = VideoBrowserGuard::new(&document, "video-wasm-test-root");

    let handle =
        nativeview_video_showcase::web_mount::mount_video_showcase("video-wasm-test-root")
            .expect("mount_video_showcase");
    handle.flush();

    // 1. Live DOM node is a `<video playsinline controls>` with `object-fit:contain`.
    let video_el = query_video_el(&document, "video-player-surface");
    assert!(video_el.tag_name().eq_ignore_ascii_case("video"));
    assert!(video_el.has_attribute("playsinline"));
    assert!(video_el.has_attribute("controls"));
    assert!(
        video_el
            .get_attribute("style")
            .unwrap_or_default()
            .contains("object-fit:contain")
    );
    assert!(
        query_video_el(&document, "video-capabilities-readout")
            .text_content()
            .unwrap_or_default()
            .contains("supported=true")
    );

    // 2. Live table mutations update DOM `object-fit` and `controls` attribute.
    press_video_id(&document, &handle, "fit-cover");
    press_video_id(&document, &handle, "btn-toggle-controls");
    let video_el = query_video_el(&document, "video-player-surface");
    assert!(
        video_el
            .get_attribute("style")
            .unwrap_or_default()
            .contains("object-fit:cover")
    );
    assert!(!video_el.has_attribute("controls"));

    // 3. Create session -> binds `data-nv-video-session="1"` and updates real HTMLVideoElement props.
    press_video_id(&document, &handle, "btn-create-session");
    let video_dom: web_sys::HtmlVideoElement = query_video_el(&document, "video-player-surface")
        .dyn_into()
        .expect("HtmlVideoElement");
    assert_eq!(
        video_dom.get_attribute("data-nv-video-session").as_deref(),
        Some("1")
    );

    press_video_id(&document, &handle, "btn-volume-half");
    press_video_id(&document, &handle, "btn-toggle-muted");
    press_video_id(&document, &handle, "btn-toggle-looping");
    press_video_id(&document, &handle, "btn-rate-150");
    press_video_id(&document, &handle, "btn-pause");
    press_video_id(&document, &handle, "btn-refresh-state");

    assert!((video_dom.volume() - 0.5).abs() < 1e-6);
    assert!(!video_dom.muted());
    assert!(video_dom.loop_());
    assert!((video_dom.playback_rate() - 1.5).abs() < 1e-6);

    let snap_text = query_video_el(&document, "video-snapshot-readout")
        .text_content()
        .unwrap_or_default();
    assert!(snap_text.contains("Paused"), "{snap_text}");
    assert!(snap_text.contains("vol=0.50"), "{snap_text}");
    assert!(snap_text.contains("rate=1.50x"), "{snap_text}");
    assert!(snap_text.contains("muted=false"), "{snap_text}");
    assert!(snap_text.contains("loop=true"), "{snap_text}");

    // 4. Blocked URIs (`javascript:`, `data:`) and invalid playback rates (`0.0`, `-1.0`) -> InvalidArg.
    press_video_id(&document, &handle, "preset-js");
    press_video_id(&document, &handle, "btn-set-source");
    assert_eq!(
        query_video_el(&document, "video-error-readout")
            .text_content()
            .as_deref(),
        Some("Error: InvalidArg")
    );

    press_video_id(&document, &handle, "preset-data");
    press_video_id(&document, &handle, "btn-set-source");
    assert_eq!(
        query_video_el(&document, "video-error-readout")
            .text_content()
            .as_deref(),
        Some("Error: InvalidArg")
    );

    press_video_id(&document, &handle, "btn-rate-zero");
    assert_eq!(
        query_video_el(&document, "video-error-readout")
            .text_content()
            .as_deref(),
        Some("Error: InvalidArg")
    );

    press_video_id(&document, &handle, "btn-rate-neg");
    assert_eq!(
        query_video_el(&document, "video-error-readout")
            .text_content()
            .as_deref(),
        Some("Error: InvalidArg")
    );

    // 5. Close session unbinds attribute and Drop removes all DOM nodes.
    press_video_id(&document, &handle, "btn-close-session");
    assert_eq!(
        query_video_el(&document, "video-player-surface").get_attribute("data-nv-video-session"),
        None
    );

    drop(handle);
    assert_eq!(guard.mount.child_element_count(), 0);
}
