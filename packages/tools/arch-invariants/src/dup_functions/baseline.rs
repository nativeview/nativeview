//! Shrink-only baseline of the duplicate function groups that predate
//! `[INV:no-duplicate-functions]`.
//!
//! An entry is a group's sorted `(path, function name)` members, never its hash, so editing a
//! baselined body causes no churn while removing or renaming a member makes the entry stale.
//! - A group missing from [`BASELINE`] fails (a new duplicate, or a baselined group that grew).
//! - An entry no group matches fails (a duplicate was fixed: delete or shrink the entry).

use std::collections::BTreeMap;

use crate::Violation;

use super::fingerprint::{DuplicateGroup, Rule};
use super::DuplicateFunctionReport;

const BASELINE_PATH: &str = "packages/tools/arch-invariants/src/dup_functions/baseline.rs";

/// One group's sorted `(path, function name)` members.
pub type BaselineEntry = &'static [(&'static str, &'static str)];

/// Duplicate function groups audited at the introduction of the lint, sorted. Shrink it whenever
/// a group is deduplicated; never add to it.
#[rustfmt::skip]
pub const BASELINE: &[BaselineEntry] = &[
    &[("examples/nve-docs-site/src/bin/nve_docs_site/build.rs", "normalize_base_path"), ("packages/framework/docs/src/config.rs", "normalize_base_path"), ("packages/framework/server/src/config.rs", "normalize_prefix")],
    &[("examples/nve-docs-site/src/wasm/chrome.rs", "document"), ("packages/modules/tv/web/src/dom.rs", "document")],
    &[("examples/studio-workspace/server/src/http_service.rs", "now_ms"), ("examples/studio-workspace/server/src/native_peer.rs", "now_ms"), ("packages/framework/sync-server/src/registry_encode.rs", "current_epoch_ms")],
    &[("hosts/android-shell/NveAndroidRuntimeJni.cpp", "positive_or"), ("hosts/gtk-shell/NveGtkInternal.hpp", "positive_or"), ("hosts/qt-shell/NveQtHost.cpp", "positive_or"), ("hosts/windows-shell/NveWinHost.cpp", "positive_or")],
    &[("hosts/android-shell/android-app/src/dev/nve/android/NveCanvasView.java", "NveCanvasView::NveCanvasView"), ("hosts/android-shell/android-app/src/dev/nve/android/NveSvgView.java", "NveSvgView::NveSvgView")],
    &[("hosts/apple-common/NveAppleComponentHost+Session.mm", "starts_with_iequals"), ("hosts/windows-shell/NveWinD2DMedia.cpp", "starts_with_ci")],
    &[("hosts/apple-common/NveAppleDemoApp.hpp", "DemoApp::view"), ("packages/core/host-cxx/include/nve/host/runtime_session.hpp", "str_view")],
    &[("hosts/apple-common/NveAppleKeyboardObserver.mm", "write_u16_le"), ("packages/modules/camera/cxx/include/nve_camera_codec.hpp", "write_u16_le")],
    &[("hosts/apple-common/NveAppleSupport.mm", "color_from_rgba"), ("packages/modules/blur/apple/NveAppleBlurSurfaceView.mm", "color_from_rgba")],
    &[("hosts/apple-common/NveAppleSupport.mm", "current_timestamp_us"), ("packages/core/host-cxx/include/nve/host/host_session.hpp", "EventFactory::now_us")],
    &[("hosts/apple-common/NveAppleValueBridge.mm", "nsstring_from_sv"), ("packages/modules/filesystem/cxx/apple/NveFilesystemApple.mm", "nsstring_from_sv")],
    &[("hosts/gtk-shell/NveGtkHost.cpp", "NveGtkHost::submit_frame"), ("hosts/qt-shell/NveQtHost.cpp", "QtHost::submit_frame"), ("hosts/windows-shell/NveWinHost.cpp", "NveWinHost::submit_frame")],
    &[("hosts/gtk-shell/NveGtkHost.hpp", "to_gcallback"), ("packages/modules/system-env/cxx/gtk/NveSystemEnvGtk.cpp", "to_gcallback")],
    &[("hosts/gtk-shell/NveGtkStyleA11y.cpp", "split_idrefs"), ("hosts/qt-shell/NveQtSemantics.cpp", "split_aria_idrefs")],
    &[("hosts/gtk-shell/NveGtkText.cpp", "NveGtkHost::scene_resource"), ("hosts/qt-shell/NveQtHost.cpp", "QtHost::scene_resource"), ("hosts/windows-shell/NveWinVisualTree.cpp", "NveWinVisualTree::resource")],
    &[("hosts/gtk-shell/NveGtkWindowManager.cpp", "NveGtkWindowManager::active_modal_blocker"), ("hosts/windows-shell/NveWinWindowManager.cpp", "NveWinWindowManager::active_modal_blocker")],
    &[("hosts/gtk-shell/NveGtkWindowManager.cpp", "NveGtkWindowManager::active_surface_ids"), ("hosts/qt-shell/NveQtWindowManager.cpp", "NveQtWindowManager::activeSurfaceIds"), ("hosts/windows-shell/NveWinWindowManager.cpp", "NveWinWindowManager::active_surface_ids")],
    &[("hosts/gtk-shell/NveGtkWindowManager.cpp", "NveGtkWindowManager::close_all"), ("hosts/windows-shell/NveWinWindowManager.cpp", "NveWinWindowManager::close_all")],
    &[("hosts/gtk-shell/NveGtkWindowManager.cpp", "NveGtkWindowManager::collect_cascade_post_order"), ("hosts/windows-shell/NveWinWindowManager.cpp", "NveWinWindowManager::collect_cascade_post_order")],
    &[("hosts/gtk-shell/NveGtkWindowManager.cpp", "NveGtkWindowManager::request_close"), ("hosts/windows-shell/NveWinWindowManager.cpp", "NveWinWindowManager::request_close")],
    &[("hosts/ios-shell/RCTNveComponentView.mm", "RCTNveComponentView::textField:shouldChangeCharactersInRange:replacementString:"), ("hosts/ios-shell/RCTNveComponentView.mm", "RCTNveComponentView::textView:shouldChangeTextInRange:replacementText:")],
    &[("hosts/ios-shell/RCTNveComponentView.mm", "RCTNveComponentView::textFieldDidBeginEditing:"), ("hosts/ios-shell/RCTNveComponentView.mm", "RCTNveComponentView::textViewDidBeginEditing:")],
    &[("hosts/ios-shell/RCTNveComponentView.mm", "RCTNveComponentView::textFieldDidEndEditing:"), ("hosts/ios-shell/RCTNveComponentView.mm", "RCTNveComponentView::textViewDidEndEditing:")],
    &[("hosts/ios-shell/main.mm", "register_opted_in_plugins"), ("hosts/macos-shell/main.mm", "register_opted_in_plugins")],
    &[("hosts/skia-shell/src/window/inspector.rs", "DesktopSession::toggle_inspector"), ("packages/backends/web/src/inspector.rs", "WebBackend::toggle_inspector")],
    &[("hosts/swiftui-kit/Sources/NveSwiftUI/NvePlatformTextInput.swift", "Coordinator::emit"), ("hosts/swiftui-kit/Sources/NveSwiftUI/NvePlatformTextInputUIKit.swift", "Coordinator::emit")],
    &[("hosts/swiftui-kit/Sources/NveSwiftUI/NvePlatformTextInput.swift", "NveMacTextInputRepresentable::updateHostGeometry"), ("hosts/swiftui-kit/Sources/NveSwiftUI/NvePlatformTextInputUIKit.swift", "NveUIKitTextInputRepresentable::updateHostGeometry")],
    &[("hosts/swiftui-kit/Sources/NveSwiftUI/NvePlatformTextInput.swift", "NveMacTextInputRepresentable::updateNSView"), ("hosts/swiftui-kit/Sources/NveSwiftUI/NvePlatformTextInputUIKit.swift", "NveUIKitTextInputRepresentable::updateUIView")],
    &[("hosts/swiftui-kit/Sources/NveSwiftUI/NvePlatformTextInput.swift", "macAlignment"), ("hosts/swiftui-kit/Sources/NveSwiftUI/NvePlatformTextInputUIKit.swift", "uiAlignment"), ("hosts/swiftui-kit/Sources/NveSwiftUI/NveSelectableTextOverlay.swift", "NveSelectableTextBuilder::alignment")],
    &[("hosts/swiftui-kit/Sources/NveSwiftUI/NvePlatformTextInputUIKit.swift", "Coordinator::textField"), ("hosts/swiftui-kit/Sources/NveSwiftUI/NvePlatformTextInputUIKit.swift", "Coordinator::textView")],
    &[("hosts/swiftui-kit/Sources/NveSwiftUI/NveSelectableTextOverlay.swift", "NveMacSelectableTextRepresentable::updateGeometry"), ("hosts/swiftui-kit/Sources/NveSwiftUI/NveSelectableTextOverlay.swift", "NveUIKitSelectableTextRepresentable::updateGeometry")],
    &[("hosts/web-shell/src/wasm_api.rs", "remove_active_shell"), ("hosts/web-shell/src/wasm_api.rs", "teardown_surface_reentrant")],
    &[("hosts/web-shell/src/wasm_hotreload.rs", "HotReloadSocket::drop"), ("hosts/web-shell/src/wasm_pair.rs", "PairSocketHandle::drop"), ("packages/framework/sync-web/src/js_transport.rs", "WsHandle::close_quiet")],
    &[("packages/backends/skia/src/focus.rs", "SkiaBackend::is_text_input"), ("packages/core/engine/src/focus_query.rs", "is_text_entry_node")],
    &[("packages/backends/skia/src/gpu/skia_renderer.rs", "to_skia_color"), ("packages/modules/canvas/skia/src/sink.rs", "to_skia_color")],
    &[("packages/backends/skia/src/lib.rs", "SkiaBackend::plugin_epoch_of"), ("packages/backends/skia/src/retained/emit.rs", "SceneSyncEnv::plugin_epoch_of")],
    &[("packages/backends/skia/src/lib.rs", "next_nonzero_u64"), ("packages/modules/canvas/src/direct.rs", "next_nonzero_u32")],
    &[("packages/backends/skia/src/retained/replay.rs", "ReplayStack::pop"), ("packages/backends/skia/src/retained/replay_clips.rs", "ActiveClipStack::pop")],
    &[("packages/backends/skia/src/retained/replay.rs", "ReplayStack::push"), ("packages/backends/skia/src/retained/replay_clips.rs", "ActiveClipStack::push")],
    &[("packages/backends/web/src/css/values.rs", "finite"), ("packages/modules/motion/src/easing.rs", "finite")],
    &[("packages/backends/web/src/drag_dom.rs", "on_root"), ("packages/backends/web/src/pointer_dom.rs", "on_root")],
    &[("packages/backends/web/src/events.rs", "detect_platform_key_style"), ("packages/framework/ui/src/shortcuts.rs", "detect_platform_key_style")],
    &[("packages/backends/web/src/ssr.rs", "SsrDocumentOptions::with_style_nonce"), ("packages/backends/web/src/streaming.rs", "StreamingDocumentOptions::with_style_nonce")],
    &[("packages/core/abi-macros/src/abi_items.rs", "HelperAttrs::doc"), ("packages/core/abi-macros/src/parse_attrs.rs", "Attrs::doc")],
    &[("packages/core/abi-macros/src/codec.rs", "derive"), ("packages/core/abi-macros/src/event_enum.rs", "derive"), ("packages/core/abi-macros/src/table.rs", "derive"), ("packages/core/abi-macros/src/word_enum.rs", "derive")],
    &[("packages/core/abi-macros/src/codec.rs", "derive_tokens"), ("packages/core/abi-macros/src/event_enum.rs", "derive_tokens"), ("packages/core/abi-macros/src/repr_enum.rs", "derive_tokens"), ("packages/core/abi-macros/src/word_enum.rs", "derive_tokens")],
    &[("packages/core/abi-macros/src/lib.rs", "respan"), ("packages/modules/svg/macros/src/lib.rs", "respan")],
    &[("packages/core/abi/src/host/batch.rs", "read_u32_le"), ("packages/core/hash/src/lib.rs", "read_u32")],
    &[("packages/core/abi/src/host/batch.rs", "read_u64_le"), ("packages/core/hash/src/lib.rs", "read_u64")],
    &[("packages/core/abi/src/hybrid/codec.rs", "Vec::encode_bin"), ("packages/core/abi/src/hybrid/codec.rs", "impl::encode_bin")],
    &[("packages/core/abi/src/sink/direct_async.rs", "decode_id"), ("packages/core/runtime/src/direct/async_slab.rs", "decode_request_id")],
    &[("packages/core/codec/src/reader.rs", "ByteReader::finish"), ("packages/core/codec/src/writer.rs", "SliceWriter::finish")],
    &[("packages/core/codegen/src/schema/export.rs", "MultiTargetExportOutput::write_to_dir"), ("packages/core/codegen/src/targets/mod.rs", "HybridGenerateOutput::write_to_dir")],
    &[("packages/core/codegen/templates/c/flat_op_codec.hpp", "read_le_u32_unaligned"), ("packages/modules/native-views/cxx/include/nve_native_view.hpp", "read_u32_le")],
    &[("packages/core/codegen/templates/dart/nve_abi_const.dart", "fromCode"), ("packages/core/codegen/templates/dart/nve_runtime_abi.dart", "fromCode")],
    &[("packages/core/dioxus-macros/src/lexer.rs", "is_ident_continue"), ("packages/tools/cli/src/rsx_diff/lexer.rs", "is_ident_continue")],
    &[("packages/core/dioxus-macros/src/lexer.rs", "is_ident_start"), ("packages/framework/mdx/src/highlight_scan.rs", "is_ident_start")],
    &[("packages/core/dioxus-macros/src/lib.rs", "attr_value_end_tt"), ("packages/tools/arch-invariants/src/inline_style_keys/rsx_walk.rs", "attr_value_end")],
    &[("packages/core/dioxus-macros/src/lib.rs", "expects_operand_tt"), ("packages/tools/arch-invariants/src/inline_style_keys/rsx_walk.rs", "expects_operand")],
    &[("packages/core/dioxus-macros/src/lib.rs", "find_let_eq_tt"), ("packages/tools/arch-invariants/src/inline_style_keys/rsx_walk.rs", "find_let_eq")],
    &[("packages/core/dioxus-macros/src/lib.rs", "is_brace_group"), ("packages/tools/arch-invariants/src/inline_style_keys/rsx_walk.rs", "is_brace_group")],
    &[("packages/core/dioxus-macros/src/lib.rs", "is_punct"), ("packages/tools/arch-invariants/src/inline_style_keys/rsx_walk.rs", "is_punct")],
    &[("packages/core/dioxus-macros/src/scanner.rs", "FileScanner::is_rsx_macro"), ("packages/tools/cli/src/rsx_diff/parser.rs", "Scanner::is_rsx_macro")],
    &[("packages/core/dioxus-macros/src/scanner.rs", "find_workspace_root"), ("packages/tools/cli/src/rsx_diff/cache.rs", "find_workspace_root")],
    &[("packages/core/dioxus-macros/src/scanner.rs", "is_native_tag"), ("packages/tools/cli/src/rsx_diff/attrs.rs", "is_native_tag")],
    &[("packages/core/dioxus-macros/src/scanner.rs", "is_rust_keyword"), ("packages/tools/arch-invariants/src/inline_style_keys/rsx_walk.rs", "is_rust_keyword"), ("packages/tools/cli/src/rsx_diff/parser.rs", "is_rust_keyword")],
    &[("packages/core/dioxus-macros/src/scanner.rs", "skip_tok_or_group"), ("packages/tools/cli/src/rsx_diff/parser.rs", "skip_token_or_group")],
    &[("packages/core/dioxus/src/signal_archive/handle.rs", "SignalRegistryHandle::register_signal"), ("packages/core/dioxus/src/signal_archive/registry.rs", "SignalRegistry::register_signal")],
    &[("packages/core/dioxus/src/typed_style/apply.rs", "dim_to_length"), ("packages/core/tables/src/style_layers.rs", "dim_to_length")],
    &[("packages/core/host-cxx/include/nve/host/nve2_builder.hpp", "Nve2FrameBuilder::push_bytes"), ("packages/core/host-cxx/include/nve/host/nve2_writer.hpp", "Nve2Writer::bytes")],
    &[("packages/core/host-dart/lib/src/hybrid_ffi.dart", "HybridArena::writeBytesSlice"), ("packages/core/host-dart/lib/src/hybrid_ffi.dart", "HybridArena::writeUtf8BytesSlice")],
    &[("packages/core/host-dart/lib/src/wire_codec.dart", "WireReader::readI64"), ("packages/core/host-dart/lib/src/wire_codec.dart", "WireReader::readU64")],
    &[("packages/core/host-java/src/main/java/dev/nve/host/BinWriter.java", "BinWriter::u16"), ("packages/core/host-java/src/main/java/dev/nve/host/WireCodec.java", "Writer::putU16")],
    &[("packages/core/host-services/src/slots/table.rs", "SlotTable::drop"), ("packages/core/host-services/src/slots/table.rs", "StagedTable::drop")],
    &[("packages/core/host-swift/Sources/NveHost/BinCodec.swift", "BinWriter::appendSized"), ("packages/core/host-swift/Sources/NveHost/BinCodec.swift", "BinWriter::sized")],
    &[("packages/core/host-ts/src/bin_codec.ts", "BinWriter::f32"), ("packages/modules/camera/react-native/src/nve_camera_wire.ts", "ByteWriter::f32")],
    &[("packages/core/host-ts/src/bin_codec.ts", "BinWriter::raw"), ("packages/modules/camera/react-native/src/nve_camera_wire.ts", "ByteWriter::bytes")],
    &[("packages/core/host-ts/src/bin_codec.ts", "BinWriter::u16"), ("packages/core/host-ts/src/wire_codec.ts", "WireWriter::putU16")],
    &[("packages/core/host-ts/src/bin_codec.ts", "BinWriter::u32"), ("packages/core/host-ts/src/wire_codec.ts", "WireWriter::putU32")],
    &[("packages/core/layout/src/scene/hit_test.rs", "LaidOutScene::transform_of_box"), ("packages/core/layout/src/scene/style_cascade.rs", "transform_of_row")],
    &[("packages/core/layout/src/taffy_store/dry_run.rs", "valid_size_constraints"), ("packages/modules/layout-yoga/src/measure_root.rs", "valid_constraints")],
    &[("packages/core/runtime/src/pair.rs", "PairReplicaClient::send_events"), ("packages/core/runtime/src/pair.rs", "PairSession::send_events")],
    &[("packages/core/tables/src/layout_ext.rs", "sanitize"), ("packages/core/tables/src/style_ext.rs", "sanitize")],
    &[("packages/core/tables/src/snapshots.rs", "apply_patch_to_layout"), ("packages/core/tables/src/snapshots.rs", "apply_patch_view_to_layout")],
    &[("packages/core/tables/src/snapshots.rs", "apply_patch_to_layout_ext"), ("packages/core/tables/src/snapshots.rs", "apply_patch_view_to_layout_ext")],
    &[("packages/core/tables/src/snapshots.rs", "apply_patch_to_visual"), ("packages/core/tables/src/snapshots.rs", "apply_patch_view_to_visual")],
    &[("packages/core/tables/src/snapshots.rs", "transform_from_patch"), ("packages/core/tables/src/snapshots.rs", "transform_from_patch_view")],
    &[("packages/core/tables/src/tables/resources/grid_tracks.rs", "GridTracksIter::next"), ("packages/core/tables/src/tables/resources/paint_res.rs", "BoxShadowsIter::next"), ("packages/core/tables/src/tables/resources/paint_res.rs", "GradientStopsIter::next")],
    &[("packages/core/tables/src/tables/resources/rules_res.rs", "pack_media_query"), ("packages/core/tables/src/tables/visual.rs", "Responsive::pack_media_query")],
    &[("packages/core/wire/src/reconnect_loop.rs", "recv_client_rpc"), ("packages/core/wire/src/reconnect_loop.rs", "recv_rpc_outbound")],
    &[("packages/framework/i18n/src/backend/apple_cf.rs", "is_valid_bcp47_u_segment"), ("packages/framework/i18n/src/locale/unicode_ext.rs", "is_valid_u_type_segment")],
    &[("packages/framework/i18n/src/format/calendar.rs", "days_in_month"), ("packages/framework/ui/src/components/date_picker_input.rs", "days_in_month")],
    &[("packages/framework/query-dioxus/src/bridge.rs", "DioxusQueryBridge::live_signal_count"), ("packages/framework/sync-dioxus/src/bridge.rs", "DioxusSyncBridge::live_signal_count")],
    &[("packages/framework/query-dioxus/src/bridge.rs", "WakeNotifier::notify"), ("packages/framework/sync-dioxus/src/bridge.rs", "WakeNotifier::notify")],
    &[("packages/framework/query-dioxus/src/bridge.rs", "WakeNotifier::notify"), ("packages/framework/sync-dioxus/src/bridge.rs", "WakeNotifier::notify")],
    &[("packages/framework/query-dioxus/src/bridge.rs", "WakeNotifier::poll_wait"), ("packages/framework/sync-dioxus/src/bridge.rs", "WakeNotifier::poll_wait")],
    &[("packages/framework/query-dioxus/src/bridge.rs", "WakeNotifier::poll_wait"), ("packages/framework/sync-dioxus/src/bridge.rs", "WakeNotifier::poll_wait")],
    &[("packages/framework/query/src/engine.rs", "CacheLock::with"), ("packages/framework/sync-dioxus/src/runtime/mod.rs", "SyncLock::with")],
    &[("packages/framework/query/src/slab.rs", "truncate_utf8_bytes"), ("packages/framework/sync/src/room/handlers.rs", "truncate_utf8")],
    &[("packages/framework/query/src/types.rs", "downcast_shared"), ("packages/framework/sync-dioxus/src/presence_state.rs", "downcast_shared"), ("packages/framework/sync/src/handles.rs", "downcast_shared")],
    &[("packages/framework/router/src/dioxus_ui.rs", "Navigator::bump"), ("packages/framework/router/src/dioxus_ui.rs", "TabNavigator::bump")],
    &[("packages/framework/rpc-wire/src/invalidation_bridge.rs", "InvalidationBridgeGuard::detach"), ("packages/framework/rpc-wire/src/invalidation_bridge.rs", "InvalidationBridgeGuard::drop")],
    &[("packages/framework/sync-dioxus/src/hooks.rs", "UseSyncedCounter::is_pending_ack"), ("packages/framework/sync-dioxus/src/hooks.rs", "UseSyncedList::is_pending_ack"), ("packages/framework/sync-dioxus/src/hooks.rs", "UseSyncedState::is_pending_ack")],
    &[("packages/framework/sync-dioxus/src/hooks.rs", "UseSyncedCounter::last_rejected"), ("packages/framework/sync-dioxus/src/hooks.rs", "UseSyncedList::last_rejected"), ("packages/framework/sync-dioxus/src/hooks.rs", "UseSyncedState::last_rejected")],
    &[("packages/modules/camera/apple/NveAppleCamera.mm", "valid_zoom"), ("packages/modules/camera/cxx/include/nve_camera_codec.hpp", "valid_zoom")],
    &[("packages/modules/camera/cxx/include/nve_camera_codec.hpp", "append_u32_le"), ("packages/modules/canvas/cxx/include/nve/canvas/draw_list_encoder.hpp", "write_le_u32")],
    &[("packages/modules/canvas/src/types.rs", "sanitize_positive"), ("packages/modules/motion/src/spring.rs", "sanitize_positive")],
    &[("packages/modules/clipboard/android/src/main/kotlin/dev/nve/clipboard/AndroidClipboardHost.kt", "object::defaultMainExecutor"), ("packages/modules/filesystem/android/src/main/kotlin/dev/nve/filesystem/AndroidFilesystemHost.kt", "object::defaultMainExecutor")],
    &[("packages/modules/clipboard/cxx/apple/NveClipboardApple.mm", "utf8_from_nsstring"), ("packages/modules/filesystem/cxx/apple/NveFilesystemApple.mm", "utf8_from_nsstring"), ("packages/modules/system-env/cxx/apple/NveSystemEnvApple.mm", "utf8_from_nsstring")],
    &[("packages/modules/filesystem/cxx/gtk/NveFilesystemGtk.cpp", "untrack_request"), ("packages/modules/filesystem/cxx/qt/NveFilesystemQt.cpp", "untrack_dialog")],
    &[("packages/modules/secure-store/cxx/gtk/NveSecureStoreGtk.cpp", "has_session_dbus_endpoint"), ("packages/modules/system-env/cxx/gtk/NveSystemEnvGtk.cpp", "has_session_dbus_endpoint")],
    &[("packages/modules/system-env/cxx/qt/NveSystemEnvQt.cpp", "QtSystemEnvHost::notify_locale_changed"), ("packages/modules/system-env/cxx/windows/NveSystemEnvWin.cpp", "WinSystemEnvHost::notify_locale_changed")],
    &[("packages/modules/web-element/src/lib.rs", "WebElementAttrs::from_pairs"), ("packages/modules/web-html/src/lib.rs", "DataAttrList::from_pairs")],
    &[("packages/modules/web-element/src/lib.rs", "WebElementAttrsIter::next"), ("packages/modules/web-html/src/lib.rs", "DataAttrListIter::next")],
    &[("packages/tools/arch-invariants/src/dynamic_type_guard.rs", "unwrap_expr"), ("packages/tools/arch-invariants/src/spec_registry/ast_scan.rs", "strip_parens")],
    &[("packages/tools/arch-invariants/src/hot_path.rs", "HotScan::push"), ("packages/tools/arch-invariants/src/state_border_guard.rs", "V::push")],
    &[("packages/tools/bench/src/lib.rs", "RowFeedFixture::new"), ("packages/tools/cli/src/bench.rs", "BenchFeedSource::new")],
];

