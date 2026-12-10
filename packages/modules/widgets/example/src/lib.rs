//! Shared cross-platform NV Widgets Demo library (`rlib` + `staticlib` + `cdylib`).
//!
//! Exports `nv_widgets_demo_init()` alongside the 10 standard C ABI entry points from
//! `packages/modules/widgets/include/nv/widgets/scene.h` for iOS WidgetKit `.appex` and Android
//! `AppWidgetProvider` JNI hosts.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod celestial;
pub mod model;
pub mod widgets;

use std::sync::Arc;

use nativeview_abi::NvRuntimeStatus;
use nativeview_codec::NvEncode;
use nativeview_widgets::{
    WidgetActionRouter, WidgetConfigOption, WidgetError, WidgetFamily, WidgetReloadPolicy,
    WidgetRuntime, WidgetTimelineEntry, WidgetTimelineMeta,
};
use nativeview_widgets_view::ViewWidgetProducer;

pub use nativeview_widgets::ffi::{
    nv_widget_batch_begin, nv_widget_batch_end, nv_widget_batch_render,
    nv_widget_batch_resource_payload, nv_widget_complete_http_action,
    nv_widget_configure_container, nv_widget_dispatch_action, nv_widget_free_buffer,
    nv_widget_get_timeline, nv_widget_list_config_options,
};

use crate::celestial::CelestialLiveActivity;
use crate::model::{
    DemoDomain, KIND_CELESTIAL, KIND_FOCUS, KIND_STATUS, KIND_TODOS, current_epoch_s, extend_focus,
    load_current_domain, refresh_metrics, reset_todos, toggle_celestial, toggle_todo,
};
use crate::widgets::{FocusWidget, StatusWidget, TodosWidget};

fn build_timeline(
    kind: &str,
    _family: WidgetFamily,
    _config: &[u8],
) -> Result<WidgetTimelineMeta, WidgetError> {
    let now_s = current_epoch_s();
    let domain = load_current_domain();
    let state_bytes = domain
        .encode_to_vec()
        .map_err(|e| WidgetError::Codec(e.to_string()))?;

    let mut entries = vec![WidgetTimelineEntry {
        effective_epoch_s: now_s,
        relevance_score: 0.9,
        state_bytes: state_bytes.clone(),
    }];

    // For `"focus"`, emit periodic progress checkpoints (every 60s up to 5 min) plus a completion
    // entry at `focus_end_s` so both live countdown text and determinate progress bars step smoothly.
    if kind == KIND_FOCUS && domain.focus_end_s > now_s {
        for step in 1..=5i64 {
            let t = now_s.saturating_add(step * 60);
            if t < domain.focus_end_s {
                entries.push(WidgetTimelineEntry {
                    effective_epoch_s: t,
                    relevance_score: 0.9,
                    state_bytes: state_bytes.clone(),
                });
            }
        }
        entries.push(WidgetTimelineEntry {
            effective_epoch_s: domain.focus_end_s,
            relevance_score: 1.0,
            state_bytes,
        });
    }

    Ok(WidgetTimelineMeta {
        entries,
        reload_policy: WidgetReloadPolicy::AfterEpochS(now_s + 15 * 60),
    })
}

use nativeview_abi::contains_ignore_ascii_case as contains_ascii_icase;

fn config_options_for_todos(query: &str) -> Result<Vec<WidgetConfigOption>, WidgetError> {
    let all = [
        ("all", "All Tasks"),
        ("work", "Engineering"),
        ("personal", "Personal"),
    ];
    let q = query.trim();
    Ok(all
        .into_iter()
        .filter(|(id, title)| contains_ascii_icase(id, q) || contains_ascii_icase(title, q))
        .map(|(id, title)| WidgetConfigOption {
            id: id.to_owned(),
            title: title.to_owned(),
            subtitle: Some("NV Widgets Demo".to_owned()),
        })
        .collect())
}

/// Builds the complete demo [`WidgetRuntime`] (producer + action router).
pub fn build_demo_runtime() -> WidgetRuntime {
    let producer = ViewWidgetProducer::builder()
        .widget(KIND_TODOS, TodosWidget::new, |family, cfg| {
            build_timeline(KIND_TODOS, family, cfg)
        })
        .with_config_options(KIND_TODOS, config_options_for_todos)
        .widget(KIND_FOCUS, FocusWidget::new, |family, cfg| {
            build_timeline(KIND_FOCUS, family, cfg)
        })
        .widget(KIND_STATUS, StatusWidget::new, |family, cfg| {
            build_timeline(KIND_STATUS, family, cfg)
        })
        .widget(KIND_CELESTIAL, CelestialLiveActivity::new, |family, cfg| {
            build_timeline(KIND_CELESTIAL, family, cfg)
        })
        .build();

    let router = WidgetActionRouter::builder()
        .action::<DemoDomain>(toggle_todo::descriptor())
        .action::<DemoDomain>(reset_todos::descriptor())
        .action::<DemoDomain>(extend_focus::descriptor())
        .action::<DemoDomain>(refresh_metrics::descriptor())
        .action::<DemoDomain>(toggle_celestial::descriptor())
        .build()
        .expect("demo widget action IDs are unique");

    WidgetRuntime::new(Arc::new(producer), Arc::new(router))
}

/// Explicitly installs the demo [`WidgetRuntime`] once per process (zero static-init).
///
/// Safe to call multiple times from host app/extension startup; subsequent calls return `0`.
#[unsafe(no_mangle)]
pub extern "C" fn nv_widgets_demo_init() -> i32 {
    // Keep all 10 `nv_widget_*` C ABI functions referenced so `staticlib` / `cdylib` links retain
    // them for `dlsym(RTLD_DEFAULT, ...)` and JNI symbol resolution.
    let _keep: [*const (); 10] = [
        nv_widget_configure_container as *const (),
        nv_widget_get_timeline as *const (),
        nv_widget_dispatch_action as *const (),
        nv_widget_complete_http_action as *const (),
        nv_widget_list_config_options as *const (),
        nv_widget_free_buffer as *const (),
        nv_widget_batch_begin as *const (),
        nv_widget_batch_render as *const (),
        nv_widget_batch_resource_payload as *const (),
        nv_widget_batch_end as *const (),
    ];
    std::hint::black_box(_keep);

    let _ = WidgetRuntime::install(build_demo_runtime());
    NvRuntimeStatus::Ok as i32
}
