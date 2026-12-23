#include <algorithm>
#include <atomic>
#include <cassert>
#include <chrono>
#include <cstring>
#include <future>
#include <iostream>
#include <map>
#include <memory>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

#include <nv/host/testing/runtime_loader.hpp>
#include <nv/notifications/NotificationsHybridSpec.generated.hpp>

using namespace nv::hybrid;

namespace {

class MemoryNotificationsProvider final : public NotificationsProvider {
 public:
  NotificationsCapabilities capabilities(NvSurfaceToken) override {
    NotificationsCapabilities c{};
    c.supportsScheduling = true;
    c.supportsActionButtons = true;
    c.supportsChannels = true;
    c.maxActions = 4;
    c.maxAttachments = 4;
    c.pushTransport = PushTransportKind::Custom;
    return c;
  }

  NotificationPermission checkPermission(NvSurfaceToken) override { return permission_; }

  void requestPermission(
      NvSurfaceToken,
      uint64_t,
      std::function<void(int32_t, NotificationPermission)> on_done) override {
    permission_ = NotificationPermission::Granted;
    on_done(NV_MOD_OK, permission_);
  }

  void scheduleOrShow(NvSurfaceToken, const NotificationRequest& request) override {
    if (request.id.empty() || request.title.empty()) {
      throw DirectError(NV_MOD_INVALID_ARG, "invalid notification");
    }
    if (permission_ == NotificationPermission::Denied) {
      throw DirectError(NV_MOD_PERMISSION_DENIED, "denied");
    }
    if (std::find(delivered_.begin(), delivered_.end(), request.id) == delivered_.end()) {
      delivered_.push_back(request.id);
    }
  }

  void cancelNotification(NvSurfaceToken, std::string_view id) override {
    delivered_.erase(std::remove(delivered_.begin(), delivered_.end(), std::string(id)), delivered_.end());
  }

  void cancelAll(NvSurfaceToken) override { delivered_.clear(); }
  void cancelAllPackage(NvSurfaceToken) override { delivered_.clear(); }
  std::vector<PendingNotificationInfo> listPending(NvSurfaceToken) override { return {}; }
  std::vector<std::string> listDelivered(NvSurfaceToken) override { return delivered_; }
  void upsertChannel(NvSurfaceToken, const NotificationChannelSpec&) override {}
  void deleteChannel(NvSurfaceToken, std::string_view) override {}
  void setBadgeCount(NvSurfaceToken, const std::optional<uint32_t>& count) override { badge_ = count; }
  void setForegroundPresentation(NvSurfaceToken, const ForegroundPresentation&) override {}

  void registerPush(
      NvSurfaceToken,
      uint64_t,
      const PushRegisterConfig&,
      std::function<void(int32_t, PushRegistration)> on_done) override {
    PushRegistration reg{};
    reg.transport = PushTransportKind::Custom;
    reg.token = "cpp-push-token-1";
    reg_ = reg;
    on_done(NV_MOD_OK, std::move(reg));
  }

  void unregisterPush(NvSurfaceToken, uint64_t, std::function<void(int32_t)> on_done) override {
    reg_.reset();
    on_done(NV_MOD_OK);
  }

  std::optional<PushRegistration> currentPushRegistration(NvSurfaceToken) override { return reg_; }
  std::vector<NotificationEventRecord> pollEvents(NvSurfaceToken) override { return {}; }
  std::vector<PushMessageRecord> pollPushMessages(NvSurfaceToken) override { return {}; }

 private:
  NotificationPermission permission_ = NotificationPermission::NotDetermined;
  std::vector<std::string> delivered_;
  std::optional<uint32_t> badge_;
  std::optional<PushRegistration> reg_;
};

class MockNotificationsTransport final : public nv::host::ServiceTransport {
 public:
  explicit MockNotificationsTransport(std::shared_ptr<MemoryNotificationsProvider> provider)
      : provider_(std::move(provider)) {}

