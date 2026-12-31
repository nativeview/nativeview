// Unit tests for `nv/host/leaf_measure.hpp`: row decoding, bounds checks, NaN/negative
// sanitization, padding/border subtraction, available-space modes, and text measurement helper.
#include <nv/host/leaf_measure.hpp>
#include <nv/host/detail/leaf_measurer_binder.hpp>

#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <limits>
#include <memory>
#include <string_view>
#include <unordered_map>
#include <utility>

namespace {

int g_failures = 0;

void expect_true(bool cond, const char* msg, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL leaf_measure.cpp:%d: %s\n", line, msg);
    ++g_failures;
  }
}

void expect_near(float actual, float expected, const char* msg, int line) {
  if (!std::isfinite(actual) || std::fabs(actual - expected) > 1e-4f) {
    std::fprintf(stderr, "FAIL leaf_measure.cpp:%d: %s (got %.4f, want %.4f)\n", line, msg, actual, expected);
    ++g_failures;
  }
}

#define EXPECT_TRUE(c) expect_true((c), #c, __LINE__)
#define EXPECT_NEAR(a, e) expect_near((a), (e), #a " == " #e, __LINE__)

NvLeafMeasureInput base_input() noexcept {
  NvLeafMeasureInput in{};
  in.known_width = std::numeric_limits<float>::quiet_NaN();
  in.known_height = std::numeric_limits<float>::quiet_NaN();
  in.avail_width = 0.0f;
  in.avail_height = 0.0f;
  in.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  in.avail_height_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  return in;
}

NvFieldSpec make_spec(uint8_t word, uint8_t shift, uint8_t bits) noexcept {
  NvFieldSpec s{};
  s.word = word;
  s.shift = shift;
  s.bits = bits;
  return s;
}

