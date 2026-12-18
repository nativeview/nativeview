// Comprehensive tests for `widget_codec`, `WidgetCBridge` (borrowed resource lifetime safety),
// `WidgetProviderCore` (`IsActive()` gating, `OnCustomizationRequested` -> `Input.ChoiceSet` ->
// `nv.config.save`, `PerformHttp` commit & error/timeout rollback), and `WindowsWidgetsHost`
// (`0x001D` Direct-FFI + honest `NV_MOD_UNSUPPORTED` for Live Activities).
#include <array>
#include <cstdio>
#include <cstring>
#include <memory>
#include <set>
#include <string>
#include <string_view>
#include <vector>

#include <nv/widgets/windows/provider_core.hpp>
#include <nv/widgets/windows/winrt_host.hpp>
#include "scene_builder.hpp"

namespace {

using namespace nv::widgets_windows;
using namespace nv::widgets_windows::test_support;

int g_failures = 0;
#define CHECK(cond)                                                               \
  do {                                                                            \
    if (!(cond)) {                                                                \
      std::fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #cond); \
      ++g_failures;                                                               \
    }                                                                             \
  } while (0)

struct MockBatch {
  std::string kind{};
  WidgetFamily family = WidgetFamily::SystemMedium;
  std::string cfg{};
  TestSceneBuilder builder{};
  std::vector<const uint8_t*> active_borrowed_ptrs{};
};

struct MockRustBackend {
  // Ownership tracking to prove borrowed `batch_resource_payload` slices are NEVER freed.
  std::set<const uint8_t*> live_owned_ptrs{};
  std::set<const uint8_t*> borrowed_ptrs{};
  size_t free_calls = 0u;
  size_t bad_free_of_borrowed = 0u;
  size_t double_free_count = 0u;
  size_t batch_begins = 0u;
  size_t batch_ends = 0u;

  bool item_done = false;
  bool pending_optimistic = false;
  OpId pending_op{1000u, 1u, 7u};
  bool next_dispatch_is_http = false;
  bool next_dispatch_is_open_app = false;
  std::string last_container_dir{};
  std::vector<WidgetFamily> rendered_families{};
  std::vector<std::string> rendered_cfgs{};
  std::vector<WidgetActionRequest> dispatched_actions{};
  std::vector<HttpActionCompletion> http_completions{};
  std::vector<WidgetConfigOption> config_options{
      {"list-a", "Personal", std::string("3 open")},
      {"list-b", "Work", std::string("12 open")},
  };

  NvBufferSlice alloc_owned(std::span<const uint8_t> bytes) {
    if (bytes.empty()) return NvBufferSlice{nullptr, 0u};
    auto* mem = new uint8_t[bytes.size()];
    std::memcpy(mem, bytes.data(), bytes.size());
    live_owned_ptrs.insert(mem);
    return NvBufferSlice{mem, bytes.size()};
  }

  void free_owned(NvBufferSlice slice) {
    ++free_calls;
    if (slice.ptr == nullptr) return;
    if (borrowed_ptrs.contains(slice.ptr)) {
      ++bad_free_of_borrowed;
      return;
    }
    const auto it = live_owned_ptrs.find(slice.ptr);
    if (it == live_owned_ptrs.end()) {
      ++double_free_count;
      return;
    }
    live_owned_ptrs.erase(it);
    delete[] slice.ptr;
  }

  static MockRustBackend*& current() noexcept {
    static MockRustBackend* instance = nullptr;
    return instance;
  }

  static int32_t c_configure(const char* dir) {
    if (dir == nullptr) return -1;
    current()->last_container_dir = dir;
    return 0;
  }

  static int32_t c_get_timeline(const char* /*kind*/, uint8_t /*family*/, const uint8_t* /*cfg*/,
                                uint32_t /*cfg_len*/, NvBufferSlice* out_meta) {
    WidgetTimelineMeta meta{};
    meta.entries.push_back(WidgetTimelineEntry{1700000000, 1.0f, {0x01u}});
    meta.reload_policy = WidgetReloadPolicy{WidgetReloadPolicyKind::AtEnd, 0};
    nv::host::WireWriter w;
    meta.encode_wire(w);
    *out_meta = current()->alloc_owned(w.bytes());
    return 0;
  }

