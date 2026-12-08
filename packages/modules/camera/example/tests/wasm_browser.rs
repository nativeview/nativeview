//! Live headless-Chrome `wasm-bindgen-test` suite verifying `nativeview-example-camera-demo`,
//! `WebCamera`, and `CameraWebSystem` end-to-end against real browser `getUserMedia` fake media
//! streams (`--use-fake-ui-for-media-stream --use-fake-device-for-media-stream`):
//! - Live `start_camera_demo` mount, `<video>` preview node (`data-nv-camera="1"`), and browser
//!   `CameraCapabilities` hydration (`Camera: yes`, `Photo: yes`, `Video: yes`);
//! - Live async permission grant (`request_permission`) and camera session open (`open_session`)
//!   binding a real `MediaStream` onto `<video>.srcObject` via `CameraWebSystem` + `js/previews.js`;
//! - Live `CameraPreviewTable` mutations (`Fit`, `Mirror`, `Orientation`, `Sampling`) reflected
//!   immediately in DOM attributes and inline CSS;
//! - Live stream pause/resume, live still snapshot capture from the fake video stream, clean
//!   session stop, and `Drop` teardown.

#![cfg(all(target_arch = "wasm32", feature = "web"))]
#![allow(clippy::panic)]

use nativeview_camera_demo::web_mount::{WebCameraDemoHandle, start_camera_demo};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{Document, Element, HtmlElement, HtmlVideoElement};

wasm_bindgen_test_configure!(run_in_browser);

struct BrowserMountGuard {
    mount: Element,
}

impl BrowserMountGuard {
    fn new(document: &Document, id: &str) -> Self {
        let body = document.body().expect("document.body");
        let mount = document.create_element("div").expect("create mount div");
        mount.set_id(id);
        let html_mount: HtmlElement = mount.clone().dyn_into().expect("HtmlElement");
        let _ = html_mount.style().set_property("width", "960px");
        let _ = html_mount.style().set_property("height", "820px");
        body.append_child(&mount).expect("append mount div");
        Self { mount }
    }
}

impl Drop for BrowserMountGuard {
    fn drop(&mut self) {
        self.mount.remove();
    }
}

fn document() -> Document {
    web_sys::window()
        .expect("window")
        .document()
        .expect("document")
}

fn query_html(doc: &Document, test_id: &str) -> HtmlElement {
    let sel = format!("[data-testid=\"{test_id}\"]");
    doc.query_selector(&sel)
        .expect("query_selector")
        .unwrap_or_else(|| panic!("expected element [data-testid={test_id:?}]"))
        .dyn_into::<HtmlElement>()
        .expect("HtmlElement")
}

fn query_video(doc: &Document, test_id: &str) -> HtmlVideoElement {
    let sel = format!("[data-testid=\"{test_id}\"]");
    doc.query_selector(&sel)
        .expect("query_selector")
        .unwrap_or_else(|| panic!("expected video [data-testid={test_id:?}]"))
        .dyn_into::<HtmlVideoElement>()
        .expect("camera preview surface must render as an HtmlVideoElement")
}

async fn sleep_ms(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        let win = web_sys::window().expect("window");
        let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
    });
    let _ = JsFuture::from(promise).await;
}

async fn wait_until(
    handle: &WebCameraDemoHandle,
    max_attempts: usize,
    step_ms: i32,
    mut pred: impl FnMut() -> bool,
) -> bool {
    for _ in 0..max_attempts {
        handle.pump();
        if pred() {
            return true;
        }
        sleep_ms(step_ms).await;
    }
    handle.pump();
    pred()
}