void test_row_bits_and_str_bounds() {
  const uint32_t words[4] = {0x0000'00A5u, 3u, 5u, 0xFFFF'FFFEu};
  const char slab[] = "abcHelloXYZ";
  NvLeafMeasureInput in = base_input();
  in.row_words = words;
  in.row_word_count = 4u;
  in.text_slab = NvStrSlice{reinterpret_cast<const uint8_t*>(slab), sizeof(slab) - 1u};

  const NvFieldSpec bits_ok = make_spec(0u, 0u, 8u);
  const NvFieldSpec bits_oob = make_spec(4u, 0u, 8u);
  EXPECT_TRUE(nv::host::leaf_row_bits(in, bits_ok, 99u) == 0xA5u);
  EXPECT_TRUE(nv::host::leaf_row_bits(in, bits_oob, 99u) == 99u);

  const NvFieldSpec str_ok = make_spec(1u, 0u, 32u);
  EXPECT_TRUE(nv::host::leaf_row_str(in, str_ok) == "Hello");

  // Missing second word for Str (`spec.word + 1 >= row_word_count`).
  const NvFieldSpec str_tail = make_spec(3u, 0u, 32u);
  EXPECT_TRUE(nv::host::leaf_row_str(in, str_tail).empty());

  // Integer-overflow-resistant offset + len bounds check (`off + len` wraps uint32).
  const uint32_t wrap_words[2] = {10u, 0xFFFF'FFFCu};
  in.row_words = wrap_words;
  in.row_word_count = 2u;
  const NvFieldSpec str_wrap = make_spec(0u, 0u, 32u);
  EXPECT_TRUE(nv::host::leaf_row_str(in, str_wrap).empty());

  // Null row_words and null text_slab return safe fallbacks.
  NvLeafMeasureInput empty = base_input();
  EXPECT_TRUE(nv::host::leaf_row_bits(empty, bits_ok, 7u) == 7u);
  EXPECT_TRUE(nv::host::leaf_row_str(empty, str_ok).empty());
}

void test_fixed_box_and_clamped_box_modes() {
  const float nan = std::numeric_limits<float>::quiet_NaN();
  const float inf = std::numeric_limits<float>::infinity();
  float w = -1.0f;
  float h = -1.0f;

  // Visual children defer measurement (`return false`).
  NvLeafMeasureInput with_children = base_input();
  with_children.flags = NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN;
  EXPECT_TRUE(!nv::host::leaf_measure_fixed_box(with_children, 44.0f, 24.0f, w, h));
  EXPECT_TRUE(!nv::host::leaf_measure_clamped_box(with_children, 180.0f, 36.0f, 64.0f, w, h));

  // Fixed box subtracts padding + 2*border, clamps to 0, and honors known dimensions.
  NvLeafMeasureInput fixed = base_input();
  fixed.padding_x = 8.0f;
  fixed.padding_y = 4.0f;
  fixed.border_width = 2.0f;
  EXPECT_TRUE(nv::host::leaf_measure_fixed_box(fixed, 44.0f, 24.0f, w, h));
  EXPECT_NEAR(w, 32.0f);  // 44 - (8 + 4)
  EXPECT_NEAR(h, 16.0f);  // 24 - (4 + 4)

  // Negative/NaN padding, border, and known dimensions sanitize cleanly to 0.
  fixed.padding_x = nan;
  fixed.padding_y = -10.0f;
  fixed.border_width = inf;
  fixed.known_width = -5.0f;
  fixed.known_height = 50.0f;
  EXPECT_TRUE(nv::host::leaf_measure_fixed_box(fixed, 44.0f, 24.0f, w, h));
  EXPECT_NEAR(w, 0.0f);
  EXPECT_NEAR(h, 50.0f);

  // Clamped box across MaxContent / Definite / MinContent + negative/NaN avail_width.
  NvLeafMeasureInput clamped = base_input();
  clamped.padding_x = 10.0f;
  clamped.border_width = 1.0f;  // inset_x = 12
  clamped.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  EXPECT_TRUE(nv::host::leaf_measure_clamped_box(clamped, 180.0f, 36.0f, 64.0f, w, h));
  EXPECT_NEAR(w, 168.0f);  // 180 - 12
  EXPECT_NEAR(h, 34.0f);   // 36 - 2

  clamped.avail_width_kind = NV_AVAIL_SPACE_DEFINITE;
  clamped.avail_width = 100.0f;
  EXPECT_TRUE(nv::host::leaf_measure_clamped_box(clamped, 180.0f, 36.0f, 64.0f, w, h));
  EXPECT_NEAR(w, 100.0f);

  clamped.avail_width = nan;
  EXPECT_TRUE(nv::host::leaf_measure_clamped_box(clamped, 180.0f, 36.0f, 64.0f, w, h));
  EXPECT_NEAR(w, 0.0f);

  clamped.avail_width_kind = NV_AVAIL_SPACE_MIN_CONTENT;
  EXPECT_TRUE(nv::host::leaf_measure_clamped_box(clamped, 180.0f, 36.0f, 64.0f, w, h));
  EXPECT_NEAR(w, 52.0f);  // 64 - 12
}

struct MockMeasureCtx {
  int calls = 0;
  float return_w = 0.0f;
  float return_h = 0.0f;
  float last_font_size = 0.0f;
  uint16_t last_weight = 0u;
  size_t last_len = 0u;
};

void mock_measure_text(void* ctx, NvStrSlice text, float font_size, uint16_t font_weight,
                       float /*max_width*/, float* out_w, float* out_h) {
  auto* m = static_cast<MockMeasureCtx*>(ctx);
  ++m->calls;
  m->last_font_size = font_size;
  m->last_weight = font_weight;
  m->last_len = text.len;
  *out_w = m->return_w;
  *out_h = m->return_h;
}

void test_leaf_measure_text_helper() {
  NvLeafMeasureInput in = base_input();
  float w = 99.0f;
  float h = 99.0f;

  // Null callback resets outputs to 0.
  nv::host::leaf_measure_text(in, "abc", 14.0f, 400u, 200.0f, w, h);
  EXPECT_NEAR(w, 0.0f);
  EXPECT_NEAR(h, 0.0f);

  MockMeasureCtx ctx{};
  ctx.return_w = 42.5f;
  ctx.return_h = 18.0f;
  in.measure_text = &mock_measure_text;
  in.measure_text_ctx = &ctx;

  // Empty text skips callback and returns 0.
  nv::host::leaf_measure_text(in, "", 14.0f, 400u, 200.0f, w, h);
  EXPECT_TRUE(ctx.calls == 0);
  EXPECT_NEAR(w, 0.0f);
  EXPECT_NEAR(h, 0.0f);

  // Normal measurement forwards arguments and returns dimensions.
  nv::host::leaf_measure_text(in, "Submit", 15.0f, 600u, 200.0f, w, h);
  EXPECT_TRUE(ctx.calls == 1);
  EXPECT_TRUE(ctx.last_len == 6u);
  EXPECT_NEAR(ctx.last_font_size, 15.0f);
  EXPECT_TRUE(ctx.last_weight == 600u);
  EXPECT_NEAR(w, 42.5f);
  EXPECT_NEAR(h, 18.0f);

  // Non-finite/negative callback results sanitize to 0.
  ctx.return_w = -3.0f;
  ctx.return_h = std::numeric_limits<float>::quiet_NaN();
  nv::host::leaf_measure_text(in, "Bad", 14.0f, 400u, 200.0f, w, h);
  EXPECT_NEAR(w, 0.0f);
  EXPECT_NEAR(h, 0.0f);
}

struct BinderMockRuntime {
  struct Bound {
    NvRuntimeMeasureLeafFn fn = nullptr;
    void* ctx = nullptr;
  };
  std::unordered_map<uint64_t, Bound> bound;
  int set_calls = 0;
  int clear_calls = 0;
  bool fail_set = false;
  bool fail_clear = false;
  bool* destroyed_flag_to_check = nullptr;
  bool saw_owner_alive_during_swap = true;
};

static BinderMockRuntime* g_binder_mock = nullptr;

NvRuntimeApi make_binder_mock_api() {
  auto ok = [](NvRuntimeHandle) -> int32_t { return NV_RUNTIME_OK; };
  NvRuntimeApi api{};
  api.abi_version = NV_RUNTIME_ABI_VERSION;
  api.struct_size = static_cast<uint32_t>(sizeof(NvRuntimeApi));
  api.schema_hash = NV_RUNTIME_SCHEMA_HASH;
  api.create = [](const NvRuntimeConfig*) -> NvRuntimeHandle { return g_binder_mock; };
  api.destroy = [](NvRuntimeHandle) {};
  api.set_wake_callback = [](NvRuntimeHandle, NvRuntimeWakeFn, void*) -> int32_t { return NV_RUNTIME_OK; };
  api.set_viewport = [](NvRuntimeHandle, float, float, float) -> int32_t { return NV_RUNTIME_OK; };
  api.attach_app_interface = [](NvRuntimeHandle, NvGetInterfaceFn) -> int32_t { return NV_RUNTIME_OK; };
  api.submit_nv02 = [](NvRuntimeHandle, NvBufferSlice) -> int32_t { return NV_RUNTIME_OK; };
  api.tick = [](NvRuntimeHandle, float, uint32_t*) -> int32_t { return NV_RUNTIME_OK; };
  api.dispatch_events = [](NvRuntimeHandle, NvEventBatch, uint32_t*) -> int32_t { return NV_RUNTIME_OK; };
  api.hit_test = [](NvRuntimeHandle, float, float, uint32_t*) -> int32_t { return NV_RUNTIME_OK; };
  api.scroll_by = [](NvRuntimeHandle, uint32_t, float, float, float*, float*) -> int32_t { return NV_RUNTIME_OK; };
  api.scroll_to = api.scroll_by;
  api.scene_acquire = [](NvRuntimeHandle, NvSceneView*) -> int32_t { return NV_RUNTIME_UNSUPPORTED; };
  api.scene_release = ok;
  api.get_metrics = [](NvRuntimeHandle, NvRuntimeMetrics*) -> int32_t { return NV_RUNTIME_OK; };
  api.pair_connect = [](NvRuntimeHandle, NvStrSlice, NvStrSlice) -> int32_t { return NV_RUNTIME_OK; };
  api.pair_disconnect = ok;
  api.pair_is_connected = [](NvRuntimeHandle) -> uint32_t { return 0u; };
  api.last_error = [](uint8_t*, size_t) -> size_t { return 0u; };
  api.set_paragraph_measurer = [](NvRuntimeHandle, NvRuntimeMeasureParagraphFn, NvRuntimeHitTestParagraphFn,
                                  void*) -> int32_t { return NV_RUNTIME_OK; };
  api.set_props = [](NvRuntimeHandle, const NvMapEntry*, uint32_t, uint32_t*) -> int32_t { return NV_RUNTIME_OK; };
  api.drain_emitted_events = [](NvRuntimeHandle, NvEventBatch*) -> int32_t { return NV_RUNTIME_UNSUPPORTED; };
  api.snapshot_state = [](NvRuntimeHandle, NvBufferSlice*) -> int32_t { return NV_RUNTIME_UNSUPPORTED; };
  api.restore_state = [](NvRuntimeHandle, NvBufferSlice) -> int32_t { return NV_RUNTIME_UNSUPPORTED; };
  api.apply_hot_patch = [](NvRuntimeHandle, NvBufferSlice, uint32_t*) -> int32_t { return NV_RUNTIME_UNSUPPORTED; };
  api.resource_payload = [](NvRuntimeHandle, uint32_t, uint64_t*, NvBufferSlice*) -> int32_t {
    return NV_RUNTIME_NOT_FOUND;
  };
  api.load_app_module = [](NvRuntimeHandle, NvStrSlice, uint32_t) -> int32_t { return NV_RUNTIME_IO; };
  api.save_state_file = [](NvRuntimeHandle, NvStrSlice, uint32_t) -> int32_t { return NV_RUNTIME_NOT_FOUND; };
  api.restore_state_file = [](NvRuntimeHandle, NvStrSlice, uint32_t) -> int32_t { return NV_RUNTIME_NOT_FOUND; };
  api.clear_state_file = [](NvRuntimeHandle, NvStrSlice) -> int32_t { return NV_RUNTIME_OK; };
  api.measure_surface = [](NvRuntimeHandle, const NvSizeConstraints*, uint32_t, NvSurfaceMeasure*) -> int32_t {
    return NV_RUNTIME_OK;
  };
  api.set_intrinsic_size_invalidated_callback = [](NvRuntimeHandle, NvRuntimeIntrinsicSizeInvalidatedFn,
                                                   void*) -> int32_t { return NV_RUNTIME_OK; };
  api.save_frame0_file = [](NvRuntimeHandle, NvStrSlice, uint64_t, uint64_t) -> int32_t { return NV_RUNTIME_OK; };
  api.boot_frame0_file = [](NvRuntimeHandle, NvStrSlice, uint64_t, uint64_t) -> int32_t {
    return NV_RUNTIME_NOT_FOUND;
  };
  api.boot_frame0_bytes = [](NvRuntimeHandle, NvBufferSlice, uint64_t, uint64_t) -> int32_t {
    return NV_RUNTIME_NOT_FOUND;
  };
  api.set_host_callbacks = [](NvRuntimeHandle, const NvHostCallbacks*) -> int32_t { return NV_RUNTIME_OK; };
  api.complete_host_request = [](NvRuntimeHandle, uint64_t, int32_t, NvBufferSlice) -> int32_t {
    return NV_RUNTIME_OK;
  };
  api.push_host_event = [](NvRuntimeHandle, uint32_t, uint32_t, NvBufferSlice) -> int32_t { return NV_RUNTIME_OK; };
  api.publish_host_channel = [](NvRuntimeHandle, uint32_t, uint32_t, NvBufferSlice) -> int32_t {
    return NV_RUNTIME_OK;
  };
  api.register_host_ops = [](NvInterfaceId, uint64_t, const void*, size_t) -> int32_t { return NV_MOD_OK; };
  api.unregister_host_ops = [](NvInterfaceId, uint64_t, const void*) -> uint32_t { return 1u; };
  api.get_host_ops = [](NvInterfaceId, uint64_t, size_t) -> const void* { return nullptr; };
  api.direct_async_done = [](void*, uint64_t, int32_t, const uint8_t*, size_t) {};
  api.direct_event_emit = [](void*, NvSurfaceToken, NvHostServiceId, uint32_t, uint32_t, const uint8_t*,
                             size_t) -> int32_t { return NV_MOD_OK; };
  api.direct_surface_token = [](NvRuntimeHandle, NvSurfaceToken* out) -> int32_t {
    if (out != nullptr) *out = NvSurfaceToken{1u, 7u};
    return NV_RUNTIME_OK;
  };
  api.hit_test_painted = [](NvRuntimeHandle, float, float, uint32_t* out) -> int32_t {
    if (out != nullptr) *out = 1u;
    return NV_RUNTIME_OK;
  };
  api.module_load = [](NvStrSlice) -> NvModuleHandle { return nullptr; };
  api.module_from_interface = [](NvGetInterfaceFn) -> NvModuleHandle { return nullptr; };
  api.module_destroy = [](NvModuleHandle) {};
  api.attach_module = [](NvRuntimeHandle, NvModuleHandle, NvStrSlice, NvBufferSlice) -> int32_t {
    return NV_RUNTIME_OK;
  };
  api.module_reload = [](NvModuleHandle, NvStrSlice, uint32_t, NvBufferSlice) -> int32_t { return NV_RUNTIME_OK; };
  api.load_app_module_symbol = [](NvRuntimeHandle, NvStrSlice, NvStrSlice, uint32_t) -> int32_t {
    return NV_RUNTIME_IO;
  };
  api.focus_traverse = [](NvRuntimeHandle, uint32_t, uint8_t, uint32_t, uint32_t*, uint32_t*) -> int32_t {
    return NV_RUNTIME_OK;
  };
  api.dispatch_events_ex = [](NvRuntimeHandle, NvEventBatch, uint32_t*, uint32_t*) -> int32_t { return NV_RUNTIME_OK; };
  api.tick_ex = [](NvRuntimeHandle, float, uint64_t, NvTickOutcome*) -> int32_t { return NV_RUNTIME_OK; };
  api.notify_memory_pressure = [](NvRuntimeHandle, uint8_t, NvMemoryTrimReport*) -> int32_t { return NV_RUNTIME_OK; };
  api.set_gesture_settings = [](NvRuntimeHandle, const NvGestureSettings*) -> int32_t { return NV_RUNTIME_OK; };
  api.set_reduced_motion = [](NvRuntimeHandle, uint32_t) -> int32_t { return NV_RUNTIME_OK; };
  api.add_tick_hook = [](NvRuntimeHandle, const NvTickHookVtable*, void*, uint64_t* out) -> int32_t {
    if (out != nullptr) *out = 1u;
    return NV_RUNTIME_OK;
  };
  api.remove_tick_hook = [](NvRuntimeHandle, uint64_t) -> int32_t { return NV_RUNTIME_OK; };
  api.set_leaf_measurer = [](NvRuntimeHandle, uint64_t table_key, NvRuntimeMeasureLeafFn fn, void* ctx) -> int32_t {
    if (g_binder_mock->destroyed_flag_to_check != nullptr && *g_binder_mock->destroyed_flag_to_check) {
      g_binder_mock->saw_owner_alive_during_swap = false;
    }
    if (fn == nullptr) {
      ++g_binder_mock->clear_calls;
      if (g_binder_mock->fail_clear) return NV_RUNTIME_ERROR;
      g_binder_mock->bound.erase(table_key);
      return NV_RUNTIME_OK;
    }
    ++g_binder_mock->set_calls;
    if (g_binder_mock->fail_set) return NV_RUNTIME_ERROR;
    g_binder_mock->bound[table_key] = {fn, ctx};
    return NV_RUNTIME_OK;
  };
  api.set_compositor_anim_caps = [](NvRuntimeHandle, uint32_t) -> int32_t { return NV_RUNTIME_OK; };
  api.invoke_host_service = [](NvRuntimeHandle, uint64_t, uint32_t, uint32_t, NvBufferSlice, uint8_t*, size_t, size_t*,
                               uint64_t*, NvHostInvokeCompleteFn, void*) -> int32_t {
    return NV_HOST_UNSUPPORTED;
  };
  api.frame0_key = [](const NvFrame0Environment*, NvFrame0Key*) -> int32_t { return NV_RUNTIME_OK; };
  api.cancel_host_request = [](NvRuntimeHandle, uint64_t, uint64_t) -> uint32_t { return 0u; };
  api.set_host_event_callback = [](NvRuntimeHandle, NvHostEventCallbackFn, void*) -> int32_t { return NV_RUNTIME_OK; };
  api.set_paragraph_placeholder_measurer = [](NvRuntimeHandle, NvRuntimeLayoutParagraphPlaceholdersFn,
                                              void*) -> int32_t { return NV_RUNTIME_OK; };
  return api;
}

struct FakeComp {
  bool enabled = true;
  float w = 0.0f;
  float h = 0.0f;
  bool* destroyed = nullptr;
  FakeComp(bool en, float width, float height, bool* d) : enabled(en), w(width), h(height), destroyed(d) {}
  FakeComp(const FakeComp&) = delete;
  FakeComp& operator=(const FakeComp&) = delete;
  ~FakeComp() {
    if (destroyed != nullptr) *destroyed = true;
  }
  [[nodiscard]] bool has_leaf_measurer() const noexcept { return enabled; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput&, float& ow, float& oh) const noexcept {
    ow = w;
    oh = h;
    return true;
  }
};

void test_leaf_measurer_binder_lifecycle() {
  BinderMockRuntime mock{};
  g_binder_mock = &mock;
  const NvRuntimeApi api = make_binder_mock_api();
  auto sess_opt = nv::host::RuntimeSession::create(&api);
  EXPECT_TRUE(sess_opt.has_value());
  nv::host::RuntimeSession& sess = *sess_opt;

  constexpr uint64_t kKey = 0x1234'5678ULL;
  nv::host::LeafMeasurerBinder binder;

  // 1. Register paint measurer -> active and callable.
  bool paint_dead = false;
  {
    auto paint = std::make_shared<FakeComp>(true, 44.0f, 24.0f, &paint_dead);
    EXPECT_TRUE(binder.sync_source(&sess, kKey, false, nv::host::make_leaf_measurer_source(paint)));
  }
  EXPECT_TRUE(!paint_dead && binder.bound_count() == 1u && mock.bound.contains(kKey));
  NvLeafMeasureInput in = base_input();
  float mw = 0.0f, mh = 0.0f;
  EXPECT_TRUE(mock.bound[kKey].fn(mock.bound[kKey].ctx, &in, &mw, &mh) == 1u);
  EXPECT_NEAR(mw, 44.0f);
  EXPECT_NEAR(mh, 24.0f);

  // 2. Register native measurer on same key -> takes precedence over paint; paint stays alive for fallback.
  bool native_dead = false;
  {
    auto native = std::make_shared<FakeComp>(true, 100.0f, 32.0f, &native_dead);
    EXPECT_TRUE(binder.sync_source(&sess, kKey, true, nv::host::make_leaf_measurer_source(native)));
  }
  EXPECT_TRUE(!native_dead && !paint_dead && binder.bound_count() == 1u);
  EXPECT_TRUE(mock.bound[kKey].fn(mock.bound[kKey].ctx, &in, &mw, &mh) == 1u);
  EXPECT_NEAR(mw, 100.0f);
  EXPECT_NEAR(mh, 32.0f);

  // 3. Replacing native with non-measuring component swaps back to paint BEFORE destroying old native.
  mock.destroyed_flag_to_check = &native_dead;
  mock.saw_owner_alive_during_swap = true;
  {
    auto non_meas = std::make_shared<FakeComp>(false, 0.0f, 0.0f, nullptr);
    EXPECT_TRUE(binder.sync_source(&sess, kKey, true, nv::host::make_leaf_measurer_source(non_meas)));
  }
  EXPECT_TRUE(mock.saw_owner_alive_during_swap && native_dead && !paint_dead);
  EXPECT_TRUE(mock.bound[kKey].fn(mock.bound[kKey].ctx, &in, &mw, &mh) == 1u);
  EXPECT_NEAR(mw, 44.0f);

  // 4. clear_from_session(keep_sources=true) + bind_all rebinds onto a fresh session.
  mock.destroyed_flag_to_check = nullptr;
  binder.clear_from_session(sess, true);
  EXPECT_TRUE(binder.bound_count() == 0u && !mock.bound.contains(kKey) && !paint_dead);
  binder.bind_all(sess);
  EXPECT_TRUE(binder.bound_count() == 1u && mock.bound.contains(kKey));

  // 5. Failed set_leaf_measurer creates zero orphan slot and preserves existing active source.
  mock.fail_set = true;
  bool orphan_dead = false;
  {
    auto orphan = std::make_shared<FakeComp>(true, 88.0f, 22.0f, &orphan_dead);
    EXPECT_TRUE(!binder.sync_source(&sess, kKey + 1u, true, nv::host::make_leaf_measurer_source(orphan)));
  }
  EXPECT_TRUE(orphan_dead && binder.slot_count() == 1u && binder.bound_count() == 1u);
  bool bad_replace_dead = false;
  {
    auto bad_replace = std::make_shared<FakeComp>(true, 99.0f, 33.0f, &bad_replace_dead);
    EXPECT_TRUE(!binder.sync_source(&sess, kKey, true, nv::host::make_leaf_measurer_source(bad_replace)));
  }
  EXPECT_TRUE(bad_replace_dead && binder.bound_count() == 1u);
  EXPECT_TRUE(mock.bound[kKey].fn(mock.bound[kKey].ctx, &in, &mw, &mh) == 1u);
  EXPECT_NEAR(mw, 44.0f);
  mock.fail_set = false;

  // 6. invalidate_key re-registers the active source with the runtime.
  const int sets_before_inv = mock.set_calls;
  EXPECT_TRUE(binder.invalidate_key(sess, kKey));
  EXPECT_TRUE(mock.set_calls == sets_before_inv + 1);
  EXPECT_TRUE(!binder.invalidate_key(sess, kKey + 99u));

  // 7. Native-before-paint registration order keeps native active and retains paint fallback.
  constexpr uint64_t kKey2 = 0x9988'7766ULL;
  bool n2_dead = false, p2_dead = false;
  {
    auto n2 = std::make_shared<FakeComp>(true, 70.0f, 30.0f, &n2_dead);
    EXPECT_TRUE(binder.sync_source(&sess, kKey2, true, nv::host::make_leaf_measurer_source(n2)));
    auto p2 = std::make_shared<FakeComp>(true, 55.0f, 20.0f, &p2_dead);
    EXPECT_TRUE(binder.sync_source(&sess, kKey2, false, nv::host::make_leaf_measurer_source(p2)));
  }
  EXPECT_TRUE(!n2_dead && !p2_dead);
  EXPECT_TRUE(mock.bound[kKey2].fn(mock.bound[kKey2].ctx, &in, &mw, &mh) == 1u);
  EXPECT_NEAR(mw, 70.0f);
  {
    auto non_meas = std::make_shared<FakeComp>(false, 0.0f, 0.0f, nullptr);
    EXPECT_TRUE(binder.sync_source(&sess, kKey2, true, nv::host::make_leaf_measurer_source(non_meas)));
  }
  EXPECT_TRUE(n2_dead && !p2_dead);
  EXPECT_TRUE(mock.bound[kKey2].fn(mock.bound[kKey2].ctx, &in, &mw, &mh) == 1u);
  EXPECT_NEAR(mw, 55.0f);

  // 8. Failed clear pins owner rather than freeing it (RV2 UAF fail-safe).
  mock.fail_clear = true;
  binder.clear_from_session(sess, false);
  EXPECT_TRUE(binder.bound_count() == 0u && binder.slot_count() == 0u && !paint_dead && !p2_dead);
  // Runtime callback remains safe to invoke because owner was pinned.
  EXPECT_TRUE(mock.bound[kKey].fn(mock.bound[kKey].ctx, &in, &mw, &mh) == 1u);
  EXPECT_NEAR(mw, 44.0f);

  // 9. Clearing against an invalid session defensively pins active owner.
  mock.fail_clear = false;
  bool inv_dead = false;
  {
    auto inv_comp = std::make_shared<FakeComp>(true, 60.0f, 25.0f, &inv_dead);
    EXPECT_TRUE(binder.sync_source(&sess, kKey, true, nv::host::make_leaf_measurer_source(inv_comp)));
  }
  nv::host::RuntimeSession invalid_sess{};
  binder.clear_from_session(invalid_sess, false);
  EXPECT_TRUE(!inv_dead && binder.bound_count() == 0u && binder.slot_count() == 0u);
  g_binder_mock = nullptr;
}

}  // namespace