  static int32_t c_dispatch_action(const uint8_t* ptr, uint32_t len, NvBufferSlice* out_result) {
    auto* self = current();
    const auto req = WidgetActionRequest::decode_exact({ptr, len});
    if (!req.has_value()) return -1;
    self->dispatched_actions.push_back(*req);

    WidgetActionResult res{};
    if (self->next_dispatch_is_open_app) {
      res.kind = WidgetActionResultKind::OpenApp;
      res.route = "/todos/42";
    } else if (self->next_dispatch_is_http) {
      self->pending_optimistic = true;
      self->item_done = req->toggle_value.value_or(true);
      res.kind = WidgetActionResultKind::PerformHttp;
      res.op_id = self->pending_op;
      res.reload_kind = "todos";
      res.method = "POST";
      res.path = "/rpc/CompleteTask";
      res.content_type = "application/cbor";
      res.body = {0xA1u, 0x62u, 'i', 'd', 0x01u};
      res.reload_optimistic = true;
    } else {
      self->item_done = req->toggle_value.value_or(!self->item_done);
      res.kind = WidgetActionResultKind::Completed;
      res.reload_kind = "todos";
    }
    nv::host::WireWriter w;
    res.encode_wire(w);
    *out_result = self->alloc_owned(w.bytes());
    return 0;
  }

  static int32_t c_complete_http(const uint8_t* ptr, uint32_t len, NvBufferSlice* out_result) {
    auto* self = current();
    const auto comp = HttpActionCompletion::decode_exact({ptr, len});
    if (!comp.has_value()) return -1;
    self->http_completions.push_back(*comp);
    const bool ok = comp->err_kind == HttpCompletionErrorKind::None && comp->http_status >= 200u &&
                    comp->http_status < 300u;
    if (!ok && self->pending_optimistic) {
      // Roll back optimistic mutation on HTTP error / timeout.
      self->item_done = false;
    }
    self->pending_optimistic = false;

    WidgetActionResult res{};
    res.kind = WidgetActionResultKind::Completed;
    res.reload_kind = comp->reload_kind;
    nv::host::WireWriter w;
    res.encode_wire(w);
    *out_result = self->alloc_owned(w.bytes());
    return 0;
  }

  static int32_t c_list_options(const char* /*kind*/, const char* /*query*/, NvBufferSlice* out_options) {
    const auto bytes = encode_config_options(current()->config_options);
    *out_options = current()->alloc_owned(bytes);
    return 0;
  }

  static void c_free(NvBufferSlice buf) { current()->free_owned(buf); }

  static NvWidgetBatch* c_batch_begin(const char* kind, uint8_t family, const uint8_t* cfg, uint32_t cfg_len,
                                       int32_t* out_status) {
    auto* self = current();
    ++self->batch_begins;
    auto* b = new MockBatch{};
    b->kind = kind != nullptr ? kind : "";
    b->family = static_cast<WidgetFamily>(family);
    if (cfg != nullptr && cfg_len > 0u) b->cfg.assign(reinterpret_cast<const char*>(cfg), cfg_len);
    if (out_status != nullptr) *out_status = 0;
    return reinterpret_cast<NvWidgetBatch*>(b);
  }

