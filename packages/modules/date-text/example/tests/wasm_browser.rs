//! Live headless-Chrome `wasm-bindgen-test` DOM verification for
//! `packages/modules/date-text/example`.
//!
//! Run via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" cargo test --manifest-path packages/modules/date-text/example/Cargo.toml --target wasm32-unknown-unknown --features web --test wasm_browser`

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_date_text::DateTextMode;
use nativeview_date_text_showcase::state::{EpochPreset, TimestampPreset, compare_test_id, mode_test_id};
use nativeview_date_text_showcase::web::{
    start_date_text_showcase, start_date_text_showcase_pinned,
};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn click_test_id(container: &web_sys::Element, test_id: &str) {
    let selector = format!("[data-testid='{test_id}']");
    let el: web_sys::HtmlElement = container
        .query_selector(&selector)
        .expect("querySelector")
        .expect("missing button test_id")
        .dyn_into()
        .expect("HtmlElement");
    el.click();
}

#[wasm_bindgen_test]
fn web_date_text_showcase_renders_time_elements_datetime_modes_presets_and_updates_live() {
    let window = web_sys::window().expect("browser window");
    let document = window.document().expect("browser document");
    let body = document.body().expect("document body");

    let mount_id = "nv-date-text-showcase-browser-test";
    if let Some(old) = document.get_element_by_id(mount_id) {
        old.remove();
    }
    let container = document.create_element("div").expect("create div");
    container.set_id(mount_id);
    body.append_child(&container).expect("append mount div");

    let handle = start_date_text_showcase_pinned(mount_id).expect("start_date_text_showcase_pinned");

    // 1. Primary `<time data-testid='showcase-date-text'>` mounts with exact ISO-8601 `datetime`
    //    and deterministic `BoundedCountdown` formatted text (`2:30`).
    let primary_time = container
        .query_selector("time[data-testid='showcase-date-text']")
        .expect("query primary time")
        .expect("mounted time[data-testid='showcase-date-text']");
    assert!(primary_time.tag_name().eq_ignore_ascii_case("time"));
    assert_eq!(
        primary_time.get_attribute("data-nv-date-mode").as_deref(),
        Some("bounded-countdown")
    );
    assert_eq!(
        primary_time.get_attribute("datetime").as_deref(),
        Some("2024-02-29T14:07:39Z")
    );
    assert_eq!(primary_time.text_content().as_deref(), Some("2:30"));

    // 2. All 6 side-by-side comparison `<time>` elements render their exact mode outputs at once.
    let expected_compare: [(DateTextMode, &str); 6] = [
        (DateTextMode::Timer, "2:30"),
        (DateTextMode::BoundedCountdown, "2:30"),
        (DateTextMode::Relative, "2m 30s"),
        (DateTextMode::Offset, "+2m 30s"),
        (DateTextMode::Time, "14:07"),
        (DateTextMode::Date, "2024-02-29"),
    ];
    for (mode, expected_text) in expected_compare {
        let sel = format!("time[data-testid='{}']", compare_test_id(mode));
        let el = container
            .query_selector(&sel)
            .expect("query compare time")
            .expect("compare <time> element");
        assert_eq!(
            el.get_attribute("data-nv-date-mode").as_deref(),
            Some(mode.as_str())
        );
        assert_eq!(
            el.get_attribute("datetime").as_deref(),
            Some("2024-02-29T14:07:39Z")
        );
        assert_eq!(el.text_content().as_deref(), Some(expected_text));
    }

    // 3. Clicking `-45m` (`RecentPast`) and cycling every `DateTextMode` updates the primary
    //    `<time>` element's `data-nv-date-mode`, `datetime`, and formatted text live.
    click_test_id(&container, TimestampPreset::RecentPast.test_id());
    handle.flush();
    let expected_past: [(DateTextMode, &str); 6] = [
        (DateTextMode::Timer, "45:00"),
        (DateTextMode::BoundedCountdown, "0:00"),
        (DateTextMode::Relative, "45m"),
        (DateTextMode::Offset, "-45m"),
        (DateTextMode::Time, "13:20"),
        (DateTextMode::Date, "2024-02-29"),
    ];
    for (mode, expected_text) in expected_past {
        click_test_id(&container, mode_test_id(mode));
        handle.flush();
        assert_eq!(
            primary_time.get_attribute("data-nv-date-mode").as_deref(),
            Some(mode.as_str())
        );
        assert_eq!(
            primary_time.get_attribute("datetime").as_deref(),
            Some("2024-02-29T13:20:09Z")
        );
        assert_eq!(primary_time.text_content().as_deref(), Some(expected_text));
    }

    // 4. Nudging `+60s` in `Time` mode advances `13:20` -> `13:21` and updates `datetime`.
    click_test_id(&container, mode_test_id(DateTextMode::Time));
    handle.flush();
    assert_eq!(primary_time.text_content().as_deref(), Some("13:20"));
    click_test_id(&container, "nudge-plus-btn");
    handle.flush();
    assert_eq!(primary_time.text_content().as_deref(), Some("13:21"));
    assert_eq!(
        primary_time.get_attribute("datetime").as_deref(),
        Some("2024-02-29T13:21:09Z")
    );

    // 5. Elapsed stopwatch preset sets `start_epoch_s` with `target_epoch_s = 0` -> `1:01:05` in
    //    Timer mode and preserves `datetime` from `start_epoch_s`.
    click_test_id(&container, TimestampPreset::ElapsedStopwatch.test_id());
    click_test_id(&container, mode_test_id(DateTextMode::Timer));
    handle.flush();
    assert_eq!(primary_time.text_content().as_deref(), Some("1:01:05"));
    assert_eq!(
        primary_time.get_attribute("datetime").as_deref(),
        Some("2024-02-29T13:04:04Z")
    );

    // 6. Unset fallback preset removes `datetime` and safely escapes `<no deadline>` as text
    //    (zero injected child HTML elements).
    click_test_id(&container, TimestampPreset::UnsetFallback.test_id());
    handle.flush();
    assert_eq!(primary_time.get_attribute("datetime"), None);
    assert_eq!(primary_time.text_content().as_deref(), Some("<no deadline>"));
    assert_eq!(
        primary_time.child_element_count(),
        0,
        "fallback text with angle brackets must be escaped, not parsed as HTML"
    );

    // 7. Switching UTC reference epoch to `1969-12-31` in `Date` mode updates both `datetime`
    //    and displayed UTC date for negative Unix timestamps (`start = -31`, `target = 149` -> `1970-01-01`;
    //    `RecentPast` -> `1969-12-31T23:14:59Z` -> `1969-12-31`).
    click_test_id(&container, TimestampPreset::RecentPast.test_id());
    click_test_id(&container, mode_test_id(DateTextMode::Date));
    click_test_id(&container, EpochPreset::Pre1970.test_id());
    handle.flush();
    assert_eq!(primary_time.text_content().as_deref(), Some("1969-12-31"));
    assert_eq!(
        primary_time.get_attribute("datetime").as_deref(),
        Some("1969-12-31T23:14:59Z")
    );

    // 8. Dropping handle unmounts DOM cleanly.
    drop(handle);
    assert_eq!(container.child_element_count(), 0);

    // 9. Live-clock entrypoint (`start_date_text_showcase`) also mounts real `<time>` elements
    //    and tears down cleanly.
    let live_handle = start_date_text_showcase(mount_id).expect("start_date_text_showcase");
    let live_time = container
        .query_selector("time[data-testid='showcase-date-text']")
        .expect("query live time")
        .expect("live <time> element");
    assert!(
        live_time
            .get_attribute("datetime")
            .is_some_and(|dt| dt.ends_with('Z')),
        "live showcase must populate ISO-8601 UTC datetime"
    );
    assert!(
        !live_time.text_content().unwrap_or_default().is_empty(),
        "live showcase must render non-empty text"
    );
    drop(live_handle);
    assert_eq!(container.child_element_count(), 0);
    container.remove();
}