void test_leaf_measure_lines_and_authored_font() {
  NvLeafMeasureInput in = base_input();
  // 7.5pt per byte, 17.2pt tall.
  in.measure_text = [](void*, NvStrSlice text, float, uint16_t, float, float* w, float* h) {
    *w = static_cast<float>(text.len) * 7.5f;
    *h = 17.2f;
  };
  auto l = nv::host::leaf_measure_lines(in, "", 14.0f, 400u);
  EXPECT_TRUE(l.count == 0u);
  EXPECT_NEAR(l.sum_width, 0.0f);
  l = nv::host::leaf_measure_lines(in, "Rust", 14.0f, 400u);
  EXPECT_TRUE(l.count == 1u);
  EXPECT_NEAR(l.max_width, 30.0f);
  EXPECT_NEAR(l.max_height, 18.0f);
  // Widths round up per line; empty lines count but add no width; a trailing empty line counts.
  l = nv::host::leaf_measure_lines(in, "C++\n\nKotlin\n", 14.0f, 400u);
  EXPECT_TRUE(l.count == 4u);
  EXPECT_NEAR(l.max_width, 45.0f);
  EXPECT_NEAR(l.sum_width, 23.0f + 45.0f);

  float size = 0.0f;
  uint16_t weight = 0u;
  in.font_size = 20.0f;
  in.font_weight = 700u;
  nv::host::leaf_authored_font_or(in, 14.0f, 400u, size, weight);
  EXPECT_NEAR(size, 14.0f);
  EXPECT_TRUE(weight == 400u);
  in.flags = NV_LEAF_MEASURE_FONT_SIZE_EXPLICIT | NV_LEAF_MEASURE_FONT_WEIGHT_EXPLICIT;
  nv::host::leaf_authored_font_or(in, 14.0f, 400u, size, weight);
  EXPECT_NEAR(size, 20.0f);
  EXPECT_TRUE(weight == 700u);
}