  static const NvSceneView* c_batch_render(NvWidgetBatch* raw_batch, int64_t /*epoch*/, const uint8_t* /*state*/,
                                            uint32_t /*state_len*/, int32_t* out_status) {
    auto* self = current();
    auto* mb = reinterpret_cast<MockBatch*>(raw_batch);
    self->rendered_families.push_back(mb->family);
    self->rendered_cfgs.push_back(mb->cfg);

    mb->builder = TestSceneBuilder{};
    const uint32_t status_txt = mb->builder.add_node(1u);
    const std::string label =
        std::string(mb->cfg.empty() ? "default" : mb->cfg) + ":" + (self->item_done ? "DONE" : "OPEN");
    mb->builder.set_str_field(mb->builder.edit_sparse(NV_TABLE_TEXT_DESC, status_txt), NV_TABLE_TEXT_TEXT, label);

    // Include a Toggle + WidgetAction with a flat resource payload to exercise `batch_resource_payload`.
    const uint32_t tog = mb->builder.add_node(1u);
    uint32_t* tr = mb->builder.edit_sparse(NV_TABLE_TOGGLE_DESC, tog);
    set_field(tr, NV_TABLE_TOGGLE_CHECKED, self->item_done ? 1u : 0u);
    mb->builder.set_str_field(tr, NV_TABLE_TOGGLE_LABEL, "Task 1");

    const std::array<uint8_t, 5> pay{1u, 2u, 3u, 4u, 5u};
    const uint32_t res_id = mb->builder.add_resource(NV_TABLE_WIDGET_ACTION_PAYLOAD_RESOURCE_KIND,
                                                     encode_action_payload_resource(pay));
    uint32_t* ar = mb->builder.edit_sparse(NV_TABLE_WIDGET_ACTION_DESC, tog);
    set_u64_field(ar, NV_TABLE_WIDGET_ACTION_ACTION_ID, 0xFEDCBA9876543210ULL);
    set_u64_field(ar, NV_TABLE_WIDGET_ACTION_ACTION_SCHEMA_HASH, 0x9182736455463728ULL);
    set_field(ar, NV_TABLE_WIDGET_ACTION_ACTION_FLAGS, WIDGET_ACTION_TAKES_TOGGLE_BOOL);
    set_field(ar, NV_TABLE_WIDGET_ACTION_PAYLOAD, res_id);

    if (out_status != nullptr) *out_status = 0;
    return mb->builder.build_view();
  }

  static int32_t c_batch_res(const NvWidgetBatch* raw_batch, uint32_t res_id, uint64_t* out_kind,
                             NvBufferSlice* out_payload) {
    auto* self = current();
    auto* mb = const_cast<MockBatch*>(reinterpret_cast<const MockBatch*>(raw_batch));
    const auto found = mb->builder.find_resource(res_id);
    if (!found.has_value()) return -1;
    *out_kind = found->kind;
    *out_payload = NvBufferSlice{found->bytes.data(), found->bytes.size()};
    if (out_payload->ptr != nullptr) {
      self->borrowed_ptrs.insert(out_payload->ptr);
      mb->active_borrowed_ptrs.push_back(out_payload->ptr);
    }
    return 0;
  }

  static void c_batch_end(NvWidgetBatch* raw_batch) {
    auto* self = current();
    auto* mb = reinterpret_cast<MockBatch*>(raw_batch);
    for (const uint8_t* p : mb->active_borrowed_ptrs) self->borrowed_ptrs.erase(p);
    ++self->batch_ends;
    delete mb;
  }

