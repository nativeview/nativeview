//! Consolidated integration test binary for `nativeview-ui`.
//!
//! `spatial_focus.rs` (explicitly targeted by CI / `check-suites.sh`) and
//! `virtual_list_perf.rs` (process-wide `measure_process_allocs`) stay standalone.

nativeview_test_support::install_counting_allocator!();

#[path = "../common/mod.rs"]
mod common;

#[cfg(all(feature = "overlays", feature = "virtual-list", feature = "web-html"))]
mod arrow_ownership_guard;
mod button_pressable;
#[cfg(feature = "overlays")]
mod close_request;
#[cfg(feature = "virtual-list")]
mod code_editor;
#[cfg(all(feature = "overlays", feature = "virtual-list"))]
mod command_palette;
#[cfg(all(feature = "overlays", feature = "virtual-list", feature = "web-html"))]
mod components;
mod core_controls;
#[cfg(feature = "overlays")]
mod core_controls_alloc;
#[cfg(feature = "virtual-list")]
mod data_grid;
#[cfg(feature = "overlays")]
mod date_picker;
mod dock_layout;
mod document_pdf;
#[cfg(all(feature = "overlays", feature = "motion"))]
mod dynamic_type_reflow;
#[cfg(all(feature = "overlays", not(target_arch = "wasm32")))]
mod focus_ring_outline;
mod focus_trap_roving;
mod icon;
mod infinite_canvas;
mod link_component;
#[cfg(all(feature = "overlays", feature = "motion", feature = "web-html"))]
mod m4a_review_fixes;
#[cfg(feature = "overlays")]
mod modal_shortcut_barrier;
mod native_checkbox;
mod native_color_picker;
mod native_date_picker;
mod native_segmented_control;
mod native_select;
mod native_slider;
mod native_stepper;
mod native_time_picker;
#[cfg(feature = "overlays")]
mod overlay_key_parity;
#[cfg(all(feature = "overlays", feature = "web-html"))]
mod overlay_native_close;
#[cfg(feature = "overlays")]
mod pan_and_context_menu;
#[cfg(feature = "overlays")]
mod positioning_form_history;
mod pressable_triggers;
#[cfg(all(feature = "overlays", feature = "web-html"))]
mod production_controls;
mod safe_area;
#[cfg(feature = "overlays")]
mod select_tooltip;
#[cfg(feature = "overlays")]
mod shortcuts_and_focus;
#[cfg(all(feature = "overlays", feature = "motion", feature = "virtual-list"))]
mod slice2c_regression;
mod stylus_foldables;
mod table_component;
mod text_input_component;
mod theme_alloc;
#[cfg(all(feature = "overlays", feature = "motion"))]
mod theme_audit;
#[cfg(feature = "overlays")]
mod theme_contrast;
#[cfg(feature = "overlays")]
mod theme_toast_style;
mod tier1_foundations;
mod titlebar_chrome;
mod toggle_progress;
#[cfg(feature = "virtual-list")]
mod tree_view;
mod typed_style;
#[cfg(feature = "virtual-list")]
mod virtual_grid_sticky;
#[cfg(feature = "virtual-list")]
mod virtual_list_geometry;
#[cfg(feature = "virtual-list")]
mod virtual_list_prepend;
#[cfg(all(feature = "overlays", feature = "web-html"))]
mod wave3_primitives;
mod wave4_editorial;
#[cfg(all(feature = "overlays", feature = "motion", feature = "web-html"))]
mod wave_s1_native_web_form;
mod widget_primitives;
mod widget_primitives_alloc;
mod widget_primitives_lifecycle;
mod workbench_time_travel;
