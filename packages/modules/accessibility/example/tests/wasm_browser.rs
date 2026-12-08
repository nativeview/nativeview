//! Live headless-Chrome `wasm-bindgen-test` verifying `WebBackend` +
//! `nativeview-accessibility-web` (`TableSemanticsWebSystem` + `SetSemanticsWebSystem`) mount,
//! valid WAI-ARIA 1.2 owned-child hierarchies (`table -> row -> columnheader/cell`,
//! `list -> listitem`, named `region`), live-region escalation and announcements, disclosure
//! `aria-expanded` / `aria-hidden` state transitions, dynamic `aria-sort` / `aria-posinset` /
//! `aria-setsize` updates, real keyboard `Enter`/`Space` activation on focused controls, wasm32
//! `AccessKitTreeBridge` audit execution, and clean `Drop` unmount + remount.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

struct DomMountGuard {
    el: web_sys::Element,
}

impl DomMountGuard {
    fn new(document: &web_sys::Document, id: &str) -> Self {
        let body = document.body().expect("body");
        let el = document.create_element("div").expect("create mount div");
        el.set_id(id);
        body.append_child(&el).expect("append mount div");
        Self { el }
    }
}

impl Drop for DomMountGuard {
    fn drop(&mut self) {
        self.el.remove();
    }
}

fn query_el(root: &web_sys::Element, test_id: &str) -> web_sys::HtmlElement {
    let selector = format!("[data-testid=\"{test_id}\"]");
    root.query_selector(&selector)
        .expect("query selector")
        .expect("target test_id element must exist in DOM")
        .dyn_into::<web_sys::HtmlElement>()
        .expect("HtmlElement")
}

fn attr(el: &web_sys::Element, name: &str) -> Option<String> {
    el.get_attribute(name)
}

fn dispatch_keydown(target: &web_sys::EventTarget, key: &str, code: &str) -> bool {
    let init = web_sys::KeyboardEventInit::new();
    init.set_key(key);
    init.set_code(code);
    init.set_bubbles(true);
    init.set_cancelable(true);
    let ev = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init)
        .expect("KeyboardEvent");
    let _ = target.dispatch_event(&ev);
    ev.default_prevented()
}