  nv::host::Expected<std::vector<uint8_t>, DirectError> invoke_sync(
      uint32_t service_id,
      uint32_t method_id,
      std::span<const uint8_t> request) override {
    if (service_id != NotificationsClient::kServiceId) {
      return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "wrong service"));
    }
    try {
      WireWriter w;
      switch (method_id) {
        case NV_MOD_NOTIFICATIONS_METHOD_CAPABILITIES:
          provider_->capabilities({0u, 0u}).encode_wire(w);
          return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
        case NV_MOD_NOTIFICATIONS_METHOD_CHECK_PERMISSION:
          w.put_u8(static_cast<uint8_t>(provider_->checkPermission({0u, 0u})));
          return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
        case NV_MOD_NOTIFICATIONS_METHOD_SCHEDULE_OR_SHOW: {
          WireReader r(request);
          auto req = NotificationRequest::decode_wire(r);
          if (!r.ok() || !r.require_end()) return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "bad req"));
          provider_->scheduleOrShow({0u, 0u}, req);
          return std::vector<uint8_t>{};
        }
        case NV_MOD_NOTIFICATIONS_METHOD_LIST_DELIVERED: {
          auto ids = provider_->listDelivered({0u, 0u});
          w.put_len(ids.size());
          for (const auto& s : ids) w.put_str(s);
          return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
        }
        case NV_MOD_NOTIFICATIONS_METHOD_CANCEL_ALL:
          provider_->cancelAll({0u, 0u});
          return std::vector<uint8_t>{};
        default:
          return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "unknown method"));
      }
    } catch (const DirectError& e) {
      return nv::host::Unexpected<DirectError>(e);
    }
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t service_id,
      uint32_t method_id,
      std::span<const uint8_t>,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, DirectError>)> on_done) override {
    if (service_id != NotificationsClient::kServiceId) {
      on_done(nv::host::Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "wrong service")));
      return {};
    }
    if (method_id == NV_MOD_NOTIFICATIONS_METHOD_REQUEST_PERMISSION) {
      provider_->requestPermission({0u, 0u}, 1, [cb = std::move(on_done)](int32_t st, NotificationPermission p) mutable {
        if (st != NV_MOD_OK) {
          cb(nv::host::Unexpected<DirectError>(DirectError(st, "failed")));
          return;
        }
        WireWriter w;
        w.put_u8(static_cast<uint8_t>(p));
        cb(std::vector<uint8_t>(w.bytes().begin(), w.bytes().end()));
      });
      return {};
    }
    on_done(nv::host::Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "unknown async")));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t service_id,
      std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> on_event) override {
    if (service_id != NotificationsClient::kServiceId) return {};
    uint64_t id = 0;
    std::vector<std::pair<uint32_t, std::vector<uint8_t>>> retained_copy;
    {
      std::lock_guard<std::mutex> lk(mu_);
      id = ++next_sub_id_;
      subs_[id] = on_event;
      for (const auto& [eid, pay] : retained_) retained_copy.emplace_back(eid, pay);
    }
    for (const auto& [eid, pay] : retained_copy) {
      on_event(eid, 1u, pay);
    }
    return nv::host::EventSubscription([this, id]() {
      std::lock_guard<std::mutex> lk(mu_);
      subs_.erase(id);
    });
  }

  void emit(uint32_t event_id, std::span<const uint8_t> payload, bool retained = false) {
    std::vector<std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>> copy;
    {
      std::lock_guard<std::mutex> lk(mu_);
      if (retained) retained_[event_id] = std::vector<uint8_t>(payload.begin(), payload.end());
      for (const auto& [_, fn] : subs_) copy.push_back(fn);
    }
    const uint32_t flags = retained ? 1u : 0u;
    for (const auto& fn : copy) fn(event_id, flags, payload);
  }

 private:
  std::shared_ptr<MemoryNotificationsProvider> provider_;
  std::mutex mu_;
  uint64_t next_sub_id_ = 0;
  std::map<uint64_t, std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>> subs_;
  std::map<uint32_t, std::vector<uint8_t>> retained_;
};

void test_in_process_and_registry() {
  auto provider = std::make_shared<MemoryNotificationsProvider>();
  NotificationsClient::register_provider(provider);
  NotificationsClient client;

  auto caps = client.capabilities();
  assert(caps.has_value() && caps->supportsScheduling && caps->maxActions == 4);
  assert(client.check_permission().value() == NotificationPermission::NotDetermined);

  std::promise<nv::host::Expected<NotificationPermission, DirectError>> p;
  auto f = p.get_future();
  auto h = client.request_permission([&](auto res) { p.set_value(std::move(res)); });
  assert(f.get().value() == NotificationPermission::Granted);

  NotificationRequest req{};
  req.id = "notif-1";
  req.title = "Build Done";
  req.body = "Green";
  assert(client.schedule_or_show(req).has_value());
  auto delivered = client.list_delivered();
  assert(delivered.has_value() && delivered->size() == 1 && (*delivered)[0] == "notif-1");

  NotificationRequest bad{};
  assert(!client.schedule_or_show(bad).has_value());
  assert(client.cancel_notification("notif-1").has_value());
  assert(client.list_delivered()->empty());

  nv::host::ServiceRegistry::unregister_provider(NotificationsClient::kServiceId);
}

