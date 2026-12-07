//! Live headless-Chrome `wasm-bindgen-test` verifying `packages/modules/video/example`:
//! 1. `install_video_web` (`VideoWebSystem`) mounts a real `<video playsinline controls>` element
//!    with live `object-fit` (`contain` / `cover` / `fill`) and `controls` updates.
//! 2. `WebVideo` Direct-FFI (`0x001C`) creates a session and delivers `state(s=1, ...)` push
//!    events via `WebHostDrainGuard` without manual `handle.flush()`, then exercises `seek_ms`,
//!    volume/mute/loop/playbackRate/pause, blocked URIs (`javascript:`, `data:`), and invalid
//!    playback rates (`0.0`, `-1.0`) -> exact `InvalidArg`.
//! 3. Closing a session while an invalid `initial_src` is selected clears stale `<video src>`.
//! 4. Dropping `WebVideoShowcaseHandle` with a live session open triggers `onSurfaceTeardown`
//!    and allows a fresh mount in the same container cleanly.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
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

fn click_video_raw(document: &web_sys::Document, test_id: &str) {
    let el: web_sys::HtmlElement = query_video_el(document, test_id)
        .dyn_into()
        .expect("HtmlElement");
    el.click();
}

fn press_video_id(
    document: &web_sys::Document,
    handle: &nativeview_video_showcase::web_mount::WebVideoShowcaseHandle,
    test_id: &str,
) {
    click_video_raw(document, test_id);
    handle.flush();
}

async fn yield_video_turn() {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let win = web_sys::window().expect("window");
        let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 40);
    });
    let _ = JsFuture::from(promise).await;
}

#[wasm_bindgen_test]
async fn browser_video_dom_controls_fit_direct_ffi_snapshot_and_raii_unmount() {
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

    // 3. Create session WITHOUT manual `handle.flush()` -> WebHostDrainGuard drains real
    //    `state(s=1, ...)` push events after a browser turn!
    click_video_raw(&document, "btn-create-session");
    yield_video_turn().await;
    let video_dom: web_sys::HtmlVideoElement = query_video_el(&document, "video-player-surface")
        .dyn_into()
        .expect("HtmlVideoElement");
    assert_eq!(
        video_dom.get_attribute("data-nv-video-session").as_deref(),
        Some("1")
    );
    let events_text = query_video_el(&document, "video-events-readout")
        .text_content()
        .unwrap_or_default();
    assert!(
        events_text.contains("state(s=1,"),
        "expected WebHostDrainGuard to drain state(s=1, ...) push event before flush(), got: {events_text}"
    );

    // 4. Exercise seek_ms (15s), volume, mute, loop, playbackRate, pause, and refresh snapshot.
    press_video_id(&document, &handle, "btn-seek-15s");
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

    // 5. Blocked URIs (`javascript:`, `data:`), failed create_session preserving session #1,
    //    and invalid playback rates (`0.0`, `-1.0`) -> exact InvalidArg.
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
    press_video_id(&document, &handle, "btn-create-session");
    assert_eq!(
        query_video_el(&document, "badge-session")
            .text_content()
            .as_deref(),
        Some("Session: #1"),
        "failed create_session must leave active session #1 intact"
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

    // 6. Close session while invalid preset-data is selected -> clears session attr & stale src.
    press_video_id(&document, &handle, "btn-close-session");
    let video_el = query_video_el(&document, "video-player-surface");
    assert_eq!(video_el.get_attribute("data-nv-video-session"), None);
    assert_eq!(
        video_el.get_attribute("src"),
        None,
        "closing session with invalid initial_src must clear stale video src"
    );

    // 7. Live-session teardown on unmount: open a live session, drop handle WITHOUT close_session,
    //    verify DOM unmount, then mount a fresh handle and verify clean session binding.
    press_video_id(&document, &handle, "preset-mp4");
    press_video_id(&document, &handle, "btn-create-session");
    assert!(
        query_video_el(&document, "video-player-surface")
            .get_attribute("data-nv-video-session")
            .is_some()
    );
    drop(handle);
    assert_eq!(guard.mount.child_element_count(), 0);

    let handle2 =
        nativeview_video_showcase::web_mount::mount_video_showcase("video-wasm-test-root")
            .expect("remount video showcase after live-session teardown");
    handle2.flush();
    press_video_id(&document, &handle2, "btn-create-session");
    assert!(
        query_video_el(&document, "video-player-surface")
            .get_attribute("data-nv-video-session")
            .is_some(),
        "remounted showcase must cleanly bind a new live Video session"
    );
    drop(handle2);
    assert_eq!(guard.mount.child_element_count(), 0);
}