#[wasm_bindgen_test]
async fn camera_demo_mounts_live_fake_stream_preview_controls_and_snapshot() {
    let doc = document();
    let guard = BrowserMountGuard::new(&doc, "nv-camera-browser-mount");
    let handle = start_camera_demo("nv-camera-browser-mount").expect("mount camera demo");
    handle.pump();

    assert_eq!(
        query_html(&doc, "cam-app-title").text_content().as_deref(),
        Some("NV Camera Studio")
    );
    let root_text = guard.mount.text_content().unwrap_or_default();
    assert!(
        root_text.contains("Camera: yes")
            && root_text.contains("Photo: yes")
            && root_text.contains("Video: yes"),
        "expected live browser capabilities badges, got: {root_text:?}"
    );

    let video = query_video(&doc, "cam-preview-surface");
    assert_eq!(video.get_attribute("data-nv-camera").as_deref(), Some("1"));
    assert_eq!(
        video.get_attribute("data-nv-camera-session").as_deref(),
        Some("0")
    );
    assert!(video.has_attribute("autoplay"));
    assert!(video.has_attribute("playsinline"));
    assert!(video.has_attribute("muted"));

    // 1. Live browser permission request (auto-granted via --use-fake-ui-for-media-stream).
    query_html(&doc, "cam-btn-request-perm").click();
    let granted = wait_until(&handle, 60, 50, || {
        query_html(&doc, "cam-permission-badge")
            .text_content()
            .unwrap_or_default()
            .contains("Granted")
    })
    .await;
    assert!(
        granted,
        "expected browser camera permission Granted, got badge={:?} status={:?}",
        query_html(&doc, "cam-permission-badge").text_content(),
        query_html(&doc, "cam-status-line").text_content(),
    );

    // 2. Start live camera session -> real MediaStream attached to <video>.srcObject.
    query_html(&doc, "cam-btn-start").click();
    let live = wait_until(&handle, 80, 50, || {
        let hud = query_html(&doc, "cam-hud-badge")
            .text_content()
            .unwrap_or_default();
        let sid = video
            .get_attribute("data-nv-camera-session")
            .unwrap_or_default();
        hud.starts_with("LIVE · #") && !sid.is_empty() && sid != "0" && video.src_object().is_some()
    })
    .await;
    assert!(
        live,
        "expected live camera session with MediaStream bound to <video>, hud={:?} session={:?} has_stream={} status={:?}",
        query_html(&doc, "cam-hud-badge").text_content(),
        video.get_attribute("data-nv-camera-session"),
        video.src_object().is_some(),
        query_html(&doc, "cam-status-line").text_content(),
    );

    // 3. Preview presentation table controls update DOM attributes and inline CSS live.
    assert_eq!(
        video.get_attribute("data-nv-camera-fit").as_deref(),
        Some("cover")
    );
    query_html(&doc, "cam-btn-fit").click();
    handle.pump();
    assert_eq!(
        video.get_attribute("data-nv-camera-fit").as_deref(),
        Some("contain")
    );

    assert_eq!(
        video.get_attribute("data-nv-camera-mirror").as_deref(),
        Some("auto")
    );
    query_html(&doc, "cam-btn-mirror").click();
    handle.pump();
    assert_eq!(
        video.get_attribute("data-nv-camera-mirror").as_deref(),
        Some("always")
    );
    query_html(&doc, "cam-btn-mirror").click();
    handle.pump();
    assert_eq!(
        video.get_attribute("data-nv-camera-mirror").as_deref(),
        Some("never")
    );

    let orient_before = video
        .get_attribute("data-nv-camera-orientation")
        .unwrap_or_default();
    query_html(&doc, "cam-btn-orientation").click();
    handle.pump();
    let orient_after = video
        .get_attribute("data-nv-camera-orientation")
        .unwrap_or_default();
    assert_ne!(
        orient_before, orient_after,
        "cycling orientation lock must update data-nv-camera-orientation"
    );

    for _ in 0..4 {
        if query_html(&doc, "cam-btn-sampling")
            .text_content()
            .unwrap_or_default()
            .contains("Nearest")
        {
            break;
        }
        query_html(&doc, "cam-btn-sampling").click();
        handle.pump();
    }
    assert!(
        query_html(&doc, "cam-btn-sampling")
            .text_content()
            .unwrap_or_default()
            .contains("Nearest"),
        "expected cam-btn-sampling to reach Nearest"
    );
    let img_rendering = video
        .style()
        .get_property_value("image-rendering")
        .unwrap_or_default();
    let inline_style = video.get_attribute("style").unwrap_or_default();
    assert!(
        img_rendering.contains("pixelated") || inline_style.contains("pixelated"),
        "switching sampling to Nearest must emit image-rendering:pixelated (prop={img_rendering:?}, style={inline_style:?})"
    );

    // 4. Pause & resume active stream.
    query_html(&doc, "cam-btn-pause-stream").click();
    handle.pump();
    assert!(
        query_html(&doc, "cam-hud-badge")
            .text_content()
            .unwrap_or_default()
            .starts_with("PAUSED · #"),
        "expected PAUSED HUD state after pause"
    );
    query_html(&doc, "cam-btn-pause-stream").click();
    handle.pump();
    assert!(
        query_html(&doc, "cam-hud-badge")
            .text_content()
            .unwrap_or_default()
            .starts_with("LIVE · #"),
        "expected LIVE HUD state after resume"
    );

    // 5. Wait for decoded video frames from Chrome's fake stream and capture a live snapshot.
    let has_frame = wait_until(&handle, 60, 50, || {
        video.ready_state() >= 2 && video.video_width() > 0 && video.video_height() > 0
    })
    .await;
    assert!(
        has_frame,
        "fake camera MediaStream did not produce a decoded video frame (readyState={}, {}x{})",
        video.ready_state(),
        video.video_width(),
        video.video_height(),
    );

    let readout_before = query_html(&doc, "cam-photo-readout")
        .text_content()
        .unwrap_or_default();
    query_html(&doc, "cam-btn-snapshot").click();
    let captured = wait_until(&handle, 80, 50, || {
        let cur = query_html(&doc, "cam-photo-readout")
            .text_content()
            .unwrap_or_default();
        cur != readout_before
            && !cur.contains("grabbing")
            && !cur.contains("failed")
            && cur.starts_with("Snapshot (")
            && cur.contains(" ms): ")
    })
    .await;
    let final_readout = query_html(&doc, "cam-photo-readout")
        .text_content()
        .unwrap_or_default();
    assert!(
        captured,
        "Quick Snapshot did not complete against live fake stream: readout={final_readout:?} status={:?}",
        query_html(&doc, "cam-status-line").text_content(),
    );
    let after_colon = final_readout
        .split_once(" ms): ")
        .map(|(_, rest)| rest)
        .unwrap_or_default();
    let dims_token = after_colon.split(' ').next().unwrap_or_default();
    let (w_str, h_str) = dims_token
        .split_once('x')
        .unwrap_or_else(|| panic!("expected WxH dimensions in snapshot readout: {final_readout:?}"));
    let snap_w: u32 = w_str.parse().expect("snapshot width u32");
    let snap_h: u32 = h_str.parse().expect("snapshot height u32");
    assert!(
        snap_w > 0 && snap_h > 0 && after_colon.contains("blob:"),
        "expected non-zero snapshot dimensions and blob: URL, got: {final_readout:?}"
    );

    // 6. Stop camera session cleanly and verify IDLE state + session reset.
    query_html(&doc, "cam-btn-stop").click();
    handle.pump();
    assert!(
        query_html(&doc, "cam-hud-badge")
            .text_content()
            .unwrap_or_default()
            .starts_with("IDLE · "),
        "stopping camera must return HUD to IDLE"
    );
    assert_eq!(
        video.get_attribute("data-nv-camera-session").as_deref(),
        Some("0")
    );

    // 7. Dropping handle detaches delegated DOM listeners cleanly.
    let theme_before = query_html(&doc, "cam-btn-theme-mode")
        .text_content()
        .unwrap_or_default();
    drop(handle);
    query_html(&doc, "cam-btn-theme-mode").click();
    assert_eq!(
        query_html(&doc, "cam-btn-theme-mode")
            .text_content()
            .unwrap_or_default(),
        theme_before,
        "dropping WebCameraDemoHandle must detach delegated DOM listeners"
    );
}
