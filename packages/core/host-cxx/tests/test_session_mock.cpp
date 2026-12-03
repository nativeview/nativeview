// C++20 suite: `RuntimeSession` / `RuntimeSceneGuard` over a mocked `NveRuntimeApi` (scene
// acquire / release pairing, corrupt views, wake / intrinsic / measure callbacks, Frame-0, host
// and Direct channels), without `libnve_runtime`.
#include <array>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <optional>
#include <span>
#include <string_view>
#include <vector>

#include "nve/host/runtime_session.hpp"
#include "nve/host/scene_reader.hpp"
#include "check.h"
#include "scene_fixture.hpp"

namespace {

using nve::host::Key64;
using nve::host::SceneError;
using nve::host::SceneReader;
using nve::host::test_fixture::kSchema;

void test_scene_reader_and_session_mock() {
  struct MockState {
    int acquires = 0;
    int releases = 0;
    int destroys = 0;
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
    bool corrupt_view = false;
    NveSceneView view{};
  };
  static MockState* g_mock = nullptr;
  MockState state{};
  g_mock = &state;

  const std::array<NveNodeRow, 2> rows = {
      NveNodeRow{{0u, 0u, 0u, 0u}, 0u, 0u, 0u, 0u, 0xFFu, 0u, 0u},
      NveNodeRow{{1u, 0u, 0u, 0u}, 0u, 0u, 0u, 1u, 0u, 0u, static_cast<uint8_t>(NVE_NODE_ROW_FLAG_LIVE)},
  };
  const std::array<NveLayoutRect, 2> rects = {
      NveLayoutRect{0.0f, 0.0f, 0.0f, 0.0f},
      NveLayoutRect{10.0f, 20.0f, 120.0f, 40.0f},
  };
  nve::host::SceneFactsTable facts{.top_layer_states = {NVE_TOP_LAYER_STATE_NONE, NVE_TOP_LAYER_STATE_NONE},
                                   .box_kinds = {NVE_BOX_KIND_BOX, NVE_BOX_KIND_BOX}};
  state.view = NveSceneView{};
  state.view.schema_hash = NVE_RUNTIME_SCHEMA_HASH;
  state.view.frame_id = 3u;
  state.view.node_capacity = 2u;
  state.view.rows = rows.data();
  state.view.rects = rects.data();
  facts.bind(state.view);

  auto noop_i32 = [](NveRuntimeHandle) -> int32_t { return NVE_RUNTIME_OK; };
  NveRuntimeApi mock_api{};
  mock_api.abi_version = NVE_RUNTIME_ABI_VERSION;
  mock_api.struct_size = static_cast<uint32_t>(sizeof(NveRuntimeApi));
  mock_api.schema_hash = NVE_RUNTIME_SCHEMA_HASH;
  mock_api.create = [](const NveRuntimeConfig*) -> NveRuntimeHandle { return g_mock; };
  mock_api.destroy = [](NveRuntimeHandle) { ++g_mock->destroys; };
  mock_api.set_wake_callback = [](NveRuntimeHandle, NveRuntimeWakeFn cb, void* ctx) -> int32_t {
    if (cb != nullptr) cb(ctx);
    return NVE_RUNTIME_OK;
  };
  mock_api.set_viewport = [](NveRuntimeHandle, float, float, float) -> int32_t { return NVE_RUNTIME_OK; };
  mock_api.attach_app_interface = [](NveRuntimeHandle, NveGetInterfaceFn) -> int32_t { return NVE_RUNTIME_OK; };
  mock_api.submit_nve2 = [](NveRuntimeHandle, NveBufferSlice) -> int32_t { return NVE_RUNTIME_OK; };
  mock_api.tick = [](NveRuntimeHandle, float, uint32_t* c) -> int32_t {
    if (c != nullptr) *c = 0u;
    return NVE_RUNTIME_OK;
  };
  mock_api.dispatch_events = [](NveRuntimeHandle, NveEventBatch, uint32_t*) -> int32_t { return NVE_RUNTIME_OK; };
  mock_api.hit_test = [](NveRuntimeHandle, float, float, uint32_t* out) -> int32_t {
    *out = 1u;
    return NVE_RUNTIME_OK;
  };
  mock_api.scroll_by = [](NveRuntimeHandle, uint32_t, float, float, float*, float*) -> int32_t {
    return NVE_RUNTIME_OK;
  };
  mock_api.scene_acquire = [](NveRuntimeHandle, NveSceneView* out) -> int32_t {
    ++g_mock->acquires;
    *out = g_mock->view;
    if (g_mock->corrupt_view) out->schema_hash ^= 1ULL;
    return NVE_RUNTIME_OK;
  };
  mock_api.scene_release = [](NveRuntimeHandle) -> int32_t {
    ++g_mock->releases;
    return NVE_RUNTIME_OK;
  };
  mock_api.get_metrics = [](NveRuntimeHandle, NveRuntimeMetrics* m) -> int32_t {
    *m = NveRuntimeMetrics{};
    return NVE_RUNTIME_OK;
  };
  mock_api.pair_connect = [](NveRuntimeHandle, NveStrSlice, NveStrSlice) -> int32_t { return NVE_RUNTIME_OK; };
  mock_api.pair_disconnect = noop_i32;
  mock_api.pair_is_connected = [](NveRuntimeHandle) -> uint32_t { return 0u; };
  mock_api.last_error = [](uint8_t*, size_t) -> size_t { return 0u; };
  // An incomplete vtable (any NULL slot) is refused before `create` runs.
  CHECK(!nve::host::RuntimeSession::create(&mock_api).has_value());
  mock_api.set_paragraph_measurer = [](NveRuntimeHandle, NveRuntimeMeasureParagraphFn, NveRuntimeHitTestParagraphFn,
                                       void*) -> int32_t {
    return NVE_RUNTIME_OK;
  };
  mock_api.set_props = [](NveRuntimeHandle, const NveMapEntry*, uint32_t, uint32_t*) -> int32_t {
    return NVE_RUNTIME_UNSUPPORTED;
  };
  mock_api.drain_emitted_events = [](NveRuntimeHandle, NveEventBatch*) -> int32_t {
    return NVE_RUNTIME_UNSUPPORTED;
  };
  mock_api.snapshot_state = [](NveRuntimeHandle, NveBufferSlice*) -> int32_t { return NVE_RUNTIME_UNSUPPORTED; };
  mock_api.restore_state = [](NveRuntimeHandle, NveBufferSlice) -> int32_t { return NVE_RUNTIME_UNSUPPORTED; };
  mock_api.apply_hot_patch = [](NveRuntimeHandle, NveBufferSlice, uint32_t*) -> int32_t {
    return NVE_RUNTIME_UNSUPPORTED;
  };
  mock_api.resource_payload = [](NveRuntimeHandle, uint32_t, uint64_t*, NveBufferSlice*) -> int32_t {
    return NVE_RUNTIME_NOT_FOUND;
  };
  mock_api.load_app_module = [](NveRuntimeHandle, NveStrSlice, uint32_t) -> int32_t { return NVE_RUNTIME_IO; };
  mock_api.save_state_file = [](NveRuntimeHandle, NveStrSlice, uint32_t) -> int32_t { return NVE_RUNTIME_NOT_FOUND; };
  mock_api.restore_state_file = [](NveRuntimeHandle, NveStrSlice, uint32_t) -> int32_t {
    return NVE_RUNTIME_NOT_FOUND;
  };
  mock_api.clear_state_file = [](NveRuntimeHandle, NveStrSlice) -> int32_t { return NVE_RUNTIME_OK; };
  mock_api.measure_surface = [](NveRuntimeHandle, const NveSizeConstraints*, uint32_t, NveSurfaceMeasure* out) -> int32_t {
    ++g_mock->measures;
    if (out != nullptr) *out = NveSurfaceMeasure{120.0f, 40.0f, 32.0f, 32.0f};
    return NVE_RUNTIME_OK;
  };
  mock_api.set_intrinsic_size_invalidated_callback = [](NveRuntimeHandle, NveRuntimeIntrinsicSizeInvalidatedFn cb, void* ctx) -> int32_t {
    if (cb != nullptr) cb(ctx);
    return NVE_RUNTIME_OK;
  };
  mock_api.save_frame0_file = [](NveRuntimeHandle, NveStrSlice, uint64_t, uint64_t) -> int32_t {
    ++g_mock->frame0_saves;
    return NVE_RUNTIME_OK;
  };
  mock_api.boot_frame0_file = [](NveRuntimeHandle, NveStrSlice, uint64_t, uint64_t) -> int32_t {
    ++g_mock->frame0_file_boots;
    return NVE_RUNTIME_NOT_FOUND;
  };
  mock_api.boot_frame0_bytes = [](NveRuntimeHandle, NveBufferSlice, uint64_t, uint64_t) -> int32_t {
    ++g_mock->frame0_bytes_boots;
    return NVE_RUNTIME_NOT_FOUND;
  };
  mock_api.set_host_callbacks = [](NveRuntimeHandle, const NveHostCallbacks*) -> int32_t {
    ++g_mock->host_cb_sets;
    return NVE_RUNTIME_OK;
  };
  mock_api.complete_host_request = [](NveRuntimeHandle, uint64_t, int32_t, NveBufferSlice) -> int32_t {
    ++g_mock->host_completes;
    return NVE_RUNTIME_OK;
  };
  mock_api.push_host_event = [](NveRuntimeHandle, uint32_t, uint32_t, NveBufferSlice) -> int32_t {
    ++g_mock->host_pushes;
    return NVE_RUNTIME_OK;
  };
  mock_api.publish_host_channel = [](NveRuntimeHandle, uint32_t, uint32_t, NveBufferSlice) -> int32_t {
    ++g_mock->host_channels;
    return NVE_RUNTIME_OK;
  };
  mock_api.register_host_ops = [](NveInterfaceId, uint64_t, const void*, size_t) -> int32_t {
    ++g_mock->direct_reg;
    return NVE_MOD_OK;
  };
  mock_api.unregister_host_ops = [](NveInterfaceId, uint64_t, const void*) -> uint32_t {
    ++g_mock->direct_unreg;
    return 1u;
  };
  mock_api.get_host_ops = [](NveInterfaceId, uint64_t, size_t) -> const void* { return nullptr; };
  mock_api.direct_async_done = [](void*, uint64_t, int32_t, const uint8_t*, size_t) {};
  mock_api.direct_event_emit = [](void*, NveSurfaceToken, NveHostServiceId, uint32_t, uint32_t, const uint8_t*,
                                  size_t) -> int32_t {
    ++g_mock->direct_emits;
    return NVE_MOD_OK;
  };
  mock_api.direct_surface_token = [](NveRuntimeHandle, NveSurfaceToken* out) -> int32_t {
    if (out == nullptr) return NVE_RUNTIME_INVALID_ARG;
    *out = NveSurfaceToken{1u, 7u};
    return NVE_RUNTIME_OK;
  };
  mock_api.hit_test_painted = [](NveRuntimeHandle, float, float, uint32_t* out) -> int32_t {
    *out = 1u;
    return NVE_RUNTIME_OK;
  };
  mock_api.module_load = [](NveStrSlice) -> NveModuleHandle { return nullptr; };
  mock_api.module_from_interface = [](NveGetInterfaceFn) -> NveModuleHandle { return nullptr; };
  mock_api.module_destroy = [](NveModuleHandle) {};
  mock_api.attach_module = [](NveRuntimeHandle, NveModuleHandle, NveStrSlice, NveBufferSlice) -> int32_t {
    return NVE_RUNTIME_OK;
  };
  mock_api.module_reload = [](NveModuleHandle, NveStrSlice, uint32_t) -> int32_t {
    return NVE_RUNTIME_OK;
  };
  mock_api.load_app_module_symbol = [](NveRuntimeHandle, NveStrSlice, NveStrSlice, uint32_t) -> int32_t {
    return NVE_RUNTIME_IO;
  };

  {
    auto sess = nve::host::RuntimeSession::create(&mock_api);
    CHECK(sess.has_value());
    if (!sess) return;
    auto wake_cb = [](void* ctx) { ++static_cast<MockState*>(ctx)->wake_fires; };
    CHECK(sess->set_wake_callback(wake_cb, &state) == NVE_RUNTIME_OK);
    CHECK(state.wake_fires == 1);
    CHECK(sess->clear_wake_callback() == NVE_RUNTIME_OK);
    {
      auto guard = sess->acquire_scene();
      CHECK(guard.has_value());
      CHECK(guard->active());
      CHECK((*guard)->frame_id() == 3u && (*guard)->is_live(1u) && (*guard)->has_table(1u, 0u));
      CHECK((*guard)->rect(1u)->width == 120.0f);

      // Move-ctor clears moved-from guard spans so no dangling std::span remains.
      nve::host::RuntimeSceneGuard moved(std::move(*guard));
      CHECK(!guard->active());
      CHECK(guard->reader().rows().empty() && guard->reader().rects().empty());
      CHECK(moved.active() && moved->frame_id() == 3u);

      // Move-assign + self-move safety.
      nve::host::RuntimeSceneGuard assigned(std::move(moved));
      CHECK(!moved.active() && moved.reader().rows().empty());
      nve::host::RuntimeSceneGuard* self_ptr = &assigned;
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
    alignas(NveNodeRow) uint8_t unaligned_buf[sizeof(NveNodeRow) * 2u + 4u]{};
    NveSceneView misaligned = state.view;
    misaligned.rows = reinterpret_cast<const NveNodeRow*>(unaligned_buf + 1u);
    SceneError align_err = SceneError::None;
    CHECK(!nve::host::SceneReader::open(&misaligned, Key64{NVE_RUNTIME_SCHEMA_HASH}, &align_err)
               .has_value());
    CHECK(align_err == SceneError::MisalignedSlab);
    // `moved_indices`: NULL with a count, or misaligned, is rejected the same way.
    NveSceneView moved = state.view;
    moved.moved_count = 2u;
    moved.moved_indices = nullptr;
    align_err = SceneError::None;
    CHECK(!nve::host::SceneReader::open(&moved, Key64{NVE_RUNTIME_SCHEMA_HASH}, &align_err).has_value());
    CHECK(align_err == SceneError::NullSlab);
    moved.moved_indices = reinterpret_cast<const uint32_t*>(unaligned_buf + 1u);
    align_err = SceneError::None;
    CHECK(!nve::host::SceneReader::open(&moved, Key64{NVE_RUNTIME_SCHEMA_HASH}, &align_err).has_value());
    CHECK(align_err == SceneError::MisalignedSlab);
    alignas(uint32_t) const std::array<uint32_t, 2> moved_ids = {1u, 1u};
    moved.moved_indices = moved_ids.data();
    CHECK(nve::host::SceneReader::open(&moved, Key64{NVE_RUNTIME_SCHEMA_HASH}).has_value());

    // Invoke all 9 Runtime ABI v6 wrapper methods on `RuntimeSession`.
    NveSizeConstraints c{0.0f, 0.0f, 320.0f, 240.0f};
    NveSurfaceMeasure m{};
    CHECK(sess->measure_surface(c, NVE_MEASURE_FLAG_DRY_RUN, &m) == NVE_RUNTIME_OK);
    CHECK(m.width == 120.0f && m.height == 40.0f && m.first_baseline == 32.0f && m.last_baseline == 32.0f);
    CHECK(sess->measure_surface(c, NVE_MEASURE_FLAG_DRY_RUN, nullptr) == NVE_RUNTIME_INVALID_ARG);
    auto intrinsic_cb = [](void* ctx) { ++static_cast<MockState*>(ctx)->intrinsic_fires; };
    CHECK(sess->set_intrinsic_size_invalidated_callback(intrinsic_cb, &state) == NVE_RUNTIME_OK);
    CHECK(state.intrinsic_fires == 1);
    CHECK(sess->clear_intrinsic_size_invalidated_callback() == NVE_RUNTIME_OK);
    CHECK(sess->save_frame0_file("/tmp/mock_frame0.nve2", 1u, 2u) == NVE_RUNTIME_OK);
    CHECK(sess->boot_frame0_file("/tmp/mock_frame0.nve2", 1u, 2u) == NVE_RUNTIME_NOT_FOUND);
    const std::array<uint8_t, 4> payload = {1u, 2u, 3u, 4u};
    CHECK(sess->boot_frame0_bytes(payload, 1u, 2u) == NVE_RUNTIME_NOT_FOUND);
    NveHostCallbacks hcb{};
    CHECK(sess->set_host_callbacks(&hcb) == NVE_RUNTIME_OK);
    CHECK(sess->clear_host_callbacks() == NVE_RUNTIME_OK);
    CHECK(sess->complete_host_request(7u, 0, payload) == NVE_RUNTIME_OK);
    CHECK(sess->push_host_event(0x1001u, 3u, payload) == NVE_RUNTIME_OK);
    CHECK(sess->publish_host_channel(9u, 1u, payload) == NVE_RUNTIME_OK);
    CHECK(state.measures == 1 && state.frame0_saves == 1 && state.frame0_file_boots == 1 &&
          state.frame0_bytes_boots == 1 && state.host_cb_sets == 2 && state.host_completes == 1 &&
          state.host_pushes == 1 && state.host_channels == 1);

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

}  // namespace

int main() {
  test_scene_reader_and_session_mock();
  if (g_failures != 0) {
    fprintf(stderr, "nve_host_session_mock_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nve_host_session_mock_test: ok\n");
  return 0;
}