#[wasm_bindgen_test]
fn accessibility_web_showcase_drives_live_aria_table_set_semantics_focus_and_clean_drop() {
    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let mount = DomMountGuard::new(&document, "a11y-test-root");

    // 1. Mount and assert initial ARIA roles, valid WAI-ARIA 1.2 parent/child hierarchies,
    //    named regions, table rows/cells, and set semantics.
    {
        let handle =
            nativeview_accessibility_showcase::web_mount::mount_accessibility_showcase(
                "a11y-test-root",
            )
            .expect("mount_accessibility_showcase #1");

        let root = query_el(&mount.el, "a11y-showcase-root");
        assert_eq!(attr(&root, "role").as_deref(), Some("main"));
        assert_eq!(
            attr(&root, "aria-label").as_deref(),
            Some("Accessibility Showcase")
        );

        let title = query_el(&mount.el, "a11y-title");
        assert_eq!(attr(&title, "role").as_deref(), Some("heading"));
        assert_eq!(attr(&title, "aria-level").as_deref(), Some("1"));

        let inspector = query_el(&mount.el, "a11y-inspector");
        assert_eq!(attr(&inspector, "role").as_deref(), Some("region"));
        assert_eq!(
            attr(&inspector, "aria-label").as_deref(),
            Some("Accessibility status and live announcements")
        );
        assert_eq!(attr(&inspector, "aria-live").as_deref(), Some("polite"));

        let table = query_el(&mount.el, "a11y-table");
        assert_eq!(attr(&table, "role").as_deref(), Some("table"));
        assert_eq!(
            attr(&table, "aria-label").as_deref(),
            Some("Release Matrix Latency Table")
        );
        assert_eq!(attr(&table, "aria-rowcount").as_deref(), Some("4"));
        assert_eq!(attr(&table, "aria-colcount").as_deref(), Some("3"));

        // Every direct child of `role="table"` must be `role="row"` matching `aria-rowcount="4"`.
        let table_children = table.children();
        assert_eq!(table_children.length(), 4, "table must have 1 header row + 3 data rows");
        for i in 0..table_children.length() {
            let row = table_children.item(i).expect("row element");
            assert_eq!(attr(&row, "role").as_deref(), Some("row"));
            assert_eq!(
                attr(&row, "aria-rowindex").as_deref(),
                Some((i + 1).to_string().as_str())
            );
            let cells = row.children();
            assert_eq!(cells.length(), 3);
            let expected_role = if i == 0 { "columnheader" } else { "cell" };
            for c in 0..cells.length() {
                let cell = cells.item(c).expect("cell element");
                assert_eq!(attr(&cell, "role").as_deref(), Some(expected_role));
                assert_eq!(
                    attr(&cell, "aria-colindex").as_deref(),
                    Some((c + 1).to_string().as_str())
                );
            }
        }
        assert_eq!(
            query_el(&mount.el, "a11y-cell-0-service").text_content().as_deref(),
            Some("Android ICU")
        );

        let col_latency = query_el(&mount.el, "a11y-col-latency");
        assert_eq!(attr(&col_latency, "role").as_deref(), Some("columnheader"));
        assert_eq!(
            attr(&col_latency, "aria-label").as_deref(),
            Some("Latency (ms)")
        );
        assert_eq!(attr(&col_latency, "aria-rowindex").as_deref(), Some("1"));
        assert_eq!(attr(&col_latency, "aria-colindex").as_deref(), Some("3"));
        assert_eq!(attr(&col_latency, "aria-sort").as_deref(), Some("ascending"));

        // Non-row widgets sit outside `role="table"`; `role="listitem"` sits inside `role="list"`.
        let summary_el = query_el(&mount.el, "a11y-table-summary");
        assert!(!table.contains(Some(&summary_el)), "summary must sit outside role=table");

        let rank_list = query_el(&mount.el, "a11y-rank-list");
        assert!(!table.contains(Some(&rank_list)), "rank list must sit outside role=table");
        assert_eq!(attr(&rank_list, "role").as_deref(), Some("list"));

        let active_rank = query_el(&mount.el, "a11y-active-rank");
        assert_eq!(active_rank.parent_element().as_ref(), Some(rank_list.as_ref()));
        assert_eq!(attr(&active_rank, "role").as_deref(), Some("listitem"));
        assert_eq!(attr(&active_rank, "aria-posinset").as_deref(), Some("1"));
        assert_eq!(attr(&active_rank, "aria-setsize").as_deref(), Some("3"));

        let toggle_sort = query_el(&mount.el, "action-toggle-sort");
        assert_eq!(
            attr(&toggle_sort, "aria-label").as_deref(),
            Some("Toggle latency column sort, currently ascending")
        );

        let toggle_details = query_el(&mount.el, "action-toggle-details");
        assert_eq!(
            attr(&toggle_details, "aria-label").as_deref(),
            Some("Toggle ARIA disclosure panel")
        );
        assert_eq!(
            attr(&toggle_details, "aria-expanded").as_deref(),
            Some("false")
        );
        assert_eq!(
            attr(&toggle_details, "aria-controls").as_deref(),
            Some("a11y-disclosure-body")
        );

        let disclosure_body = query_el(&mount.el, "a11y-disclosure-body");
        assert!(!table.contains(Some(&disclosure_body)), "disclosure must sit outside role=table");
        assert_eq!(disclosure_body.id(), "a11y-disclosure-body");
        assert_eq!(attr(&disclosure_body, "role").as_deref(), Some("region"));
        assert_eq!(
            attr(&disclosure_body, "aria-label").as_deref(),
            Some("Bridge contract details")
        );
        assert_eq!(attr(&disclosure_body, "aria-hidden").as_deref(), Some("true"));

        // 2. Focus toggle-sort button and activate via real keyboard Enter KeyboardEvent.
        toggle_sort.focus().expect("focus toggle-sort");
        let active_after_sort_focus = document.active_element().expect("active element");
        assert_eq!(
            attr(&active_after_sort_focus, "data-testid").as_deref(),
            Some("action-toggle-sort")
        );

        let prevented = dispatch_keydown(toggle_sort.as_ref(), "Enter", "Enter");
        handle.flush();
        assert!(prevented, "Enter on focused sort button must prevent duplicate click");

        assert_eq!(
            attr(&col_latency, "aria-sort").as_deref(),
            Some("descending"),
            "TableSemanticsWebSystem must update aria-sort in live DOM on Enter"
        );
        assert_eq!(
            query_el(&mount.el, "a11y-cell-0-service").text_content().as_deref(),
            Some("Web Chrome")
        );
        assert_eq!(
            attr(&active_rank, "aria-posinset").as_deref(),
            Some("3"),
            "SetSemanticsWebSystem must update aria-posinset in live DOM"
        );
        assert_eq!(attr(&active_rank, "aria-setsize").as_deref(), Some("3"));
        assert_eq!(
            attr(&toggle_sort, "aria-label").as_deref(),
            Some("Toggle latency column sort, currently descending")
        );
        assert!(
            query_el(&mount.el, "a11y-status-line")
                .text_content()
                .unwrap_or_default()
                .contains("Sort: descending")
        );
        assert_eq!(
            query_el(&mount.el, "a11y-announcement")
                .text_content()
                .as_deref(),
            Some("Sorted latency column descending")
        );
        assert!(
            summary_el
                .text_content()
                .unwrap_or_default()
                .contains("Top row: Web Chrome (9 ms)")
        );

        // Exercise keyboard Space & Enter activation on the WAI-ARIA APG sortable columnheader's
        // nested native `<button>`, asserting Space prevents page scroll and flips descending ->
        // ascending, then Enter prevents duplicate click and flips back to descending.
        let col_latency_btn = query_el(&mount.el, "a11y-col-latency-sort");
        assert!(
            col_latency.contains(Some(&col_latency_btn)),
            "sort trigger button must be nested inside role=columnheader"
        );
        assert!(
            col_latency_btn.tag_name().eq_ignore_ascii_case("BUTTON"),
            "sortable columnheader trigger must render as a native <button>, got {}",
            col_latency_btn.tag_name()
        );
        col_latency_btn.focus().expect("focus latency sort button");
        let prevented = dispatch_keydown(col_latency_btn.as_ref(), " ", "Space");
        handle.flush();
        assert!(
            prevented,
            "Space on focused sortable columnheader <button> must prevent page scroll"
        );
        assert_eq!(attr(&col_latency, "aria-sort").as_deref(), Some("ascending"));
        let prevented = dispatch_keydown(col_latency_btn.as_ref(), "Enter", "Enter");
        handle.flush();
        assert!(
            prevented,
            "Enter on focused sortable columnheader <button> must prevent duplicate click"
        );
        assert_eq!(attr(&col_latency, "aria-sort").as_deref(), Some("descending"));

        // 3. Focus disclosure button and activate via real keyboard Space KeyboardEvent.
        toggle_details.focus().expect("focus toggle-details");
        let active_after_details_focus = document.active_element().expect("active element");
        assert_eq!(
            attr(&active_after_details_focus, "data-testid").as_deref(),
            Some("action-toggle-details")
        );

        let prevented = dispatch_keydown(toggle_details.as_ref(), " ", "Space");
        handle.flush();
        assert!(prevented, "Space on focused disclosure button must prevent scroll/duplicate click");
        assert_eq!(
            attr(&toggle_details, "aria-expanded").as_deref(),
            Some("true")
        );
        assert_eq!(attr(&disclosure_body, "aria-hidden"), None);
        assert_eq!(
            query_el(&mount.el, "a11y-announcement")
                .text_content()
                .as_deref(),
            Some("Expanded ARIA disclosure panel")
        );
        assert!(
            disclosure_body
                .text_content()
                .unwrap_or_default()
                .contains("O(dirty) XXH64")
        );

        // 4. Escalate live region polite -> assertive, then run wasm32 AccessKitTreeBridge audit.
        let toggle_live = query_el(&mount.el, "action-toggle-live");
        toggle_live.click();
        handle.flush();
        assert_eq!(attr(&inspector, "aria-live").as_deref(), Some("assertive"));
        assert_eq!(
            attr(&toggle_live, "aria-label").as_deref(),
            Some("Switch live region to polite")
        );
        assert_eq!(
            query_el(&mount.el, "a11y-announcement")
                .text_content()
                .as_deref(),
            Some("Live region escalated to assertive")
        );

        query_el(&mount.el, "action-run-audit").click();
        handle.flush();
        let probe = query_el(&mount.el, "a11y-probe-summary")
            .text_content()
            .unwrap_or_default();
        assert!(
            probe.contains("sort=Some(Descending)"),
            "expected wasm32 AccessKit audit sort=Some(Descending), got: {probe}"
        );
        assert!(probe.contains("click=true"));
        assert!(probe.contains("stale_rejected=true"));
        assert_eq!(
            query_el(&mount.el, "a11y-announcement")
                .text_content()
                .as_deref(),
            Some("Completed live AccessKitTreeBridge audit")
        );

        // Reverse transitions: collapse disclosure via keyboard Enter & return live to polite via click.
        toggle_details.focus().expect("refocus toggle-details");
        let _ = dispatch_keydown(toggle_details.as_ref(), "Enter", "Enter");
        toggle_live.click();
        handle.flush();
        assert_eq!(
            attr(&toggle_details, "aria-expanded").as_deref(),
            Some("false")
        );
        assert_eq!(attr(&disclosure_body, "aria-hidden").as_deref(), Some("true"));
        assert_eq!(attr(&inspector, "aria-live").as_deref(), Some("polite"));

        // 5. Drop handle and assert complete DOM cleanup (no leaked nodes).
        drop(handle);
        assert_eq!(mount.el.child_element_count(), 0);
        assert!(
            mount
                .el
                .query_selector("[data-testid=\"a11y-showcase-root\"]")
                .expect("query after drop")
                .is_none(),
            "showcase root must be removed from DOM on Drop"
        );
    }

    // 6. Remount cleanly into the same container and verify fresh state + second Drop cleanup.
    {
        let handle =
            nativeview_accessibility_showcase::web_mount::mount_accessibility_showcase(
                "a11y-test-root",
            )
            .expect("mount_accessibility_showcase #2");
        assert_eq!(
            attr(&query_el(&mount.el, "a11y-col-latency"), "aria-sort").as_deref(),
            Some("ascending")
        );
        assert_eq!(
            attr(&query_el(&mount.el, "a11y-inspector"), "aria-live").as_deref(),
            Some("polite")
        );

        query_el(&mount.el, "action-toggle-sort").click();
        handle.flush();
        assert_eq!(
            attr(&query_el(&mount.el, "a11y-col-latency"), "aria-sort").as_deref(),
            Some("descending")
        );

        drop(handle);
        assert_eq!(mount.el.child_element_count(), 0);
    }
}
