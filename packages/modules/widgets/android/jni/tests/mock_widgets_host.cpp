// Mock `NvRuntimeApi` Direct-FFI host registration and C++->Java Live Activity wire round-trip
// driver for `WidgetsJniTest` under `-Xcheck:jni`.
#include <jni.h>

#include <cstdint>
#include <mutex>
#include <optional>
#include <string>
#include <vector>

#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/host/wire_codec.hpp>
#include <nv/widgets/WidgetsHybridSpec.generated.hpp>

namespace {

struct MockDirectHostState {
  std::mutex mu;
  const void* ops = nullptr;
  NvDirectWireBridgeFn wire_bridge = nullptr;
  int event_count = 0;
};

MockDirectHostState& direct_host_state() {
  static MockDirectHostState s;
  return s;
}

int32_t mock_register_host_ops(
    NvInterfaceId interface_id, uint64_t schema_hash, const void* ops, size_t ops_size) {
  if (interface_id != NV_MOD_WIDGETS_HOST_SERVICE_ID || schema_hash != NV_MOD_WIDGETS_HOST_SCHEMA_HASH ||
      ops == nullptr || ops_size < sizeof(NvModWidgetsHostHostOps)) {
    return NV_MOD_SCHEMA_MISMATCH;
  }
  std::lock_guard<std::mutex> lk(direct_host_state().mu);
  direct_host_state().ops = ops;
  return NV_MOD_OK;
}

uint32_t mock_unregister_host_ops(NvInterfaceId interface_id, uint64_t schema_hash, const void* ops) {
  std::lock_guard<std::mutex> lk(direct_host_state().mu);
  if (interface_id == NV_MOD_WIDGETS_HOST_SERVICE_ID && schema_hash == NV_MOD_WIDGETS_HOST_SCHEMA_HASH &&
      direct_host_state().ops == ops) {
    direct_host_state().ops = nullptr;
    return 1u;
  }
  return 0u;
}

int32_t mock_direct_event_emit(
    void*, NvSurfaceToken, NvHostServiceId service_id, uint32_t event_id, uint32_t, const uint8_t*, size_t) {
  if (service_id == NV_MOD_WIDGETS_HOST_SERVICE_ID && event_id == NV_MOD_WIDGETS_HOST_EVENT_WIDGETS_CHANGED) {
    std::lock_guard<std::mutex> lk(direct_host_state().mu);
    direct_host_state().event_count += 1;
    return NV_MOD_OK;
  }
  return NV_MOD_INVALID_ARG;
}

struct AsyncCapture {
  bool called = false;
  int32_t status = NV_MOD_INTERNAL_ERROR;
  std::vector<uint8_t> bytes;
};

void capture_async_done(void* ctx, uint64_t, int32_t status, const uint8_t* ptr, size_t len) {
  auto* cap = static_cast<AsyncCapture*>(ctx);
  cap->called = true;
  cap->status = status;
  if (ptr != nullptr && len > 0u) {
    cap->bytes.assign(ptr, ptr + len);
  } else {
    cap->bytes.clear();
  }
}

}  // namespace

