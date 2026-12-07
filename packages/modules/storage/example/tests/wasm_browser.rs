//! Live headless-Chrome `wasm-bindgen-test` verifying `BrowserStorage` (`window.localStorage`)
//! round-trips, persistence across unmount -> remount into a fresh showcase handle, atomic batch
//! seed, external reload, compact, delete, clear, `QuotaExceededError` / `SecurityError` UI error
//! surfacing, and RAII `Drop` cleanup of DOM mount, `localStorage` keys, and Storage prototypes.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_storage::StorageBackend;
use nativeview_storage_showcase::state::{KEY_DRAFT_NOTE, STORAGE_NAMESPACE};
use nativeview_storage_web::BrowserStorage;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

const TEST_PREFIX: &str = "nv:test:storage_showcase:v1";

struct StorageBrowserGuard {
    mount: web_sys::Element,
    prefix: String,
}

impl StorageBrowserGuard {
    fn new(document: &web_sys::Document, id: &str, prefix: &str) -> Self {
        purge_local_storage_prefix(prefix);
        let body = document.body().expect("body");
        let mount = document.create_element("div").expect("create mount div");
        mount.set_id(id);
        body.append_child(&mount).expect("append mount div");
        Self {
            mount,
            prefix: prefix.to_owned(),
        }
    }
}

impl Drop for StorageBrowserGuard {
    fn drop(&mut self) {
        restore_storage_faults();
        self.mount.remove();
        purge_local_storage_prefix(&self.prefix);
    }
}

fn inject_storage_fault(method: &str, dom_error_name: &str) {
    let f = js_sys::Function::new_with_args(
        "method, errName",
        r#"
        const proto = Object.getPrototypeOf(window.localStorage);
        if (!globalThis.__nvOrigStorageDescs) {
          globalThis.__nvOrigStorageDescs = {};
        }
        if (!(method in globalThis.__nvOrigStorageDescs)) {
          globalThis.__nvOrigStorageDescs[method] = Object.getOwnPropertyDescriptor(proto, method);
        }
        Object.defineProperty(proto, method, {
          configurable: true,
          writable: true,
          value: () => {
            throw new DOMException('injected storage fault', errName);
          },
        });
        "#,
    );
    let _ = f.call2(
        &JsValue::UNDEFINED,
        &JsValue::from_str(method),
        &JsValue::from_str(dom_error_name),
    );
}

fn restore_storage_faults() {
    let f = js_sys::Function::new_no_args(
        r#"
        const saved = globalThis.__nvOrigStorageDescs;
        if (!saved) return;
        const proto = Object.getPrototypeOf(window.localStorage);
        for (const [method, desc] of Object.entries(saved)) {
          if (desc) {
            Object.defineProperty(proto, method, desc);
          } else {
            delete proto[method];
          }
        }
        delete globalThis.__nvOrigStorageDescs;
        "#,
    );
    let _ = f.call0(&JsValue::UNDEFINED);
}

fn purge_local_storage_prefix(prefix: &str) {
    let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) else {
        return;
    };
    let len = storage.length().unwrap_or(0);
    let mut doomed = Vec::new();
    for i in 0..len {
        if let Ok(Some(k)) = storage.key(i)
            && k.starts_with(prefix)
        {
            doomed.push(k);
        }
    }
    for k in doomed {
        let _ = storage.remove_item(&k);
    }
}

fn count_local_storage_keys(prefix: &str) -> usize {
    let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) else {
        return 0;
    };
    let len = storage.length().unwrap_or(0);
    let mut count = 0usize;
    for i in 0..len {
        if let Ok(Some(k)) = storage.key(i)
            && k.starts_with(prefix)
        {
            count += 1;
        }
    }
    count
}

fn computed_bg_color(window: &web_sys::Window, el: &web_sys::HtmlElement) -> String {
    window
        .get_computed_style(el)
        .ok()
        .flatten()
        .and_then(|s| s.get_property_value("background-color").ok())
        .unwrap_or_default()
}

fn query_el(document: &web_sys::Document, test_id: &str) -> web_sys::HtmlElement {
    let sel = format!("[data-testid=\"{test_id}\"]");
    document
        .query_selector(&sel)
        .expect("query selector")
        .expect("control must exist in DOM")
        .dyn_into::<web_sys::HtmlElement>()
        .expect("HtmlElement")
}

fn click_control(document: &web_sys::Document, test_id: &str) {
    query_el(document, test_id).click();
}

