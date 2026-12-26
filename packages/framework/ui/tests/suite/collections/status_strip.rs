//! Edge-case tests for `StatusStrip` and `Sparkline` (empty/mixed buckets, summary aria-label,
//! hover/focus/keyboard/click inspection, NaN/Inf normalization, Light/Dark themes, and Web SSR).

use std::sync::{Arc, Mutex};

use nativeview_abi::InteractionEvent;
use nativeview_backend_web::WebBackend;
use nativeview_tables::tables::{Accessibility, AriaRole};
use nativeview_ui::{
    normalize_sparkline_values, Sparkline, SparklineTone, StatusBucket, StatusLevel, StatusStrip,
    StatusStripSummary, Theme, ThemeProvider,
};
use nativeview_view::{component, view, View};

use crate::common::{subtree_text, TextScope, UiHarness};

#[test]
fn status_summary_and_sparkline_normalization_edge_cases() {
    let empty_summary = StatusStripSummary::from_buckets(&[]);
    assert_eq!(empty_summary.total, 0);
    assert_eq!(empty_summary.accessible_label(), "Status strip: empty");

    let buckets = vec![
        StatusBucket::new("00:00", StatusLevel::Ok),
        StatusBucket::new("01:00", StatusLevel::Degraded).with_detail("latency spike"),
        StatusBucket::new("02:00", StatusLevel::Error).with_value(503.0),
        StatusBucket::new("03:00", StatusLevel::Pending),
        StatusBucket::new("04:00", StatusLevel::Unknown),
    ];
    let summary = StatusStripSummary::from_buckets(&buckets);
    assert_eq!((summary.ok, summary.degraded, summary.error, summary.pending, summary.unknown), (1, 1, 1, 1, 1));
    let label = summary.accessible_label();
    assert!(label.contains("1 ok"));
    assert!(label.contains("1 degraded"));
    assert!(label.contains("1 error"));
    assert!(label.contains("5 buckets"));

    assert!(normalize_sparkline_values(&[]).is_empty());
    assert_eq!(normalize_sparkline_values(&[0.0, 0.0]), vec![0.0, 0.0]);
    assert_eq!(normalize_sparkline_values(&[5.0, 5.0]), vec![0.5, 0.5]);
    let mixed = normalize_sparkline_values(&[-10.0, 0.0, 10.0, f32::NAN, f32::INFINITY]);
    assert_eq!(mixed.len(), 5);
    assert!((mixed[0] - 0.0).abs() < 1e-5);
    assert!((mixed[1] - 0.5).abs() < 1e-5);
    assert!((mixed[2] - 1.0).abs() < 1e-5);
    assert!(mixed.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v)));
}