void test_mock_transport_all_six_events_fanout_unsubscribe_retained_malformed_stress() {
  auto provider = std::make_shared<MemoryNotificationsProvider>();
  auto tx = std::make_shared<MockNotificationsTransport>(provider);
  NotificationsClient client(tx);

  // Retained push_token_changed & live_push_to_start_token emitted BEFORE subscribe.
  {
    NotificationsPushTokenChangedEvent ev{};
    ev.registration.transport = PushTransportKind::Apns;
    ev.registration.token = "apns-retained-hex";
    WireWriter w;
    ev.encode_wire(w);
    tx->emit(NV_MOD_NOTIFICATIONS_EVENT_PUSH_TOKEN_CHANGED, w.bytes(), true);
  }
  {
    const std::string hex = "deadbeef01";
    tx->emit(
        NV_MOD_NOTIFICATIONS_EVENT_LIVE_PUSH_TO_START_TOKEN,
        std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(hex.data()), hex.size()),
        true);
  }

  std::vector<std::string> tokens;
  auto sub_tok = client.on_push_token_changed([&](const NotificationsPushTokenChangedEvent& e) {
    tokens.push_back(e.registration.token);
  }).value();
  std::vector<std::string> pts_tokens;
  auto sub_pts = client.on_live_push_to_start_token([&](const NotificationsLivePushToStartTokenEvent& e) {
    pts_tokens.push_back(e.tokenHex);
  }).value();
  assert(tokens.size() == 1 && tokens[0] == "apns-retained-hex");
  assert(pts_tokens.size() == 1 && pts_tokens[0] == "deadbeef01");

  // Fan-out + unsubscribe on dismissed.
  std::vector<std::string> d1;
  std::vector<std::string> d2;
  {
    auto s1 = client.on_dismissed([&](const NotificationsDismissedEvent& e) { d1.push_back(e.id); }).value();
    auto s2 = client.on_dismissed([&](const NotificationsDismissedEvent& e) { d2.push_back(e.id); }).value();
    const std::string first = "n-1";
    tx->emit(NV_MOD_NOTIFICATIONS_EVENT_DISMISSED,
             std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(first.data()), first.size()));
    s1 = {};
    const std::string second = "n-2";
    tx->emit(NV_MOD_NOTIFICATIONS_EVENT_DISMISSED,
             std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(second.data()), second.size()));
  }
  assert(d1.size() == 1 && d1[0] == "n-1");
  assert(d2.size() == 2 && d2[0] == "n-1" && d2[1] == "n-2");

  // Malformed payload resilience + clicked, push_received, live_push_token.
  std::vector<std::string> clicked_ids;
  auto sub_click = client.on_clicked([&](const NotificationsClickedEvent& e) {
    clicked_ids.push_back(e.event.id);
  }).value();
  const std::array<uint8_t, 3> garbage{0xFF, 0xFE, 0xFD};
  tx->emit(NV_MOD_NOTIFICATIONS_EVENT_CLICKED, garbage);
  {
    NotificationsClickedEvent ev{};
    ev.event.kind = NotificationEventKind::Clicked;
    ev.event.id = "click-ok";
    ev.event.foreground = true;
    WireWriter w;
    ev.encode_wire(w);
    tx->emit(NV_MOD_NOTIFICATIONS_EVENT_CLICKED, w.bytes());
  }
  assert(clicked_ids.size() == 1 && clicked_ids[0] == "click-ok");

  std::vector<std::string> push_ids;
  auto sub_push = client.on_push_received([&](const NotificationsPushReceivedEvent& e) {
    push_ids.push_back(e.message.id);
  }).value();
  {
    NotificationsPushReceivedEvent ev{};
    ev.message.id = "push-42";
    ev.message.title = "Hello";
    ev.message.receivedUnixMs = 1700000000000;
    WireWriter w;
    ev.encode_wire(w);
    tx->emit(NV_MOD_NOTIFICATIONS_EVENT_PUSH_RECEIVED, w.bytes());
  }
  assert(push_ids.size() == 1 && push_ids[0] == "push-42");

  std::vector<std::pair<std::string, std::string>> live_tokens;
  auto sub_live = client.on_live_push_token([&](const NotificationsLivePushTokenEvent& e) {
    live_tokens.emplace_back(e.id, e.tokenHex);
  }).value();
  {
    NotificationsLivePushTokenEvent ev{};
    ev.id = "dl-1";
    ev.tokenHex = "cafebabe";
    WireWriter w;
    ev.encode_wire(w);
    tx->emit(NV_MOD_NOTIFICATIONS_EVENT_LIVE_PUSH_TOKEN, w.bytes());
  }
  assert(live_tokens.size() == 1 && live_tokens[0].first == "dl-1" && live_tokens[0].second == "cafebabe");

  // Stress: 250 rapid dismissed events in FIFO order.
  std::vector<std::string> stress;
  auto sub_stress = client.on_dismissed([&](const NotificationsDismissedEvent& e) {
    stress.push_back(e.id);
  }).value();
  for (int i = 0; i < 250; ++i) {
    std::string id = "s-" + std::to_string(i);
    tx->emit(NV_MOD_NOTIFICATIONS_EVENT_DISMISSED,
             std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(id.data()), id.size()));
  }
  assert(stress.size() == 250);
  assert(stress.front() == "s-0" && stress.back() == "s-249");
}

