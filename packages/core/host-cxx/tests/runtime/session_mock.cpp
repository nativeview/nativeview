// C++20 suite: `RuntimeSession` / `RuntimeSceneGuard` over a mocked `NvRuntimeApi` (scene
// acquire / release pairing, corrupt views, wake / intrinsic / measure callbacks, Frame-0, host
// and Direct channels), without `libnv_runtime`.
#include <array>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <optional>
#include <span>
#include <string_view>
#include <vector>

#include "nv/host/runtime_session.hpp"
#include "nv/host/scene_reader.hpp"
#include "nv/host/scrollbar.hpp"
#include "nv/host/session.hpp"
#include "../check.h"
#include "../scene_fixture.hpp"

namespace {

using nv::host::Key64;
using nv::host::SceneError;
using nv::host::SceneReader;
using nv::host::test_fixture::kSchema;

void test_scene_reader_and_session_mock() {
  struct MockState {
    int acquires = 0;
    int releases = 0;
    int destroys = 0;
    int scrolls = 0;
    int wake_fires = 0;
    int intrinsic_fires = 0;
    int measures = 0;
    int frame0_saves = 0;
    int frame0_file_boots = 0;
    int frame0_bytes_boots = 0;
    int host_cb_sets = 0;
    int host_completes = 0;
    int host_pushes = 0;
    int host_channels = 0;
    int direct_reg = 0;
    int direct_unreg = 0;
    int direct_emits = 0;
    uint32_t max_pointers = 0u;
    bool corrupt_view = false;
    NvSceneView view{};
  };
  static MockState* g_mock = nullptr;
  MockState state{};
  g_mock = &state;

  const std::array<NvNodeRow, 2> rows = {
      NvNodeRow{{0u, 0u, 0u, 0u}, 0u, 0u, 0u, 0u, 0xFFu, 0u, 0u},
      NvNodeRow{{1u, 0u, 0u, 0u}, 0u, 0u, 0u, 1u, 0u, 0u, static_cast<uint8_t>(NV_NODE_ROW_FLAG_LIVE)},
  };
  const std::array<NvLayoutRect, 2> rects = {
      NvLayoutRect{0.0f, 0.0f, 0.0f, 0.0f},
      NvLayoutRect{10.0f, 20.0f, 120.0f, 40.0f},
  };
  nv::host::SceneFactsTable facts{.top_layer_states = {NV_TOP_LAYER_STATE_NONE, NV_TOP_LAYER_STATE_NONE},
                                   .box_kinds = {NV_BOX_KIND_BOX, NV_BOX_KIND_BOX}};
  state.view = NvSceneView{};
  state.view.schema_hash = NV_RUNTIME_SCHEMA_HASH;
  state.view.frame_id = 3u;
  state.view.node_capacity = 2u;
  state.view.rows = rows.data();
  state.view.rects = rects.data();
  facts.bind(state.view);

  auto noop_i32 = [](NvRuntimeHandle) -> int32_t { return NV_RUNTIME_OK; };
  NvRuntimeApi mock_api{};
  mock_api.abi_version = NV_RUNTIME_ABI_VERSION;
  mock_api.struct_size = static_cast<uint32_t>(sizeof(NvRuntimeApi));
  mock_api.schema_hash = NV_RUNTIME_SCHEMA_HASH;
  mock_api.create = [](const NvRuntimeConfig*) -> NvRuntimeHandle { return g_mock; };
  mock_api.destroy = [](NvRuntimeHandle) { ++g_mock->destroys; };
  mock_api.set_wake_callback = [](NvRuntimeHandle, NvRuntimeWakeFn cb, void* ctx) -> int32_t {
    if (cb != nullptr) cb(ctx);
    return NV_RUNTIME_OK;
  };
  mock_api.set_viewport = [](NvRuntimeHandle, float, float, float) -> int32_t { return NV_RUNTIME_OK; };
  mock_api.attach_app_interface = [](NvRuntimeHandle, NvGetInterfaceFn) -> int32_t { return NV_RUNTIME_OK; };
  mock_api.submit_nv02 = [](NvRuntimeHandle, NvBufferSlice) -> int32_t { return NV_RUNTIME_OK; };
  mock_api.tick = [](NvRuntimeHandle, float, uint32_t* c) -> int32_t {
    if (c != nullptr) *c = 0u;
    return NV_RUNTIME_OK;
  };
  mock_api.dispatch_events = [](NvRuntimeHandle, NvEventBatch, uint32_t*) -> int32_t { return NV_RUNTIME_OK; };
  mock_api.hit_test = [](NvRuntimeHandle, float, float, uint32_t* out) -> int32_t {
    *out = 1u;
    return NV_RUNTIME_OK;
  };
  mock_api.scroll_by = [](NvRuntimeHandle, uint32_t, float, float, float*, float*) -> int32_t {
    ++g_mock->scrolls;
    return NV_RUNTIME_OK;
  };
  mock_api.scroll_to = [](NvRuntimeHandle, uint32_t, float x, float y, float* out_x, float* out_y) -> int32_t {
    ++g_mock->scrolls;
    if (out_x != nullptr) *out_x = x;
    if (out_y != nullptr) *out_y = y > 200.0f ? 200.0f : y;
    return NV_RUNTIME_OK;
  };
  mock_api.scene_acquire = [](NvRuntimeHandle, NvSceneView* out) -> int32_t {
    ++g_mock->acquires;
    *out = g_mock->view;
    if (g_mock->corrupt_view) out->schema_hash ^= 1ULL;
    return NV_RUNTIME_OK;
  };
  mock_api.scene_release = [](NvRuntimeHandle) -> int32_t {
    ++g_mock->releases;
    return NV_RUNTIME_OK;
  };
  mock_api.get_metrics = [](NvRuntimeHandle, NvRuntimeMetrics* m) -> int32_t {
    *m = NvRuntimeMetrics{};
    return NV_RUNTIME_OK;
  };
  mock_api.pair_connect = [](NvRuntimeHandle, NvStrSlice, NvStrSlice) -> int32_t { return NV_RUNTIME_OK; };
  mock_api.pair_disconnect = noop_i32;
  mock_api.pair_is_connected = [](NvRuntimeHandle) -> uint32_t { return 0u; };
  mock_api.last_error = [](uint8_t*, size_t) -> size_t { return 0u; };
  // An incomplete vtable (any NULL slot) is refused before `create` runs.
  CHECK(!nv::host::RuntimeSession::create(&mock_api).has_value());
  mock_api.set_paragraph_measurer = [](NvRuntimeHandle, NvRuntimeMeasureParagraphFn, NvRuntimeHitTestParagraphFn,
                                       void*) -> int32_t {
    return NV_RUNTIME_OK;
  };
  mock_api.set_props = [](NvRuntimeHandle, const NvMapEntry*, uint32_t, uint32_t*) -> int32_t {
    return NV_RUNTIME_UNSUPPORTED;
  };
  mock_api.drain_emitted_events = [](NvRuntimeHandle, NvEventBatch*) -> int32_t {
    return NV_RUNTIME_UNSUPPORTED;
  };
  mock_api.snapshot_state = [](NvRuntimeHandle, NvBufferSlice*) -> int32_t { return NV_RUNTIME_UNSUPPORTED; };
  mock_api.restore_state = [](NvRuntimeHandle, NvBufferSlice) -> int32_t { return NV_RUNTIME_UNSUPPORTED; };
  mock_api.apply_hot_patch = [](NvRuntimeHandle, NvBufferSlice, uint32_t*) -> int32_t {
    return NV_RUNTIME_UNSUPPORTED;
  };
  mock_api.resource_payload = [](NvRuntimeHandle, uint32_t, uint64_t*, NvBufferSlice*) -> int32_t {
    return NV_RUNTIME_NOT_FOUND;
  };
  mock_api.load_app_module = [](NvRuntimeHandle, NvStrSlice, uint32_t) -> int32_t { return NV_RUNTIME_IO; };
  mock_api.save_state_file = [](NvRuntimeHandle, NvStrSlice, uint32_t) -> int32_t { return NV_RUNTIME_NOT_FOUND; };
  mock_api.restore_state_file = [](NvRuntimeHandle, NvStrSlice, uint32_t) -> int32_t {
    return NV_RUNTIME_NOT_FOUND;
  };
  mock_api.clear_state_file = [](NvRuntimeHandle, NvStrSlice) -> int32_t { return NV_RUNTIME_OK; };
  mock_api.measure_surface = [](NvRuntimeHandle, const NvSizeConstraints*, uint32_t, NvSurfaceMeasure* out) -> int32_t {
    ++g_mock->measures;
    if (out != nullptr) *out = NvSurfaceMeasure{120.0f, 40.0f, 32.0f, 32.0f};
    return NV_RUNTIME_OK;
  };
  mock_api.set_intrinsic_size_invalidated_callback = [](NvRuntimeHandle, NvRuntimeIntrinsicSizeInvalidatedFn cb, void* ctx) -> int32_t {
    if (cb != nullptr) cb(ctx);
    return NV_RUNTIME_OK;
  };
  mock_api.save_frame0_file = [](NvRuntimeHandle, NvStrSlice, uint64_t, uint64_t) -> int32_t {
    ++g_mock->frame0_saves;
    return NV_RUNTIME_OK;
  };
  mock_api.boot_frame0_file = [](NvRuntimeHandle, NvStrSlice, uint64_t, uint64_t) -> int32_t {
    ++g_mock->frame0_file_boots;
    return NV_RUNTIME_NOT_FOUND;
  };
  mock_api.boot_frame0_bytes = [](NvRuntimeHandle, NvBufferSlice, uint64_t, uint64_t) -> int32_t {
    ++g_mock->frame0_bytes_boots;
    return NV_RUNTIME_NOT_FOUND;
  };
  mock_api.set_host_callbacks = [](NvRuntimeHandle, const NvHostCallbacks*) -> int32_t {
    ++g_mock->host_cb_sets;
    return NV_RUNTIME_OK;
  };
  mock_api.complete_host_request = [](NvRuntimeHandle, uint64_t, int32_t, NvBufferSlice) -> int32_t {
    ++g_mock->host_completes;
    return NV_RUNTIME_OK;
  };
  mock_api.push_host_event = [](NvRuntimeHandle, uint32_t, uint32_t, NvBufferSlice) -> int32_t {
    ++g_mock->host_pushes;
    return NV_RUNTIME_OK;
  };
  mock_api.publish_host_channel = [](NvRuntimeHandle, uint32_t, uint32_t, NvBufferSlice) -> int32_t {
    ++g_mock->host_channels;
    return NV_RUNTIME_OK;
  };
  mock_api.register_host_ops = [](NvInterfaceId, uint64_t, const void*, size_t) -> int32_t {
    ++g_mock->direct_reg;
    return NV_MOD_OK;
  };
  mock_api.unregister_host_ops = [](NvInterfaceId, uint64_t, const void*) -> uint32_t {
    ++g_mock->direct_unreg;
    return 1u;
  };
  mock_api.get_host_ops = [](NvInterfaceId, uint64_t, size_t) -> const void* { return nullptr; };
  mock_api.direct_async_done = [](void*, uint64_t, int32_t, const uint8_t*, size_t) {};
  mock_api.direct_event_emit = [](void*, NvSurfaceToken, NvHostServiceId, uint32_t, uint32_t, const uint8_t*,
                                  size_t) -> int32_t {
    ++g_mock->direct_emits;
    return NV_MOD_OK;
  };
  mock_api.direct_surface_token = [](NvRuntimeHandle, NvSurfaceToken* out) -> int32_t {
    if (out == nullptr) return NV_RUNTIME_INVALID_ARG;
    *out = NvSurfaceToken{1u, 7u};
    return NV_RUNTIME_OK;
  };
  mock_api.hit_test_painted = [](NvRuntimeHandle, float, float, uint32_t* out) -> int32_t {
    *out = 1u;
    return NV_RUNTIME_OK;
  };
  mock_api.module_load = [](NvStrSlice) -> NvModuleHandle { return nullptr; };
  mock_api.module_from_interface = [](NvGetInterfaceFn) -> NvModuleHandle { return nullptr; };
  mock_api.module_destroy = [](NvModuleHandle) {};
  mock_api.attach_module = [](NvRuntimeHandle, NvModuleHandle, NvStrSlice, NvBufferSlice) -> int32_t {
    return NV_RUNTIME_OK;
  };
  mock_api.module_reload = [](NvModuleHandle, NvStrSlice, uint32_t, NvBufferSlice) -> int32_t {
    return NV_RUNTIME_OK;
  };
  mock_api.load_app_module_symbol = [](NvRuntimeHandle, NvStrSlice, NvStrSlice, uint32_t) -> int32_t {
    return NV_RUNTIME_IO;
  };
  mock_api.focus_traverse = [](NvRuntimeHandle, uint32_t cur, uint8_t dir, uint32_t flags,
                               uint32_t* out_target, uint32_t* out_flags) -> int32_t {
    if (out_target == nullptr) return NV_RUNTIME_INVALID_ARG;
    *out_target = (cur == 0u && dir == NV_FOCUS_DIR_NEXT) ? 1u : 0u;
    if (out_flags != nullptr) {
      *out_flags = (flags & NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW) != 0u ? NV_FOCUS_TRAVERSE_OUT_SCROLLED : 0u;
    }
    return NV_RUNTIME_OK;
  };
  mock_api.dispatch_events_ex = [](NvRuntimeHandle, NvEventBatch, uint32_t* out_changed,
                                   uint32_t* out_disposition) -> int32_t {
    if (out_changed != nullptr) *out_changed = 1u;
    if (out_disposition != nullptr) {
      *out_disposition = NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT | NV_POINTER_OUTCOME_TARGETED |
                         NV_POINTER_OUTCOME_CLAIMED;
    }
    return NV_RUNTIME_OK;
  };
  mock_api.tick_ex = [](NvRuntimeHandle, float, uint64_t now_ms, NvTickOutcome* out) -> int32_t {
    if (out != nullptr) {
      out->changed = 1u;
      out->demand = NV_TICK_DEMAND_AFTER_MS;
      out->next_tick_ms = static_cast<uint32_t>(now_ms == 1000u ? 250u : 0u);
      out->flags = 0u;
    }
    return NV_RUNTIME_OK;
  };
  mock_api.notify_memory_pressure = [](NvRuntimeHandle, uint8_t level,
                                       NvMemoryTrimReport* out) -> int32_t {
    if (level < NV_MEMORY_PRESSURE_MODERATE || level > NV_MEMORY_PRESSURE_CRITICAL) {
      return NV_RUNTIME_INVALID_ARG;
    }
    if (out != nullptr) {
      out->participants_notified = 2u;
      out->_pad = 0u;
      out->bytes_freed = static_cast<uint64_t>(level) * 1024u;
      out->entries_evicted = 3u;
    }
    return NV_RUNTIME_OK;
  };

  mock_api.set_gesture_settings = [](NvRuntimeHandle, const NvGestureSettings* s) -> int32_t {
    g_mock->max_pointers = s == nullptr ? 0u : s->max_pointers;
    return NV_RUNTIME_OK;
  };
  mock_api.set_reduced_motion = [](NvRuntimeHandle, uint32_t) -> int32_t { return NV_RUNTIME_OK; };
  mock_api.add_tick_hook = [](NvRuntimeHandle, const NvTickHookVtable*, void*, uint64_t* out) -> int32_t {
    if (out != nullptr) *out = 1u;
    return NV_RUNTIME_OK;
  };
  mock_api.remove_tick_hook = [](NvRuntimeHandle, uint64_t) -> int32_t { return NV_RUNTIME_OK; };
  mock_api.set_leaf_measurer = [](NvRuntimeHandle, uint64_t, NvRuntimeMeasureLeafFn, void*) -> int32_t {
    return NV_RUNTIME_OK;
  };
  mock_api.set_compositor_anim_caps = [](NvRuntimeHandle, uint32_t) -> int32_t { return NV_RUNTIME_OK; };
  mock_api.invoke_host_service = [](NvRuntimeHandle, uint64_t, uint32_t, uint32_t, NvBufferSlice,
                                    uint8_t*, size_t, size_t* out_len, uint64_t* out_req_id,
                                    NvHostInvokeCompleteFn, void*) -> int32_t {
    if (out_len != nullptr) *out_len = 0u;
    if (out_req_id != nullptr) *out_req_id = 0u;
    return NV_HOST_OK;
  };
  mock_api.frame0_key = [](const NvFrame0Environment*, NvFrame0Key*) -> int32_t { return NV_RUNTIME_OK; };
  mock_api.cancel_host_request = [](NvRuntimeHandle, uint64_t, uint64_t) -> uint32_t { return 0u; };
  mock_api.set_host_event_callback = [](NvRuntimeHandle, NvHostEventCallbackFn, void*) -> int32_t {
    return NV_RUNTIME_OK;
  };
  mock_api.set_paragraph_placeholder_measurer = [](NvRuntimeHandle, NvRuntimeLayoutParagraphPlaceholdersFn,
                                                   void*) -> int32_t {
    return NV_RUNTIME_OK;
  };

  {
    auto sess = nv::host::RuntimeSession::create(&mock_api);
    CHECK(sess.has_value());
    if (!sess) return;
    auto wake_cb = [](void* ctx) { ++static_cast<MockState*>(ctx)->wake_fires; };
    CHECK(sess->set_wake_callback(wake_cb, &state) == NV_RUNTIME_OK);
    CHECK(state.wake_fires == 1);
    CHECK(sess->clear_wake_callback() == NV_RUNTIME_OK);
    // A native scroller says where it is in one call, and hears where the runtime has it.
    float at_x = -1.0f, at_y = -1.0f;
    CHECK(sess->scroll_to(1u, 12.0f, 900.0f, &at_x, &at_y) == NV_RUNTIME_OK);
    CHECK(at_x == 12.0f && at_y == 200.0f);
    CHECK(sess->scroll_to(1u, 12.0f, 900.0f) == NV_RUNTIME_OK);
    CHECK(state.scrolls == 2);
    {
      auto guard = sess->acquire_scene();
      CHECK(guard.has_value());
      CHECK(guard->active());
      CHECK((*guard)->frame_id() == 3u && (*guard)->is_live(1u) && (*guard)->has_table(1u, 0u));
      CHECK((*guard)->rect(1u)->width == 120.0f);

      // Move-ctor clears moved-from guard spans so no dangling std::span remains.
      nv::host::RuntimeSceneGuard moved(std::move(*guard));
      CHECK(!guard->active());
      CHECK(guard->reader().rows().empty() && guard->reader().rects().empty());
      CHECK(moved.active() && moved->frame_id() == 3u);

      // Move-assign + self-move safety.
      nv::host::RuntimeSceneGuard assigned(std::move(moved));
      CHECK(!moved.active() && moved.reader().rows().empty());
      nv::host::RuntimeSceneGuard* self_ptr = &assigned;
      assigned = std::move(*self_ptr);
      CHECK(assigned.active() && assigned->frame_id() == 3u);

      // Non-self move-assignment releases prior guard_a lock immediately and clears moved-from guard_b.
      auto guard_b = sess->acquire_scene();
      CHECK(guard_b.has_value() && guard_b->active());
      const int releases_before = state.releases;
      assigned = std::move(*guard_b);
      CHECK(state.releases == releases_before + 1);
      CHECK(!guard_b->active());
      CHECK(guard_b->reader().rows().empty() && guard_b->reader().rects().empty());
      CHECK(guard_b->raw().rows == nullptr && guard_b->raw().node_capacity == 0u);
      CHECK(assigned.active() && assigned->frame_id() == 3u);

      // Explicit release() clears raw_ and reader_ spans immediately.
      assigned.release();
      CHECK(!assigned.active());
      CHECK(assigned.reader().rows().empty() && assigned.reader().rects().empty());
      CHECK(assigned.raw().rows == nullptr && assigned.raw().node_capacity == 0u);
    }
    CHECK(state.acquires == 2 && state.releases == 2);

    // Misaligned slab pointer MUST be rejected by SceneReader::open() with MisalignedSlab.
    alignas(NvNodeRow) uint8_t unaligned_buf[sizeof(NvNodeRow) * 2u + 4u]{};
    NvSceneView misaligned = state.view;
    misaligned.rows = reinterpret_cast<const NvNodeRow*>(unaligned_buf + 1u);
    SceneError align_err = SceneError::None;
    CHECK(!nv::host::SceneReader::open(&misaligned, Key64{NV_RUNTIME_SCHEMA_HASH}, &align_err)
               .has_value());
    CHECK(align_err == SceneError::MisalignedSlab);
    // `moved_indices`: NULL with a count, or misaligned, is rejected the same way.
    NvSceneView moved = state.view;
    moved.moved_count = 2u;
    moved.moved_indices = nullptr;
    align_err = SceneError::None;
    CHECK(!nv::host::SceneReader::open(&moved, Key64{NV_RUNTIME_SCHEMA_HASH}, &align_err).has_value());
    CHECK(align_err == SceneError::NullSlab);
    moved.moved_indices = reinterpret_cast<const uint32_t*>(unaligned_buf + 1u);
    align_err = SceneError::None;
    CHECK(!nv::host::SceneReader::open(&moved, Key64{NV_RUNTIME_SCHEMA_HASH}, &align_err).has_value());
    CHECK(align_err == SceneError::MisalignedSlab);
    alignas(uint32_t) const std::array<uint32_t, 2> moved_ids = {1u, 1u};
    moved.moved_indices = moved_ids.data();
    CHECK(nv::host::SceneReader::open(&moved, Key64{NV_RUNTIME_SCHEMA_HASH}).has_value());

    // Invoke all 9 Runtime ABI v6 wrapper methods on `RuntimeSession`.
    NvSizeConstraints c{0.0f, 0.0f, 320.0f, 240.0f};
    NvSurfaceMeasure m{};
    CHECK(sess->measure_surface(c, NV_MEASURE_FLAG_DRY_RUN, &m) == NV_RUNTIME_OK);
    CHECK(m.width == 120.0f && m.height == 40.0f && m.first_baseline == 32.0f && m.last_baseline == 32.0f);
    CHECK(sess->measure_surface(c, NV_MEASURE_FLAG_DRY_RUN, nullptr) == NV_RUNTIME_INVALID_ARG);
    auto intrinsic_cb = [](void* ctx) { ++static_cast<MockState*>(ctx)->intrinsic_fires; };
    CHECK(sess->set_intrinsic_size_invalidated_callback(intrinsic_cb, &state) == NV_RUNTIME_OK);
    CHECK(state.intrinsic_fires == 1);
    CHECK(sess->clear_intrinsic_size_invalidated_callback() == NV_RUNTIME_OK);
    CHECK(sess->save_frame0_file("/tmp/mock_frame0.nv02", 1u, 2u) == NV_RUNTIME_OK);
    CHECK(sess->boot_frame0_file("/tmp/mock_frame0.nv02", 1u, 2u) == NV_RUNTIME_NOT_FOUND);
    const std::array<uint8_t, 4> payload = {1u, 2u, 3u, 4u};
    CHECK(sess->boot_frame0_bytes(payload, 1u, 2u) == NV_RUNTIME_NOT_FOUND);
    NvHostCallbacks hcb{};
    CHECK(sess->set_host_callbacks(&hcb) == NV_RUNTIME_OK);
    CHECK(sess->clear_host_callbacks() == NV_RUNTIME_OK);
    CHECK(sess->complete_host_request(7u, 0, payload) == NV_RUNTIME_OK);
    CHECK(sess->push_host_event(0x1001u, 3u, payload) == NV_RUNTIME_OK);
    CHECK(sess->publish_host_channel(9u, 1u, payload) == NV_RUNTIME_OK);
    bool ex_changed = false;
    uint32_t ex_disp = 0u;
    uint32_t ex_outcome = 0u;
    CHECK(sess->dispatch_events_ex(NvEventBatch{}, &ex_changed, &ex_disp, &ex_outcome) == NV_RUNTIME_OK);
    CHECK(ex_changed && ex_disp == NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT);
    CHECK(ex_outcome == (NV_POINTER_OUTCOME_TARGETED | NV_POINTER_OUTCOME_CLAIMED));
    NvTickOutcome tick_out{};
    CHECK(sess->tick_ex(0.016f, 1000u, &tick_out) == NV_RUNTIME_OK);
    CHECK(tick_out.changed == 1u && tick_out.demand == NV_TICK_DEMAND_AFTER_MS &&
          tick_out.next_tick_ms == 250u && tick_out.flags == 0u);
    CHECK(sess->tick_ex(0.016f, 1016u, nullptr) == NV_RUNTIME_OK);
    NvMemoryTrimReport trim_report{};
    CHECK(sess->notify_memory_pressure(NV_MEMORY_PRESSURE_BACKGROUND, &trim_report) == NV_RUNTIME_OK);
    CHECK(trim_report.participants_notified == 2u && trim_report.bytes_freed == 2048u &&
          trim_report.entries_evicted == 3u);
    CHECK(sess->notify_memory_pressure(NV_MEMORY_PRESSURE_CRITICAL, nullptr) == NV_RUNTIME_OK);
    const NvGestureSettings gesture{8.0f, 0.0f, 0u, 0u, 0.0f, 4u};
    CHECK(sess->set_gesture_settings(&gesture) == NV_RUNTIME_OK && state.max_pointers == 4u);
    CHECK(sess->set_gesture_settings(nullptr) == NV_RUNTIME_OK && state.max_pointers == 0u);
    CHECK(state.measures == 1 && state.frame0_saves == 1 && state.frame0_file_boots == 1 &&
          state.frame0_bytes_boots == 1 && state.host_cb_sets == 2 && state.host_completes == 1 &&
          state.host_pushes == 1 && state.host_channels == 1);

    // Invoke `focus_traverse` wrapper (valid call + scrolled flag + null out_target rejection).
    uint32_t focus_target = 0u;
    uint32_t focus_out_flags = 0u;
    CHECK(sess->focus_traverse(0u, NV_FOCUS_DIR_NEXT, NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW,
                               &focus_target, &focus_out_flags) == NV_RUNTIME_OK);
    CHECK(focus_target == 1u);
    CHECK(focus_out_flags == NV_FOCUS_TRAVERSE_OUT_SCROLLED);
    CHECK(sess->focus_traverse(0u, NV_FOCUS_DIR_NEXT, 0u, nullptr, &focus_out_flags) ==
          NV_RUNTIME_INVALID_ARG);

    // Corrupted view MUST release reader lock immediately instead of leaking!
    state.corrupt_view = true;
    SceneError err = SceneError::None;
    CHECK(!sess->acquire_scene(nullptr, &err).has_value());
    CHECK(err == SceneError::SchemaMismatch);
    CHECK(state.acquires == 3 && state.releases == 3);
  }
  CHECK(state.destroys == 1);
  g_mock = nullptr;
}

void test_scroll_snap_events() {
  nv::host::OwnedEvents evs;
  CHECK(evs.push_scroll_snap(2u, 9u, 61u, 320.0f, 0.0f, 960.0f, 200.0f, 3u));
  const auto dec = nv::host::OwnedEvents::decode_wire(evs.to_wire_bytes());
  CHECK(dec.has_value() && dec->size() == 1u);
  if (dec) {
    const NvEvent& e = dec->events()[0];
    CHECK(nv::host::is_scroll_event(e, NV_SCROLL_EVENT_SNAP) && e.surface == 2u && e.node == 9u && e.timestamp == 61u);
    CHECK(nv::host::event_payload_f32(e, 0u) == 320.0f && nv::host::event_payload_f32(e, 1u) == 0.0f &&
          nv::host::event_payload_f32(e, 2u) == 960.0f && nv::host::event_payload_f32(e, 3u) == 200.0f &&
          e.payload[4] == 3u);
  }
  const nv::host::EventFactory f{2u};
  const NvEvent snap = f.scroll_snap(9u, 320.0f, 0.0f, 960.0f, 200.0f, 4u);
  CHECK(nv::host::is_scroll_event(snap, NV_SCROLL_EVENT_SNAP) && snap.surface == 2u && snap.node == 9u);
  CHECK(nv::host::event_payload_f32(snap, 0u) == 320.0f && nv::host::event_payload_f32(snap, 1u) == 0.0f &&
        nv::host::event_payload_f32(snap, 2u) == 960.0f && nv::host::event_payload_f32(snap, 3u) == 200.0f &&
        snap.payload[4] == 4u);
  // Item-level snap solver: Center alignment, Proximity threshold, Always barrier, RTL Start/End flip.
  {
    const std::array<nv::host::ItemSnapSpan, 4> cards = {{
        {0.0f, 200.0f, NV_SCROLL_SNAP_ALIGN_CENTER, NV_SCROLL_SNAP_STOP_NORMAL, 0u},
        {220.0f, 200.0f, NV_SCROLL_SNAP_ALIGN_CENTER, NV_SCROLL_SNAP_STOP_ALWAYS, 1u},
        {440.0f, 200.0f, NV_SCROLL_SNAP_ALIGN_CENTER, NV_SCROLL_SNAP_STOP_NORMAL, 2u},
        {660.0f, 200.0f, NV_SCROLL_SNAP_ALIGN_CENTER, NV_SCROLL_SNAP_STOP_NORMAL, 3u},
    }};
    auto emit_cards = [&](auto&& fn) noexcept {
      for (const auto& c : cards) fn(c);
    };
    // Fast fling from 0 past card 1 (Always) toward card 3 must stop at card 1 (center = 320 - 150 = 170).
    const nv::host::ItemSnapAxisParams p_always{0.0f, 560.0f, 1200.0f, 300.0f, 0.0f, 560.0f, 0.0f, 0.0f,
                                                NV_SCROLL_SNAP_STRICTNESS_MANDATORY, false};
    const auto r_always = nv::host::resolve_item_snap_axis(p_always, emit_cards);
    CHECK(r_always.has_value() && r_always->item_index == 1u && std::abs(r_always->offset - 170.0f) < 0.01f);

    // Proximity miss: midpoint between 170 and 390 is 280 (dist = 110 > 300*0.30 = 90) -> nullopt.
    const nv::host::ItemSnapAxisParams p_prox{280.0f, 280.0f, 0.0f, 300.0f, 0.0f, 560.0f, 0.0f, 0.0f,
                                              NV_SCROLL_SNAP_STRICTNESS_PROXIMITY, false};
    CHECK(!nv::host::resolve_item_snap_axis(p_prox, emit_cards).has_value());

    // RTL Start aligns item right edge with snapport end (viewport - pad_end).
    const auto rtl_off = nv::host::item_snap_offset(200.0f, 100.0f, NV_SCROLL_SNAP_ALIGN_START, 300.0f, 0.0f, 500.0f,
                                                    0.0f, 20.0f, true);
    CHECK(rtl_off.has_value() && std::abs(*rtl_off - 20.0f) < 0.01f);
  }
  const NvEvent prep = f.scroll_prepare(9u, 0.0f, 600.0f, 400.0f, 900.0f);
  CHECK(nv::host::is_scroll_event(prep, NV_SCROLL_EVENT_PREPARE) && prep.surface == 2u && prep.node == 9u);
  CHECK(nv::host::event_payload_f32(prep, 0u) == 0.0f && nv::host::event_payload_f32(prep, 1u) == 600.0f &&
        nv::host::event_payload_f32(prep, 2u) == 400.0f && nv::host::event_payload_f32(prep, 3u) == 900.0f);
  const auto p1 = nv::host::paging_snap_target(NV_SCROLL_AXES_HORIZONTAL, 210.0f, 50.0f, 300.0f, 200.0f, 900.0f, 200.0f);
  CHECK(p1.x == 300.0f && p1.y == 50.0f);
  const auto p2 = nv::host::paging_snap_target(NV_SCROLL_AXES_VERTICAL, 10.0f, 120.0f, 300.0f, 200.0f, 300.0f, 500.0f);
  CHECK(p2.x == 10.0f && p2.y == 200.0f);
  const auto p3 = nv::host::paging_snap_target(NV_SCROLL_AXES_VERTICAL, 0.0f, 310.0f, 300.0f, 200.0f, 300.0f, 500.0f);
  CHECK(p3.y == 300.0f);  // clamped to max_scroll = 500 - 200

  // PendingScrollQueue coalesces per node_id, supports contains()/take_into(), and enforces kMaxDrains.
  static_assert(nv::host::PendingScrollQueue::kMaxDrains == 2);
  nv::host::PendingScrollQueue q;
  CHECK(q.empty() && !q.contains(5u));
  q.push(nv::host::PendingScroll{0u, 1.0f, 2.0f, 0.0f, 0.0f});  // ignores node 0
  CHECK(q.empty());
  q.push(nv::host::PendingScroll{5u, 10.0f, 20.0f, 100.0f, 500.0f});
  q.push(nv::host::PendingScroll{7u, 1.0f, 2.0f, 100.0f, 500.0f});
  q.push(nv::host::PendingScroll{5u, 30.0f, 40.0f, 100.0f, 500.0f});  // coalesces node 5
  CHECK(q.contains(5u) && q.contains(7u));
  q.erase(7u);
  CHECK(q.contains(5u) && !q.contains(7u));
  std::vector<nv::host::PendingScroll> scratch;
  q.take_into(scratch);
  CHECK(q.empty() && !q.contains(5u) && scratch.size() == 1u && scratch[0].node_id == 5u && scratch[0].x == 30.0f &&
        scratch[0].y == 40.0f);

  // scroll_prepare_rect projects ahead along allowed axes and returns false at boundaries/invalid inputs.
  nv::host::ScrollPrepareRect rect{};
  CHECK(nv::host::scroll_prepare_rect(NV_SCROLL_AXES_VERTICAL, 0.0f, 200.0f, 300.0f, 200.0f, 300.0f, 2000.0f, 0.0f,
                                      120.0f, rect));
  CHECK(rect.x == 0.0f && rect.y == 200.0f && rect.width == 300.0f && rect.height == 560.0f);
  CHECK(nv::host::scroll_prepare_rect(NV_SCROLL_AXES_VERTICAL, 0.0f, 500.0f, 300.0f, 200.0f, 300.0f, 2000.0f, 0.0f,
                                      -120.0f, rect));
  CHECK(rect.x == 0.0f && rect.y == 140.0f && rect.width == 300.0f && rect.height == 560.0f);
  CHECK(!nv::host::scroll_prepare_rect(NV_SCROLL_AXES_VERTICAL, 0.0f, 1800.0f, 300.0f, 200.0f, 300.0f, 2000.0f, 0.0f,
                                       120.0f, rect));
  CHECK(!nv::host::scroll_prepare_rect(NV_SCROLL_AXES_VERTICAL, 0.0f, 0.0f, 300.0f, 200.0f, 300.0f, 2000.0f, 0.0f,
                                       -120.0f, rect));
  CHECK(!nv::host::scroll_prepare_rect(NV_SCROLL_AXES_HORIZONTAL, 0.0f, 200.0f, 300.0f, 200.0f, 300.0f, 2000.0f, 0.0f,
                                       120.0f, rect));
  CHECK(!nv::host::scroll_prepare_rect(NV_SCROLL_AXES_VERTICAL, 0.0f, 200.0f, 0.0f, 200.0f, 300.0f, 2000.0f, 0.0f,
                                       120.0f, rect));
  CHECK(!nv::host::scroll_prepare_rect(NV_SCROLL_AXES_VERTICAL, 0.0f, 200.0f, 300.0f, 200.0f, 300.0f, 200.0f, 0.0f,
                                       120.0f, rect));
}

}  // namespace

int main() {
  test_scene_reader_and_session_mock();
  test_scroll_snap_events();
  if (g_failures != 0) {
    fprintf(stderr, "nv_host_session_mock_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nv_host_session_mock_test: ok\n");
  return 0;
}