/// A group's members as a baseline entry line.
fn entry_line(members: &[(&str, &str)]) -> String {
    let items: Vec<String> = members.iter().map(|(path, name)| format!("({path:?}, {name:?})")).collect();
    format!("&[{}],", items.join(", "))
}

/// Whether multiset `small` is strictly inside multiset `big` (both sorted).
fn strict_subset(small: &[(&str, &str)], big: &[(&str, &str)]) -> bool {
    let mut rest = big.iter();
    small.len() < big.len() && small.iter().all(|m| rest.any(|b| b == m))
}

fn describe(group: &DuplicateGroup) -> String {
    let members: Vec<String> = group.members.iter().map(|m| format!("{}:{} `{}`", m.path, m.line, m.name)).collect();
    let what = match group.rule {
        Rule::SameBody => "Duplicate function bodies",
        Rule::SameNameFree => "Same-name free functions with identical bodies in different files",
    };
    format!(
        "{what} ({} tokens, identical after renaming parameters and locals): {} — extract one shared function",
        group.tokens,
        members.join(", ")
    )
}

/// Splits `groups` into baselined and new ones, and reports stale or unsorted entries.
pub fn evaluate(functions: usize, groups: Vec<DuplicateGroup>, baseline: &[&[(&str, &str)]]) -> DuplicateFunctionReport {
    let mut report = DuplicateFunctionReport { functions, ..DuplicateFunctionReport::default() };
    for (k, entry) in baseline.iter().enumerate() {
        let unsorted = !entry.is_sorted() || baseline.get(k + 1).is_some_and(|next| next < entry);
        if unsorted || entry.len() < 2 {
            report.active_violations.push(Violation::new(
                BASELINE_PATH,
                0,
                entry_line(entry),
                "BASELINE entries hold at least two members, sorted within each entry and across entries",
            ));
        }
    }
    let mut remaining: BTreeMap<&[(&str, &str)], usize> = BTreeMap::new();
    for entry in baseline {
        *remaining.entry(entry).or_default() += 1;
    }
    for group in &groups {
        let mut key: Vec<(&str, &str)> = group.members.iter().map(|m| (m.path.as_str(), m.name.as_str())).collect();
        key.sort_unstable();
        let first = &group.members[0];
        let reason = describe(group);
        match remaining.get_mut(key.as_slice()) {
            Some(n) if *n > 0 => {
                *n -= 1;
                report.allowlisted_violations.push(Violation::new(&first.path, first.line, entry_line(&key), reason));
            }
            _ => {
                let hint = if baseline.iter().any(|entry| strict_subset(&key, entry)) {
                    format!("a baselined group shrank: replace its BASELINE entry with `{}`", entry_line(&key))
                } else {
                    "new duplicate: deduplicate it (dup_functions/baseline.rs only ever shrinks)".to_string()
                };
                report.active_violations.push(Violation::new(&first.path, first.line, entry_line(&key), format!("{reason} ({hint})")));
            }
        }
    }
    for (entry, n) in remaining {
        for _ in 0..n {
            report.active_violations.push(Violation::new(
                BASELINE_PATH,
                0,
                entry_line(entry),
                "Stale BASELINE entry: no duplicate group has exactly these members any more — delete or shrink it",
            ));
        }
    }
    report.groups = groups;
    report
}