extern "C" {

const NvRuntimeApi* nv_runtime_get_interface(uint32_t abi_version) {
  if (abi_version != NV_RUNTIME_ABI_VERSION) return nullptr;
  static NvRuntimeApi api = [] {
    NvRuntimeApi a{};
    a.abi_version = NV_RUNTIME_ABI_VERSION;
    a.struct_size = static_cast<uint32_t>(sizeof(NvRuntimeApi));
    a.schema_hash = NV_RUNTIME_SCHEMA_HASH;
    a.register_host_ops = &mock_register_host_ops;
    a.unregister_host_ops = &mock_unregister_host_ops;
    a.direct_event_emit = &mock_direct_event_emit;
    return a;
  }();
  return &api;
}

int32_t nv_runtime_register_wire_bridge(
    NvInterfaceId interface_id, uint64_t schema_hash, NvDirectWireBridgeFn bridge_fn) {
  if (interface_id != NV_MOD_WIDGETS_HOST_SERVICE_ID || schema_hash != NV_MOD_WIDGETS_HOST_SCHEMA_HASH ||
      bridge_fn == nullptr) {
    return NV_MOD_INVALID_ARG;
  }
  std::lock_guard<std::mutex> lk(direct_host_state().mu);
  direct_host_state().wire_bridge = bridge_fn;
  return NV_MOD_OK;
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_modules_widgets_jni_WidgetsJniTest_nativeEmittedWidgetsChangedCount(
    JNIEnv*, jclass) {
  std::lock_guard<std::mutex> lk(direct_host_state().mu);
  return static_cast<jint>(direct_host_state().event_count);
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_modules_widgets_jni_WidgetsJniTest_nativeExerciseHostLiveActivityRoundTrip(
    JNIEnv*, jclass) {
  const void* ops = nullptr;
  NvDirectWireBridgeFn bridge = nullptr;
  {
    std::lock_guard<std::mutex> lk(direct_host_state().mu);
    ops = direct_host_state().ops;
    bridge = direct_host_state().wire_bridge;
  }
  if (ops == nullptr || bridge == nullptr) return -100;

  const NvSurfaceToken surface{77u, 1u};

  // 1. reloadTimelines (Some("todos") and None)
  {
    const std::string kind = "todos";
    std::vector<uint8_t> req;
    req.push_back(1u);
    req.insert(req.end(), kind.begin(), kind.end());
    AsyncCapture cap;
    const int32_t rc = bridge(
        ops, surface, 1u, NV_MOD_WIDGETS_HOST_METHOD_RELOAD_TIMELINES,
        req.data(), req.size(), &capture_async_done, &cap);
    if (rc != NV_MOD_OK || !cap.called || cap.status != NV_MOD_OK) return -101;
  }
  {
    const uint8_t req_none[1] = {0u};
    AsyncCapture cap;
    const int32_t rc = bridge(
        ops, surface, 2u, NV_MOD_WIDGETS_HOST_METHOD_RELOAD_TIMELINES,
        req_none, sizeof(req_none), &capture_async_done, &cap);
    if (rc != NV_MOD_OK || !cap.called || cap.status != NV_MOD_OK) return -102;
  }

  // 2. activeWidgets + sharedContainerDir
  {
    AsyncCapture cap;
    const int32_t rc = bridge(
        ops, surface, 3u, NV_MOD_WIDGETS_HOST_METHOD_ACTIVE_WIDGETS,
        nullptr, 0u, &capture_async_done, &cap);
    if (rc != NV_MOD_OK || !cap.called || cap.status != NV_MOD_OK) return -103;
    nv::host::WireReader r(cap.bytes);
    const uint32_t count = r.read_u32();
    if (!r.ok() || count != 1u) return -104;
    const auto info = nv::hybrid::ActiveWidgetInfo::decode_wire(r);
    if (!r.require_end() || info.kind != "todos" || info.family != 1u || info.instanceId != "42" ||
        !info.configId.has_value() || *info.configId != "work") {
      return -105;
    }
  }
  {
    AsyncCapture cap;
    const int32_t rc = bridge(
        ops, surface, 4u, NV_MOD_WIDGETS_HOST_METHOD_SHARED_CONTAINER_DIR,
        nullptr, 0u, &capture_async_done, &cap);
    if (rc != NV_MOD_OK || !cap.called || cap.status != NV_MOD_OK) return -106;
    const std::string dir(reinterpret_cast<const char*>(cap.bytes.data()), cap.bytes.size());
    if (dir != "/tmp/nv-widgets-host-jni") return -107;
  }

  // 3. startLiveActivity with full LiveActivitySummary + segments
  {
    nv::hybrid::LiveActivityStartRequest req{};
    req.kind = "daytime";
    req.instanceId = "berlin";
    req.rev = 1u;
    req.stateBytes = {0x10u, 0x20u, 0x30u};
    req.staleDateEpochS = 1700003600LL;
    req.relevanceScore = 95.5;
    nv::hybrid::LiveActivitySummary sum{};
    sum.title = "Daytime Progress";
    sum.subtitle = "Golden hour in 18 min";
    sum.shortCriticalText = "18m";
    sum.progress = 0.70f;
    sum.accentRgba = 0xF59E0BFFu;
    sum.segments.push_back({70u, 0xF59E0BFFu});
    sum.segments.push_back({30u, 0x1E293BFFu});
    sum.points.push_back({0.5f, 0x10B981FFu});
    sum.styledByProgress = true;
    sum.trackerIconUri = "res://drawable/ic_sun";
    sum.timer = nv::hybrid::LiveActivityTimer{1700003600000LL, true};
    sum.url = "nvwidgets://daytime/berlin";
    sum.actions.push_back({"toggle", "Toggle", std::nullopt, false});
    req.summary = std::move(sum);

    nv::host::WireWriter w;
    req.encode_wire(w);
    if (!w.ok()) return -108;
    AsyncCapture cap;
    const int32_t rc = bridge(
        ops, surface, 5u, NV_MOD_WIDGETS_HOST_METHOD_START_LIVE_ACTIVITY,
        w.bytes().data(), w.bytes().size(), &capture_async_done, &cap);
    if (rc != NV_MOD_OK || !cap.called || cap.status != NV_MOD_OK) return -109;
    const std::string id(reinterpret_cast<const char*>(cap.bytes.data()), cap.bytes.size());
    if (id != "daytime:berlin") return -110;
  }

  // 4. updateLiveActivity with updated segments
  {
    nv::hybrid::LiveActivityUpdateRequest req{};
    req.activityId = "daytime:berlin";
    req.rev = 2u;
    req.stateBytes = {0x40u, 0x50u};
    req.staleDateEpochS = std::nullopt;
    req.relevanceScore = 99.0;
    nv::hybrid::LiveActivitySummary sum{};
    sum.title = "Daytime Progress";
    sum.subtitle = "Sunset in 5 min";
    sum.shortCriticalText = "5m";
    sum.progress = 0.92f;
    sum.accentRgba = 0xF97316FFu;
    sum.segments.push_back({90u, 0xF97316FFu});
    sum.segments.push_back({10u, 0x0F172AFFu});
    req.summary = std::move(sum);

    nv::host::WireWriter w;
    req.encode_wire(w);
    if (!w.ok()) return -111;
    AsyncCapture cap;
    const int32_t rc = bridge(
        ops, surface, 6u, NV_MOD_WIDGETS_HOST_METHOD_UPDATE_LIVE_ACTIVITY,
        w.bytes().data(), w.bytes().size(), &capture_async_done, &cap);
    if (rc != NV_MOD_OK || !cap.called || cap.status != NV_MOD_OK) return -112;
  }

  // 5. endLiveActivity with AfterDate policy + final summary
  {
    nv::hybrid::LiveActivityEndRequest req{};
    req.activityId = "daytime:berlin";
    req.finalRev = 3u;
    req.finalStateBytes = {0xFFu};
    req.dismissalPolicy = nv::hybrid::LiveActivityDismissalPolicy::AfterDate;
    req.dismissAfterEpochS = 1700004000LL;
    nv::hybrid::LiveActivitySummary sum{};
    sum.title = "Sunset Complete";
    sum.subtitle = "Night begins";
    sum.progress = 1.0f;
    req.summary = std::move(sum);

    nv::host::WireWriter w;
    req.encode_wire(w);
    if (!w.ok()) return -113;
    AsyncCapture cap;
    const int32_t rc = bridge(
        ops, surface, 7u, NV_MOD_WIDGETS_HOST_METHOD_END_LIVE_ACTIVITY,
        w.bytes().data(), w.bytes().size(), &capture_async_done, &cap);
    if (rc != NV_MOD_OK || !cap.called || cap.status != NV_MOD_OK) return -114;
  }

  // 5b. liveActivityCapabilities and activeLiveActivities across JNI
  {
    AsyncCapture cap;
    const int32_t rc = bridge(
        ops, surface, 8u, NV_MOD_WIDGETS_HOST_METHOD_LIVE_ACTIVITY_CAPABILITIES,
        nullptr, 0u, &capture_async_done, &cap);
    if (rc != NV_MOD_OK || !cap.called || cap.status != NV_MOD_OK) return -115;
    nv::host::WireReader r(cap.bytes);
    const auto caps = nv::hybrid::LiveActivityCapabilities::decode_wire(r);
    if (!r.require_end() || !caps.supported || !caps.promotedEnabled || !caps.supportsProgressStyle) return -116;
  }
  {
    AsyncCapture cap;
    const int32_t rc = bridge(
        ops, surface, 9u, NV_MOD_WIDGETS_HOST_METHOD_ACTIVE_LIVE_ACTIVITIES,
        nullptr, 0u, &capture_async_done, &cap);
    if (rc != NV_MOD_OK || !cap.called || cap.status != NV_MOD_OK) return -117;
    nv::host::WireReader r(cap.bytes);
    const uint32_t n = r.read_u32();
    if (n != 1u) return -118;
    const auto info = nv::hybrid::ActiveLiveActivityInfo::decode_wire(r);
    if (!r.require_end() || info.activityId != "daytime:berlin" || info.rev != 2u || !info.isPromoted) return -119;
  }

  // 6. Error status propagation across JNI: PERMISSION_DENIED, NOT_FOUND, INVALID_ARG
  {
    nv::hybrid::LiveActivityStartRequest deny{};
    deny.kind = "deny";
    deny.instanceId = "x";
    deny.rev = 1u;
    nv::host::WireWriter w;
    deny.encode_wire(w);
    AsyncCapture cap;
    const int32_t rc = bridge(
        ops, surface, 8u, NV_MOD_WIDGETS_HOST_METHOD_START_LIVE_ACTIVITY,
        w.bytes().data(), w.bytes().size(), &capture_async_done, &cap);
    if (rc != NV_MOD_PERMISSION_DENIED) return -115;
  }
  {
    nv::hybrid::LiveActivityUpdateRequest missing{};
    missing.activityId = "missing";
    missing.rev = 2u;
    nv::host::WireWriter w;
    missing.encode_wire(w);
    AsyncCapture cap;
    const int32_t rc = bridge(
        ops, surface, 9u, NV_MOD_WIDGETS_HOST_METHOD_UPDATE_LIVE_ACTIVITY,
        w.bytes().data(), w.bytes().size(), &capture_async_done, &cap);
    if (rc != NV_MOD_NOT_FOUND) return -116;
  }
  {
    nv::hybrid::LiveActivityEndRequest stale{};
    stale.activityId = "stale";
    stale.finalRev = 1u;
    stale.dismissalPolicy = nv::hybrid::LiveActivityDismissalPolicy::Immediate;
    nv::host::WireWriter w;
    stale.encode_wire(w);
    AsyncCapture cap;
    const int32_t rc = bridge(
        ops, surface, 10u, NV_MOD_WIDGETS_HOST_METHOD_END_LIVE_ACTIVITY,
        w.bytes().data(), w.bytes().size(), &capture_async_done, &cap);
    if (rc != NV_MOD_INVALID_ARG) return -117;
  }

  return NV_MOD_OK;
}

}  // extern "C"