#[test]
fn status_strip_hover_focus_select_keyboard_and_sparkline_ssr() {
    let selected = Arc::new(Mutex::new(Vec::<(usize, String)>::new()));
    let hovered = Arc::new(Mutex::new(Vec::<Option<usize>>::new()));
    let sel_cb = Arc::clone(&selected);
    let hov_cb = Arc::clone(&hovered);

    #[component]
    fn StripApp(
        theme: Theme,
        sel_cb: Arc<Mutex<Vec<(usize, String)>>>,
        hov_cb: Arc<Mutex<Vec<Option<usize>>>>,
    ) -> impl View {
        let buckets = vec![
            StatusBucket::new("Window A", StatusLevel::Ok).with_detail("99.98%"),
            StatusBucket::new("Window B", StatusLevel::Degraded).with_detail("slow"),
            StatusBucket::new("Window C", StatusLevel::Error).with_detail("timeout"),
        ];
        let series = vec![2.0, 5.0, 3.0, 9.0, 6.0];
        view! {
            ThemeProvider(theme: theme) {
                StatusStrip(
                    test_id: "strip-main",
                    buckets: buckets,
                    on_select: move |(idx, bucket): (usize, StatusBucket)| {
                        sel_cb.lock().unwrap().push((idx, bucket.label));
                    },
                    on_hover: move |item: Option<(usize, StatusBucket)>| {
                        hov_cb.lock().unwrap().push(item.map(|(i, _)| i));
                    },
                )
                StatusStrip(
                    test_id: "strip-empty",
                    buckets: Vec::<StatusBucket>::new(),
                )
                Sparkline(
                    test_id: "spark-main",
                    values: series,
                    tone: SparklineTone::Success,
                )
            }
        }
    }

    let mut h = UiHarness::new(move || {
        StripApp::builder()
            .theme(Theme::DARK)
            .sel_cb(sel_cb)
            .hov_cb(hov_cb)
            .build()
    });

    let strip_id = h.find("strip-main");
    let spark_id = h.find("spark-main");
    {
        let store = h.surface.store();
        assert_eq!(
            store.try_row::<Accessibility>(strip_id).and_then(|a| a.role()),
            Some(AriaRole::Group)
        );
        assert_eq!(
            store.try_row::<Accessibility>(spark_id).and_then(|a| a.role()),
            Some(AriaRole::Image)
        );
    }

    // Hover reveals detail readout, leave clears it.
    h.pointer_event("status-bucket-1", InteractionEvent::PointerEnter, 2.0, 2.0, 0, false);
    assert!(subtree_text(h.surface.store(), h.find("status-strip-detail"), TextScope::All).contains("Window B"));
    h.pointer_event("status-bucket-1", InteractionEvent::PointerLeave, 2.0, 2.0, 0, false);
    assert_eq!(*hovered.lock().unwrap(), vec![Some(1), None]);

    // Click & keyboard select fire on_select and move active inspection.
    h.press("status-bucket-2");
    h.keydown("status-bucket-0", "Enter", false);
    assert_eq!(
        *selected.lock().unwrap(),
        vec![(2, "Window C".to_owned()), (0, "Window A".to_owned())]
    );

    // ArrowRight moves inspection readout to next bucket.
    h.keydown("status-bucket-0", "ArrowRight", false);
    assert!(subtree_text(h.surface.store(), h.find("status-strip-detail"), TextScope::All).contains("Window B"));

    let ssr = WebBackend::new().render_html(h.surface.store());
    assert!(ssr.contains("Status strip: 1 ok, 1 degraded, 1 error (3 buckets)"));
    assert!(ssr.contains("Sparkline: 5 points"));

    // Verify light and high-contrast themes resolve semantic fill tokens from ThemeProvider.
    assert_eq!(
        h.bg(h.find("status-bucket-0")),
        Theme::DARK.status.success.solid
    );
    let light_h = UiHarness::new(move || {
        StripApp::builder()
            .theme(Theme::LIGHT)
            .sel_cb(Arc::new(Mutex::new(Vec::new())))
            .hov_cb(Arc::new(Mutex::new(Vec::new())))
            .build()
    });
    assert_eq!(
        light_h.bg(light_h.find("status-bucket-0")),
        Theme::LIGHT.status.success.solid
    );
    let hc_light_h = UiHarness::new(move || {
        StripApp::builder()
            .theme(Theme::HIGH_CONTRAST_LIGHT)
            .sel_cb(Arc::new(Mutex::new(Vec::new())))
            .hov_cb(Arc::new(Mutex::new(Vec::new())))
            .build()
    });
    assert_eq!(
        hc_light_h.bg(hc_light_h.find("status-bucket-0")),
        Theme::HIGH_CONTRAST_LIGHT.status.success.solid
    );
    assert_ne!(
        h.bg(h.find("status-bucket-0")),
        hc_light_h.bg(hc_light_h.find("status-bucket-0"))
    );
    assert_ne!(
        StatusLevel::Unknown.fill_color(&Theme::DARK),
        StatusLevel::Unknown.fill_color(&Theme::LIGHT)
    );
}
