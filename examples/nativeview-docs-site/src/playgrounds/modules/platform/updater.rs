//! `module-updater`: deterministic `xxh64` phased rollout bucketing, SemVer 2.0.0 comparison,
//! SHA-256 verification, and HTTPS feed URL enforcement via `nativeview-updater`.

use nativeview_docs::{DemoPanel, demo_choice};

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaTriState, FlexWrap, WhiteSpace};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_updater::semver::SemVer;
use nativeview_updater::{in_rollout, rollout_bucket, sha256_hex_bytes, validate_update_url};
use nativeview_view::{AnyView, AriaProps, View, component, view};

const INSTALLED_VERSION: &str = "1.4.2";
const CANDIDATE_VERSION: &str = "1.5.0";
const INSTALLS: [&str; 4] = [
    "install-berlin-01",
    "install-osaka-09",
    "install-zurich-42",
    "install-austin-77",
];

#[component]
pub fn RolloutGateSimulator(rollout_pct: LocalSignal<u8>) -> impl View {
    let feed_https = LocalSignal::new(true);
    let payload_digest = sha256_hex_bytes(b"nativeview-release-1.5.0-payload");
    let is_newer = matches!(
        (SemVer::parse(INSTALLED_VERSION), SemVer::parse(CANDIDATE_VERSION)),
        (Ok(installed), Ok(candidate)) if candidate > installed
    );

    let bucket_rows: Vec<AnyView> = INSTALLS
        .iter()
        .map(|&id| {
            let bucket = rollout_bucket(id, CANDIDATE_VERSION);
            AnyView::new(view! {
                Node(
                    style: move || {
                        let t = use_theme();
                        TypedStyle::row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::SpaceBetween)
                            .gap(8.0)
                            .padding_xy(10.0, 5.0)
                            .radius(8.0)
                            .background(t.surface.subtle)
                    },
                ) {
                    Text(
                        format!("{id} (bucket {bucket})"),
                        style: move || {
                            TypedStyle::new()
                                .min_width_px(0.0)
                                .flex_shrink(1.0)
                                .font_size(12.0)
                                .tabular_nums()
                                .color(use_theme().text.primary)
                        },
                    )
                    Text(
                        move || {
                            if !feed_https.get() {
                                "Blocked (HTTP)"
                            } else if in_rollout(id, CANDIDATE_VERSION, rollout_pct.get()) {
                                "Receives 1.5.0"
                            } else {
                                "Held on 1.4.2"
                            }
                        },
                        style: move || {
                            let t = use_theme();
                            let color = if !feed_https.get() {
                                t.status.danger.text
                            } else if in_rollout(id, CANDIDATE_VERSION, rollout_pct.get()) {
                                t.status.accent.text
                            } else {
                                t.text.secondary
                            };
                            TypedStyle::new()
                                .flex_shrink(0.0)
                                .white_space(WhiteSpace::NoWrap)
                                .font_size(11.5)
                                .font_weight(600)
                                .color(color)
                        },
                    )
                }
            })
        })
        .collect();

    view! {
        Node(style: TypedStyle::col().width_px(330.0).max_width_pct(100.0).gap(12.0)) {
            Node(
                test_id: "updater-summary-card",
                style: move || {
                    let t = use_theme();
                    let url = if feed_https.get() {
                        "https://updates.nativeview.org/latest.json"
                    } else {
                        "http://updates.example.com/latest.json"
                    };
                    let ok = validate_update_url("feed_url", url).is_ok();
                    TypedStyle::col()
                        .gap(6.0)
                        .padding(12.0)
                        .radius(12.0)
                        .background(if ok { t.surface.subtle } else { t.status.danger.subtle })
                        .border(1.0, if ok { t.border.default } else { t.status.danger.border })
                },
            ) {
                Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).gap(8.0)) {
                    Text(
                        format!("v{INSTALLED_VERSION} → v{CANDIDATE_VERSION}"),
                        test_id: "updater-version",
                        style: move || TypedStyle::new().font_size(13.5).font_weight(600).tabular_nums().color(use_theme().text.primary),
                    )
                    Text(
                        move || {
                            if !feed_https.get() {
                                "Feed blocked"
                            } else if is_newer {
                                "Upgrade eligible"
                            } else {
                                "Up to date"
                            }
                        },
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new()
                                .flex_shrink(0.0)
                                .white_space(WhiteSpace::NoWrap)
                                .font_size(12.0)
                                .color(if feed_https.get() { t.status.accent.text } else { t.status.danger.text })
                        },
                    )
                }
                Text(
                    move || {
                        let url = if feed_https.get() {
                            "https://updates.nativeview.org/latest.json"
                        } else {
                            "http://updates.example.com/latest.json"
                        };
                        match validate_update_url("feed_url", url) {
                            Ok(()) => format!("Feed OK · SHA-256 {}…", &payload_digest[..12]),
                            Err(_) => "Blocked insecure http:// update feed URL".to_owned(),
                        }
                    },
                    test_id: "updater-feed-status",
                    aria: AriaProps::new().live(AriaLive::Polite),
                    style: move || {
                        let t = use_theme();
                        TypedStyle::new()
                            .font_size(12.0)
                            .tabular_nums()
                            .color(if feed_https.get() { t.text.secondary } else { t.status.danger.text })
                    },
                )
            }
            Node(test_id: "updater-buckets", style: TypedStyle::col().gap(4.0)) {
                {bucket_rows}
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                Button(
                    label: "Simulate insecure http://",
                    test_id: "updater-toggle-feed",
                    aria_pressed: move || Some(AriaTriState::from(!feed_https.get())),
                    size: ButtonSize::Sm,
                    variant: move || if !feed_https.get() { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    on_press: move |()| feed_https.set(!feed_https.peek()),
                )
            }
        }
    }
}
// endregion: demo

const ROLLOUTS: [(u8, &str, &str); 4] = [
    (10, "10", "10%"),
    (35, "35", "35%"),
    (70, "70", "70%"),
    (100, "100", "100%"),
];

pub(super) fn source() -> &'static str {
    region(include_str!("updater.rs"), "demo")
}

#[component]
pub fn ModuleUpdaterDemo() -> impl View {
    let pct = LocalSignal::new(35_u8);
    DemoPanel::new("pg-mod-updater-root")
        .control(demo_choice(
            "pg-mod-updater-rollout",
            "Rollout",
            &ROLLOUTS,
            move || pct.get(),
            move |p| pct.set(p),
        ))
        .demo(RolloutGateSimulator::new(pct))
        .build()
}