void test_live_runtime_router() {
  auto rt = nv::host::testing::DynamicRuntime::open_from_env();
  if (!rt.has_value()) return;

  auto session = rt->create_session();
  assert(session.has_value());

  auto provider = std::make_shared<MemoryNotificationsProvider>();
  NotificationsHostRegistration reg(*provider);
  assert(reg.register_with(rt->api()->register_host_ops, rt->api()->unregister_host_ops) >= 0);

  struct ReplyBox {
    int32_t status = NV_MOD_INTERNAL_ERROR;
    std::vector<uint8_t> bytes;
  };
  NvHostCallbacks hcb{};
  hcb.host_ctx = const_cast<NvModNotificationsHostOps*>(reg.ops());
  hcb.invoke = [](void* ctx, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                  NvBufferSlice req, uint8_t* out_buf, size_t out_cap, size_t* out_len) -> int32_t {
    if (service_id != NotificationsClient::kServiceId) return NV_HOST_UNSUPPORTED;
    ReplyBox reply{};
    auto on_done = [](void* done_ctx, uint64_t, int32_t st, const uint8_t* ptr, size_t len) noexcept {
      auto* box = static_cast<ReplyBox*>(done_ctx);
      box->status = st;
      if (ptr && len > 0) box->bytes.assign(ptr, ptr + len);
    };
    const int32_t st = NotificationsHostRegistration::wire_to_direct_notifications(
        ctx, NvSurfaceToken{0u, 0u}, request_id, method_id, req.ptr, req.len, on_done, &reply);
    if (st < 0) return st;
    if (reply.status < 0) return reply.status;
    if (out_len) *out_len = reply.bytes.size();
    if (reply.bytes.size() > out_cap) return NV_HOST_BUFFER_TOO_SMALL;
    if (!reply.bytes.empty() && out_buf) {
      std::memcpy(out_buf, reply.bytes.data(), reply.bytes.size());
    }
    return NV_HOST_OK;
  };
  assert(session->set_host_callbacks(&hcb) == NV_RUNTIME_OK);

  auto router = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  NotificationsClient client(router);
  assert(client.check_permission().value() == NotificationPermission::NotDetermined);

  // Emit a live dismissed event through libnv_runtime and confirm router delivery.
  std::string got_id;
  auto sub = client.on_dismissed([&](const NotificationsDismissedEvent& e) {
    got_id = e.id;
  }).value();
  const std::string id = "rt-live-1";
  const std::vector<uint8_t> bytes(id.begin(), id.end());
  assert(session->push_host_event(
             NotificationsClient::kServiceId, NV_MOD_NOTIFICATIONS_EVENT_DISMISSED, bytes) == NV_RUNTIME_OK);
  assert(got_id == "rt-live-1");

  sub.reset();
  router->shutdown();
  (void)session->clear_host_callbacks();
  reg.unregister();
}

}  // namespace

int main() {
  test_in_process_and_registry();
  test_mock_transport_all_six_events_fanout_unsubscribe_retained_malformed_stress();
  test_live_runtime_router();
  std::cout << "notifications C++ NotificationsClient tests passed\n";
  return 0;
}