async fn sleep(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let window = web_sys::window().expect("browser window");
        window
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms)
            .expect("setTimeout");
    });
    wasm_bindgen_futures::JsFuture::from(promise).await.expect("timer");
}

#[wasm_bindgen_test]
async fn the_text_follows_the_clock_until_the_surface_is_gone() {
    let document = web_sys::window().and_then(|w| w.document()).expect("browser document");
    let mount_id = "nv-date-text-live-test";
    let container = document.create_element("div").expect("create div");
    container.set_id(mount_id);
    document.body().expect("body").append_child(&container).expect("append mount div");

    let handle = start_date_text_showcase(mount_id).expect("start_date_text_showcase");
    let time = container
        .query_selector("time[data-testid='showcase-date-text']")
        .expect("query time")
        .expect("mounted <time>");
    let text = || time.text_content().unwrap_or_default();

    let first = text();
    sleep(1_100).await;
    let second = text();
    assert_ne!(first, second, "a countdown changes every second");
    sleep(1_100).await;
    assert_ne!(second, text(), "and keeps changing");

    // A row that no longer depends on the clock shows its own text at once and stays.
    click_test_id(&container, TimestampPreset::UnsetFallback.test_id());
    handle.flush();
    assert_eq!(text(), "<no deadline>");
    sleep(1_100).await;
    assert_eq!(text(), "<no deadline>");

    click_test_id(&container, mode_test_id(DateTextMode::Timer));
    click_test_id(&container, TimestampPreset::ElapsedStopwatch.test_id());
    handle.flush();
    let running = text();
    sleep(1_100).await;
    assert_ne!(running, text(), "ticks again after a static text");

    drop(handle);
    let last = text();
    sleep(1_100).await;
    assert_eq!(last, text(), "an unmounted element is left alone");
    container.remove();
}