#[wasm_bindgen_test]
fn browser_local_storage_roundtrips_remount_batch_reload_compact_and_errors() {
    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let guard = StorageBrowserGuard::new(&document, "storage-test-root", TEST_PREFIX);

    // 1. First mount: save theme_pref, draft_note, and increment binary counter_bytes twice.
    {
        let handle = nativeview_storage_showcase::web_mount::mount_storage_showcase_with_prefix(
            "storage-test-root",
            TEST_PREFIX,
        )
        .expect("mount_storage_showcase_with_prefix #1");

        assert_eq!(
            query_el(&document, "badge-key-count")
                .text_content()
                .as_deref(),
            Some("Keys: 0")
        );

        click_control(&document, "action-save-theme");
        handle.flush();
        click_control(&document, "action-save-draft");
        handle.flush();
        click_control(&document, "action-inc-counter");
        handle.flush();
        click_control(&document, "action-inc-counter");
        handle.flush();

        assert_eq!(
            query_el(&document, "badge-key-count")
                .text_content()
                .as_deref(),
            Some("Keys: 3")
        );
        assert_eq!(
            query_el(&document, "badge-counter")
                .text_content()
                .as_deref(),
            Some("Counter: 2")
        );
        assert_eq!(
            query_el(&document, "storage-theme-readout")
                .text_content()
                .as_deref(),
            Some("theme_pref: dark-ocean")
        );
        assert_eq!(
            query_el(&document, "storage-counter-readout")
                .text_content()
                .as_deref(),
            Some("counter_bytes: 2 [02 00 00 00]")
        );
        assert_eq!(count_local_storage_keys(TEST_PREFIX), 3);

        drop(handle);
        assert_eq!(guard.mount.child_element_count(), 0);
    }

    // 2. Second fresh mount: reads persisted values straight back from window.localStorage,
    //    exercises external reload, compact, delete, clear, batch-seed, and Quota/Security errors.
    {
        let handle = nativeview_storage_showcase::web_mount::mount_storage_showcase_with_prefix(
            "storage-test-root",
            TEST_PREFIX,
        )
        .expect("mount_storage_showcase_with_prefix #2");
        let neutral_op_bg = computed_bg_color(&window, &query_el(&document, "badge-last-op"));

        assert_eq!(
            query_el(&document, "badge-key-count")
                .text_content()
                .as_deref(),
            Some("Keys: 3")
        );
        assert_eq!(
            query_el(&document, "badge-counter")
                .text_content()
                .as_deref(),
            Some("Counter: 2")
        );

        // External write via a separate BrowserStorage instance -> Reload picks it up.
        let external = BrowserStorage::with_prefix(TEST_PREFIX);
        external
            .put(
                STORAGE_NAMESPACE,
                KEY_DRAFT_NOTE.as_bytes(),
                b"External Browser Draft",
            )
            .expect("external localStorage put");
        click_control(&document, "action-reload");
        handle.flush();
        assert_eq!(
            query_el(&document, "badge-last-op").text_content().as_deref(),
            Some("Reloaded")
        );
        assert_eq!(
            query_el(&document, "storage-draft-readout")
                .text_content()
                .as_deref(),
            Some("draft_note: External Browser Draft")
        );

        // Compact reports live keys cleanly in status readout.
        click_control(&document, "action-compact");
        handle.flush();
        assert_eq!(
            query_el(&document, "badge-last-op").text_content().as_deref(),
            Some("Compacted")
        );
        let compact_status = query_el(&document, "storage-status-readout")
            .text_content()
            .unwrap_or_default();
        assert!(
            compact_status.contains("compacted 3 keys"),
            "expected compact stats in browser status readout, got: {compact_status}"
        );

        // Delete one key (`draft_note`) and verify localStorage shrinks to 2 entries.
        click_control(&document, "inspect-draft-note");
        handle.flush();
        click_control(&document, "action-delete-selected");
        handle.flush();
        assert_eq!(
            query_el(&document, "badge-key-count")
                .text_content()
                .as_deref(),
            Some("Keys: 2")
        );
        assert_eq!(
            query_el(&document, "storage-draft-readout")
                .text_content()
                .as_deref(),
            Some("draft_note: (absent)")
        );
        assert_eq!(count_local_storage_keys(TEST_PREFIX), 2);

        // Clear namespace removes all remaining keys from window.localStorage.
        click_control(&document, "action-clear-all");
        handle.flush();
        assert_eq!(
            query_el(&document, "badge-key-count")
                .text_content()
                .as_deref(),
            Some("Keys: 0")
        );
        assert_eq!(count_local_storage_keys(TEST_PREFIX), 0);

        // Atomic Batch Seed repopulates all 3 keys in one commit_batch.
        click_control(&document, "action-batch-seed");
        handle.flush();
        assert_eq!(
            query_el(&document, "badge-last-op").text_content().as_deref(),
            Some("Batch Seeded")
        );
        assert_eq!(
            query_el(&document, "badge-key-count")
                .text_content()
                .as_deref(),
            Some("Keys: 3")
        );
        assert_eq!(
            query_el(&document, "badge-counter")
                .text_content()
                .as_deref(),
            Some("Counter: 1")
        );
        assert_eq!(count_local_storage_keys(TEST_PREFIX), 3);

        // QuotaExceededError surfaces cleanly in status readout & flips badge-last-op to Warning.
        inject_storage_fault("setItem", "QuotaExceededError");
        click_control(&document, "action-save-theme");
        handle.flush();
        let quota_status = query_el(&document, "storage-status-readout")
            .text_content()
            .unwrap_or_default();
        assert!(
            quota_status.contains("storage quota exceeded"),
            "expected QuotaExceeded status in UI, got: {quota_status}"
        );
        assert_ne!(
            computed_bg_color(&window, &query_el(&document, "badge-last-op")),
            neutral_op_bg,
            "QuotaExceeded must flip badge-last-op to BadgeVariant::Warning styling"
        );
        restore_storage_faults();

        // SecurityError (Unavailable) surfaces cleanly in status readout on reload.
        inject_storage_fault("key", "SecurityError");
        click_control(&document, "action-reload");
        handle.flush();
        let unavail_status = query_el(&document, "storage-status-readout")
            .text_content()
            .unwrap_or_default();
        assert!(
            unavail_status.contains("storage unavailable"),
            "expected Unavailable status in UI, got: {unavail_status}"
        );
        restore_storage_faults();

        // Final clean clear + unmount.
        click_control(&document, "action-clear-all");
        handle.flush();
        assert_eq!(count_local_storage_keys(TEST_PREFIX), 0);

        drop(handle);
        assert_eq!(guard.mount.child_element_count(), 0);
    }
}
