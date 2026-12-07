//! Live headless-Chrome `wasm-bindgen-test` verifying `BrowserStorage` (`window.localStorage`)
//! round-trips, persistence across unmount -> remount into a fresh showcase handle, delete/clear,
//! and RAII `Drop` cleanup of both DOM mount and `localStorage` test keys.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use wasm_bindgen::JsCast;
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
        self.mount.remove();
        purge_local_storage_prefix(&self.prefix);
    }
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
fn browser_local_storage_roundtrips_persists_across_remount_deletes_and_clears() {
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

    // 2. Second fresh mount: reads persisted values straight back from window.localStorage!
    {
        let handle = nativeview_storage_showcase::web_mount::mount_storage_showcase_with_prefix(
            "storage-test-root",
            TEST_PREFIX,
        )
        .expect("mount_storage_showcase_with_prefix #2");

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
            query_el(&document, "storage-draft-readout")
                .text_content()
                .as_deref(),
            Some("draft_note: WAL checkpoint #1")
        );
        assert_eq!(
            query_el(&document, "storage-counter-readout")
                .text_content()
                .as_deref(),
            Some("counter_bytes: 2 [02 00 00 00]")
        );

        // 3. Delete one key (`draft_note`) and verify localStorage shrinks to 2 entries.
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

        // 4. Clear namespace removes all remaining keys from window.localStorage.
        click_control(&document, "action-clear-all");
        handle.flush();
        assert_eq!(
            query_el(&document, "badge-key-count")
                .text_content()
                .as_deref(),
            Some("Keys: 0")
        );
        assert_eq!(
            query_el(&document, "badge-counter")
                .text_content()
                .as_deref(),
            Some("Counter: 0")
        );
        assert_eq!(
            query_el(&document, "storage-keys-list")
                .text_content()
                .as_deref(),
            Some("Stored Keys: (none)")
        );
        assert_eq!(count_local_storage_keys(TEST_PREFIX), 0);

        drop(handle);
        assert_eq!(guard.mount.child_element_count(), 0);
    }
}