// `leaf_measure_native`: a successful probe sizes the leaf (rounded up) and records its height; a
// failed or empty probe falls back at the last native height, else the default; children defer.
void test_leaf_measure_native() {
  NvLeafMeasureInput in = base_input();
  nv::host::LeafNativeHeight last;
  float probe_w = 0.0f;
  float probe_h = 0.0f;
  bool on_ui_thread = false;
  float native_w = -1.0f;
  float native_h = -1.0f;
  float fallback_h = -1.0f;
  const auto measure = [&] {
    native_w = native_h = fallback_h = -1.0f;
    return nv::host::leaf_measure_native(
        in, last, 32.0f,
        [&](float& w, float& h) {
          w = probe_w;
          h = probe_h;
          return on_ui_thread;
        },
        [&](float w, float h) {
          native_w = w;
          native_h = h;
          return true;
        },
        [&](float min_h) {
          fallback_h = min_h;
          return true;
        });
  };

  // Off the UI thread before any probe: the default height.
  EXPECT_TRUE(measure());
  EXPECT_NEAR(fallback_h, 32.0f);
  EXPECT_NEAR(native_h, -1.0f);
  EXPECT_NEAR(last.or_default(32.0f), 32.0f);

  // On the UI thread: the toolkit's size, rounded up, recorded.
  on_ui_thread = true;
  probe_w = 87.2f;
  probe_h = 23.4f;
  EXPECT_TRUE(measure());
  EXPECT_NEAR(native_w, 88.0f);
  EXPECT_NEAR(native_h, 24.0f);
  EXPECT_NEAR(fallback_h, -1.0f);

  for (const uint32_t flag : {NV_LEAF_MEASURE_FONT_SIZE_EXPLICIT, NV_LEAF_MEASURE_FONT_WEIGHT_EXPLICIT}) {
    in.flags = flag;
    probe_h = 60.5f;
    EXPECT_TRUE(measure());
    EXPECT_NEAR(native_h, 61.0f);
    EXPECT_NEAR(last.or_default(32.0f), 24.0f);
  }
  in.flags = 0u;

  // Off the UI thread again: the last native height, not the default.
  on_ui_thread = false;
  EXPECT_TRUE(measure());
  EXPECT_NEAR(fallback_h, 24.0f);

  // A toolkit reporting no (or a non-finite) size falls back too and keeps the recorded height.
  on_ui_thread = true;
  for (const auto [w, h] : {std::pair{0.0f, 20.0f}, std::pair{40.0f, 0.0f}, std::pair{-3.0f, 20.0f},
                            std::pair{std::numeric_limits<float>::quiet_NaN(), 20.0f},
                            std::pair{40.0f, std::numeric_limits<float>::infinity()}}) {
    probe_w = w;
    probe_h = h;
    EXPECT_TRUE(measure());
    EXPECT_NEAR(native_h, -1.0f);
    EXPECT_NEAR(fallback_h, 24.0f);
  }

  // Visual children defer before probing or falling back.
  in.flags = NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN;
  probe_w = 50.0f;
  probe_h = 30.0f;
  EXPECT_TRUE(!measure());
  EXPECT_NEAR(native_h, -1.0f);
  EXPECT_NEAR(fallback_h, -1.0f);
  EXPECT_NEAR(last.or_default(32.0f), 24.0f);
}

int main() {
  test_row_bits_and_str_bounds();
  test_leaf_measure_native();
  test_fixed_box_and_clamped_box_modes();
  test_leaf_measure_text_helper();
  test_leaf_measure_lines_and_authored_font();
  test_leaf_measurer_binder_lifecycle();
  return g_failures == 0 ? EXIT_SUCCESS : EXIT_FAILURE;
}