  WidgetCApi api() {
    current() = this;
    return WidgetCApi{&c_configure, &c_get_timeline, &c_dispatch_action, &c_complete_http, &c_list_options,
                      &c_free,      &c_batch_begin,  &c_batch_render,    &c_batch_res,     &c_batch_end};
  }
};

void test_canonical_action_payload_validation() {
  const std::array<uint8_t, 5> src{0xAAu, 0xBBu, 0xCCu, 0xDDu, 0xEEu};
  std::vector<uint8_t> encoded = encode_action_payload_resource(src);
  const auto ok = decode_canonical_action_payload(encoded);
  CHECK(ok.has_value() && ok->size() == 5u && ok->back() == 0xEEu);

  // Corrupt trailing padding byte must be rejected.
  encoded.back() = 0x01u;
  CHECK(!decode_canonical_action_payload(encoded).has_value());
  // Truncated buffer rejected.
  CHECK(!decode_canonical_action_payload(std::span<const uint8_t>(encoded.data(), 3u)).has_value());
}

void test_provider_is_active_gating_and_widget_size_mapping() {
  MockRustBackend backend;
  std::vector<WidgetUpdatePayload> updates;
  WidgetProviderConfig cfg{};
  cfg.c_api = backend.api();
  cfg.update_widget = [&](const WidgetUpdatePayload& p) {
    updates.push_back(p);
    return true;
  };
  cfg.now_epoch_s = []() { return int64_t{1700000000}; };

  WidgetProviderCore core(std::move(cfg));

  // Inactive widget on CreateWidget does NOT render.
  CHECK(core.create_widget("w1", "todos", WindowsWidgetSize::Small, "list-a", /*is_active=*/false));
  CHECK(updates.empty());

  // Background refresh skips inactive widget!
  CHECK(core.refresh_active_widgets() == 0u);
  CHECK(!core.refresh_widget("w1"));
  CHECK(updates.empty());

  // Context change while still inactive skips rendering.
  CHECK(core.on_widget_context_changed("w1", WindowsWidgetSize::Large, /*is_active=*/false));
  CHECK(updates.empty());

  // Activate immediately renders with WidgetFamily::SystemLarge!
  CHECK(core.activate("w1"));
  CHECK(updates.size() == 1u);
  CHECK(JsonValidator::valid(updates.back().template_json));
  CHECK(updates.back().template_json.find("list-a:OPEN") != std::string::npos);
  CHECK(backend.rendered_families.size() == 1u && backend.rendered_families.back() == WidgetFamily::SystemLarge);

  // Active refresh updates; Deactivate gates future refreshes.
  CHECK(core.refresh_active_widgets(std::string_view("todos")) == 1u);
  CHECK(updates.size() == 2u);
  core.deactivate("w1");
  CHECK(core.refresh_active_widgets() == 0u);
  CHECK(updates.size() == 2u);

  // Delete removes tracked widget.
  core.delete_widget("w1");
  CHECK(!core.find_widget("w1").has_value());
  CHECK(backend.live_owned_ptrs.empty());
  CHECK(backend.bad_free_of_borrowed == 0u);
  CHECK(backend.double_free_count == 0u);
  CHECK(backend.batch_begins == backend.batch_ends);
}

void test_provider_customization_and_config_save() {
  MockRustBackend backend;
  std::vector<WidgetUpdatePayload> updates;
  WidgetProviderConfig cfg{};
  cfg.c_api = backend.api();
  cfg.update_widget = [&](const WidgetUpdatePayload& p) {
    updates.push_back(p);
    return true;
  };

  WidgetProviderCore core(std::move(cfg));
  CHECK(core.create_widget("w-cfg", "todos", WindowsWidgetSize::Medium, "list-a", true));
  CHECK(updates.size() == 1u);
  CHECK(updates.back().template_json.find("list-a:OPEN") != std::string::npos);

  // Request customization -> emits AC 1.5 Input.ChoiceSet + nv.config.save.
  CHECK(core.on_customization_requested("w-cfg"));
  CHECK(updates.size() == 2u);
  CHECK(JsonValidator::valid(updates.back().template_json));
  CHECK(updates.back().template_json.find("\"type\":\"Input.ChoiceSet\"") != std::string::npos);
  CHECK(updates.back().template_json.find("\"verb\":\"nv.config.save\"") != std::string::npos);
  CHECK(updates.back().template_json.find("\"value\":\"list-a\"") != std::string::npos);

  // Background refresh skips widget while customization UI is open.
  CHECK(core.refresh_active_widgets() == 0u);

  // Save config -> persists `list-b` and immediately re-renders widget with `list-b`.
  CHECK(core.on_action_invoked("w-cfg", "nv.config.save", "{\"nv_config_id\":\"list-b\"}"));
  CHECK(updates.size() == 3u);
  CHECK(updates.back().custom_state == "list-b");
  CHECK(updates.back().template_json.find("list-b:OPEN") != std::string::npos);

  // Cancel customization -> clears `is_customizing` without changing `custom_state` and re-renders.
  CHECK(core.on_customization_requested("w-cfg"));
  CHECK(updates.size() == 4u);
  CHECK(core.refresh_active_widgets() == 0u);
  CHECK(core.on_action_invoked("w-cfg", "nv.config.cancel", "{}"));
  CHECK(updates.size() == 5u);
  CHECK(updates.back().custom_state == "list-b");
  CHECK(updates.back().template_json.find("list-b:OPEN") != std::string::npos);

  // Customization card build failure (tiny max_bytes) rolls back `is_customizing = false`.
  CustomizationCardOptions tiny_opts{};
  tiny_opts.max_bytes = 32u;
  CHECK(!core.on_customization_requested("w-cfg", {}, tiny_opts));
  CHECK(core.refresh_active_widgets() == 1u);
  CHECK(backend.live_owned_ptrs.empty() && backend.bad_free_of_borrowed == 0u);
}

void test_provider_com_restart_upsert_and_open_app_refresh() {
  MockRustBackend backend;
  std::vector<WidgetUpdatePayload> updates;
  std::string opened_route;
  WidgetProviderConfig cfg{};
  cfg.c_api = backend.api();
  cfg.update_widget = [&](const WidgetUpdatePayload& p) {
    updates.push_back(p);
    return true;
  };
  cfg.open_app_route = [&](std::string_view r) { opened_route.assign(r); };

  WidgetProviderCore core(std::move(cfg));
  // Simulate COM server restart: `Activate` arrives for a widget never passed to `CreateWidget`.
  const WidgetContextSnapshot restarted{"w-restarted", "todos", WindowsWidgetSize::Small, "list-b", true};
  CHECK(core.activate(restarted));
  CHECK(updates.size() == 1u);
  CHECK(updates.back().widget_id == "w-restarted");
  CHECK(updates.back().template_json.find("list-b:OPEN") != std::string::npos);

  // `OpenApp` action delivers route cleanly.
  backend.next_dispatch_is_open_app = true;
  const std::string action_data =
      "{\"actionId\":\"fedcba9876543210\",\"schemaHash\":\"9182736455463728\","
      "\"payloadB64\":\"\",\"hasToggleValue\":false,\"toggleValue\":false}";
  CHECK(core.on_action_invoked(restarted, "nv.action", action_data));
  CHECK(opened_route == "/todos/42");
  CHECK(backend.live_owned_ptrs.empty() && backend.bad_free_of_borrowed == 0u);
}

void test_provider_perform_http_commit_and_error_timeout_rollback() {
  MockRustBackend backend;
  std::vector<WidgetUpdatePayload> updates;
  std::vector<WidgetHttpRequest> http_reqs;
  WidgetHttpResponse next_http_resp{200u, HttpCompletionErrorKind::None, {'o', 'k'}};

  WidgetProviderConfig cfg{};
  cfg.c_api = backend.api();
  cfg.update_widget = [&](const WidgetUpdatePayload& p) {
    updates.push_back(p);
    return true;
  };
  cfg.http_runner = [&](const WidgetHttpRequest& req) {
    http_reqs.push_back(req);
    return next_http_resp;
  };
  cfg.now_wall_ns = []() { return uint64_t{999999999ULL}; };

  WidgetProviderCore core(std::move(cfg));
  CHECK(core.create_widget("w-http", "todos", WindowsWidgetSize::Medium, "list-a", true));
  CHECK(updates.size() == 1u);
  CHECK(updates.back().template_json.find("list-a:OPEN") != std::string::npos);

  // 1) PerformHttp SUCCESS (200 OK): optimistic render + commit render both show DONE.
  backend.next_dispatch_is_http = true;
  const std::string action_data =
      "{\"actionId\":\"fedcba9876543210\",\"schemaHash\":\"9182736455463728\","
      "\"payloadB64\":\"AQIDBAU=\",\"hasToggleValue\":true,\"toggleValue\":true}";
  CHECK(core.on_action_invoked("w-http", "nv.action", action_data));
  CHECK(backend.dispatched_actions.size() == 1u);
  CHECK(backend.dispatched_actions[0].action_id == 0xFEDCBA9876543210ULL);
  CHECK(backend.dispatched_actions[0].schema_hash == 0x9182736455463728ULL);
  CHECK(backend.dispatched_actions[0].payload == (std::vector<uint8_t>{1u, 2u, 3u, 4u, 5u}));
  CHECK(backend.dispatched_actions[0].toggle_value == std::optional<bool>(true));
  CHECK(http_reqs.size() == 1u && http_reqs[0].method == "POST" && http_reqs[0].path == "/rpc/CompleteTask");
  CHECK(backend.http_completions.size() == 1u && backend.http_completions[0].http_status == 200u);
  CHECK(updates.size() == 3u);  // initial + optimistic + settled
  CHECK(updates[1].template_json.find("list-a:DONE") != std::string::npos);
  CHECK(updates[2].template_json.find("list-a:DONE") != std::string::npos);

  // 2) PerformHttp TIMEOUT rollback: optimistic shows DONE, timeout triggers Rollback -> OPEN!
  backend.item_done = false;
  next_http_resp = WidgetHttpResponse{0u, HttpCompletionErrorKind::Timeout, {}};
  CHECK(core.on_action_invoked("w-http", "nv.action", action_data));
  CHECK(backend.http_completions.size() == 2u &&
        backend.http_completions[1].err_kind == HttpCompletionErrorKind::Timeout);
  CHECK(updates.size() == 5u);
  CHECK(updates[3].template_json.find("list-a:DONE") != std::string::npos);  // optimistic
  CHECK(updates[4].template_json.find("list-a:OPEN") != std::string::npos);  // rolled back!

  // 3) PerformHttp 503 HTTP error rollback -> OPEN!
  next_http_resp = WidgetHttpResponse{503u, HttpCompletionErrorKind::None, {}};
  CHECK(core.on_action_invoked("w-http", "nv.action", action_data));
  CHECK(updates.size() == 7u);
  CHECK(updates[5].template_json.find("list-a:DONE") != std::string::npos);
  CHECK(updates[6].template_json.find("list-a:OPEN") != std::string::npos);

  CHECK(backend.live_owned_ptrs.empty());
  CHECK(backend.bad_free_of_borrowed == 0u);
  CHECK(backend.double_free_count == 0u);
  CHECK(backend.batch_begins == backend.batch_ends);
}

void test_windows_widgets_host_direct_ffi_and_live_activity_unsupported() {
  MockRustBackend backend;
  size_t push_count = 0u;
  WidgetProviderConfig cfg{};
  cfg.c_api = backend.api();
  cfg.update_widget = [&](const WidgetUpdatePayload&) {
    ++push_count;
    return true;
  };
  auto provider = std::make_shared<WidgetProviderCore>(std::move(cfg));
  CHECK(provider->create_widget("win-42", "todos", WindowsWidgetSize::Large, "work", true));
  CHECK(push_count == 1u);

  WindowsWidgetsHost host(make_provider_widgets_host_ops(provider, "C:\\Users\\Test\\AppData\\Local\\nativeview-widgets"));
  nv::hybrid::WidgetsHostHostRegistration reg(host);
  const NvModWidgetsHostHostOps* ops = reg.ops();
  CHECK(ops != nullptr && ops->interface_id == NV_MOD_WIDGETS_HOST_SERVICE_ID);

  const NvSurfaceToken surface{1u, 1u};
  // reload_timelines triggers active refresh.
  const std::string kind = "todos";
  CHECK(ops->reload_timelines(ops->host_ctx, surface, 1u, reinterpret_cast<const uint8_t*>(kind.data()), kind.size()) ==
        NV_MOD_OK);
  CHECK(push_count == 2u);

  // active_widgets enumerates pinned widgets.
  nv::host::BytesSinkCollector aw_sink;
  CHECK(ops->active_widgets(ops->host_ctx, surface, &nv::host::BytesSinkCollector::callback, &aw_sink) == NV_MOD_OK);
  nv::host::WireReader wr(aw_sink.bytes());
  CHECK(wr.read_u32() == 1u);
  const auto info = nv::hybrid::ActiveWidgetInfo::decode_wire(wr);
  CHECK(wr.require_end());
  CHECK(info.kind == "todos" && info.instanceId == "win-42" &&
        info.family == static_cast<uint8_t>(WidgetFamily::SystemLarge) && info.configId == std::optional<std::string>("work"));

  // shared_container_dir returns configured container path.
  nv::host::BytesSinkCollector dir_sink;
  CHECK(ops->shared_container_dir(ops->host_ctx, surface, &nv::host::BytesSinkCollector::callback, &dir_sink) ==
        NV_MOD_OK);
  CHECK(dir_sink.take_string() == "C:\\Users\\Test\\AppData\\Local\\nativeview-widgets");

  // All 3 Live Activity methods honestly report NV_MOD_UNSUPPORTED.
  {
    nv::hybrid::LiveActivityStartRequest req{};
    req.kind = "timer";
    req.instanceId = "t1";
    nv::hybrid::LiveActivitySummary summary{};
    summary.title = "Focus";
    summary.shortCriticalText = "12m";
    summary.progress = 0.5f;
    summary.segments.push_back(nv::hybrid::LiveActivitySegment{50u, 0x2563EBFFu});
    req.summary = std::move(summary);
    nv::host::WireWriter w;
    req.encode_wire(w);
    nv::host::BytesSinkCollector s;
    CHECK(ops->start_live_activity(ops->host_ctx, surface, w.bytes().data(), w.bytes().size(),
                                   &nv::host::BytesSinkCollector::callback, &s) == NV_MOD_UNSUPPORTED);
  }
  {
    nv::hybrid::LiveActivityUpdateRequest req{};
    req.activityId = "a1";
    nv::host::WireWriter w;
    req.encode_wire(w);
    CHECK(ops->update_live_activity(ops->host_ctx, surface, w.bytes().data(), w.bytes().size()) == NV_MOD_UNSUPPORTED);
  }
  {
    nv::hybrid::LiveActivityEndRequest req{};
    req.activityId = "a1";
    req.dismissalPolicy = nv::hybrid::LiveActivityDismissalPolicy::Immediate;
    nv::host::WireWriter w;
    req.encode_wire(w);
    CHECK(ops->end_live_activity(ops->host_ctx, surface, w.bytes().data(), w.bytes().size()) == NV_MOD_UNSUPPORTED);
  }
  {
    NvHybridLiveActivityCapabilities caps{};
    CHECK(ops->live_activity_capabilities(ops->host_ctx, surface, &caps) == NV_MOD_OK);
    CHECK(!caps.supported);
    CHECK(!caps.enabled);
    CHECK(!caps.promoted_enabled);
    nv::host::BytesSinkCollector s;
    CHECK(ops->active_live_activities(ops->host_ctx, surface, &nv::host::BytesSinkCollector::callback, &s) == NV_MOD_OK);
    nv::host::WireReader r(s.bytes());
    CHECK(r.read_u32() == 0u);
    CHECK(r.require_end());
  }
}

}  // namespace

int main() {
  test_canonical_action_payload_validation();
  test_provider_is_active_gating_and_widget_size_mapping();
  test_provider_customization_and_config_save();
  test_provider_com_restart_upsert_and_open_app_refresh();
  test_provider_perform_http_commit_and_error_timeout_rollback();
  test_windows_widgets_host_direct_ffi_and_live_activity_unsupported();
  if (g_failures != 0) {
    std::fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("nv_widgets_windows_provider: ok");
  return 0;
}
