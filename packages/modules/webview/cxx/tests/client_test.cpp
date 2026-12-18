// Verifies `nv::hybrid::WebViewClient` over:
// 1. Default `WebViewClient()` via `nv::host::ServiceRegistry` + in-process `WebViewProvider`
// 2. Wire-level `nv::host::ServiceTransport` (sync + async `evaluate_script` + cancel + errors +
//    all 4 events fan-out, RAII unsubscribe, bounded buffering, malformed resilience)
// 3. Live `libnv_runtime` `nv::host::RuntimeRouterTransport` (`wire_to_direct_web_view`,
//    `DirectEventHub`, `push_host_event`, concurrent stress, lifetime safety).

#include <nv/host/testing/runtime_loader.hpp>
#include <nv/webview/WebviewHybridSpec.generated.hpp>

#include <atomic>
#include <cassert>
#include <cstdint>
#include <cstring>
#include <deque>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <thread>
#include <unordered_map>
#include <vector>

namespace {

using nv::hybrid::WebViewCapabilities;
using nv::hybrid::WebViewClient;
using nv::hybrid::WebViewConfig;
using nv::hybrid::WebViewErrorEvent;
using nv::hybrid::WebViewHostRegistration;
using nv::hybrid::WebViewLoadEndEvent;
using nv::hybrid::WebViewLoadStartEvent;
using nv::hybrid::WebViewMessageEvent;
using nv::hybrid::WebViewNavigationState;
using nv::hybrid::WebViewProvider;

WebViewConfig make_config(std::string url = "https://example.com/") {
  WebViewConfig cfg{};
  cfg.initialUrl = std::move(url);
  cfg.allowsBackForward = true;
  cfg.javascriptEnabled = true;
  cfg.userAgent = std::nullopt;
  cfg.dataPartition = std::nullopt;
  cfg.ephemeral = false;
  return cfg;
}

class MemoryWebViewProvider final : public WebViewProvider {
 public:
  struct Session {
    std::string url;
    std::vector<std::string> history;
    size_t idx = 0u;
    bool allows_bf = true;
    std::string last_message;
  };

  uint32_t next_id = 1u;
  std::unordered_map<uint32_t, Session> sessions;
  bool defer_eval = false;
  uint64_t last_cancelled = 0u;
  std::function<void(int32_t, std::string)> deferred_eval_cb;

  Session& require_session(uint32_t sid) {
    auto it = sessions.find(sid);
    if (it == sessions.end()) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "missing");
    return it->second;
  }

  WebViewCapabilities capabilities(NvSurfaceToken) override {
    return WebViewCapabilities{true, true, true, true, true, 0u, 0u, 0u};
  }

  uint32_t createSession(NvSurfaceToken, const WebViewConfig& cfg) override {
    if (!cfg.initialUrl.empty() && !cfg.initialUrl.starts_with("https://") &&
        !cfg.initialUrl.starts_with("http://") && cfg.initialUrl != "about:blank") {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "blocked url");
    }
    const uint32_t id = next_id++;
    Session s{};
    s.url = cfg.initialUrl.empty() ? "about:blank" : cfg.initialUrl;
    s.history.push_back(s.url);
    s.allows_bf = cfg.allowsBackForward;
    sessions.emplace(id, std::move(s));
    return id;
  }

  void closeSession(NvSurfaceToken, uint32_t sid) override {
    if (sessions.erase(sid) == 0u) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "missing");
  }

  void navigate(NvSurfaceToken, uint32_t sid, std::string_view url) override {
    if (!url.starts_with("https://") && !url.starts_with("http://") && url != "about:blank") {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "blocked url");
    }
    auto& s = require_session(sid);
    s.history.resize(s.idx + 1u);
    s.url = std::string(url);
    s.history.push_back(s.url);
    s.idx = s.history.size() - 1u;
  }

  void loadHtml(NvSurfaceToken, uint32_t sid, std::string_view, const std::optional<std::string>& base_url) override {
    auto& s = require_session(sid);
    s.url = base_url.has_value() ? std::string(*base_url) : "about:blank";
  }

  void reload(NvSurfaceToken, uint32_t sid) override { (void)require_session(sid); }
  void stopLoading(NvSurfaceToken, uint32_t sid) override { (void)require_session(sid); }

  void goBack(NvSurfaceToken, uint32_t sid) override {
    auto& s = require_session(sid);
    if (s.allows_bf && s.idx > 0u) {
      --s.idx;
      s.url = s.history[s.idx];
    }
  }

  void goForward(NvSurfaceToken, uint32_t sid) override {
    auto& s = require_session(sid);
    if (s.allows_bf && s.idx + 1u < s.history.size()) {
      ++s.idx;
      s.url = s.history[s.idx];
    }
  }

  void setAllowsBackForward(NvSurfaceToken, uint32_t sid, bool enabled) override {
    require_session(sid).allows_bf = enabled;
  }

  WebViewNavigationState navigationState(NvSurfaceToken, uint32_t sid) override {
    const auto& s = require_session(sid);
    return WebViewNavigationState{10000u, s.allows_bf && s.idx > 0u,
                                  s.allows_bf && s.idx + 1u < s.history.size(), false, true};
  }

  std::string currentUrl(NvSurfaceToken, uint32_t sid) override { return require_session(sid).url; }

  void postMessage(NvSurfaceToken, uint32_t sid, std::string_view msg) override {
    require_session(sid).last_message = std::string(msg);
  }

  void evaluateScript(NvSurfaceToken, uint64_t, uint32_t sid, std::string_view script,
                      std::function<void(int32_t, std::string)> on_done) override {
    if (!sessions.contains(sid)) {
      on_done(NV_MOD_NOT_FOUND, {});
      return;
    }
    if (defer_eval) {
      deferred_eval_cb = std::move(on_done);
      return;
    }
    on_done(NV_MOD_OK, std::string("eval:") + std::string(script));
  }

  void cancel(NvSurfaceToken, uint64_t req_id) override {
    last_cancelled = req_id;
    if (deferred_eval_cb) {
      auto cb = std::move(deferred_eval_cb);
      cb(NV_MOD_CANCELLED, {});
    }
  }
};

class MemoryWebViewTransport final : public nv::host::ServiceTransport {
 public:
  MemoryWebViewProvider backend;

  nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != WebViewClient::kServiceId) {
      return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_UNSUPPORTED, "svc"));
    }
    try {
      nv::host::WireReader r(request);
      nv::host::WireWriter w;
      switch (method_id) {
        case NV_MOD_WEB_VIEW_METHOD_CAPABILITIES:
          backend.capabilities({0u, 0u}).encode_wire(w);
          break;
        case NV_MOD_WEB_VIEW_METHOD_CREATE_SESSION:
          w.put_u32(backend.createSession({0u, 0u}, WebViewConfig::decode_wire(r)));
          break;
        case NV_MOD_WEB_VIEW_METHOD_CLOSE_SESSION:
          backend.closeSession({0u, 0u}, r.read_u32());
          break;
        case NV_MOD_WEB_VIEW_METHOD_NAVIGATE: {
          const uint32_t sid = r.read_u32();
          backend.navigate({0u, 0u}, sid, r.read_str());
          break;
        }
        case NV_MOD_WEB_VIEW_METHOD_NAVIGATION_STATE:
          backend.navigationState({0u, 0u}, r.read_u32()).encode_wire(w);
          break;
        case NV_MOD_WEB_VIEW_METHOD_CURRENT_URL: {
          const std::string u = backend.currentUrl({0u, 0u}, r.read_u32());
          return std::vector<uint8_t>(u.begin(), u.end());
        }
        case NV_MOD_WEB_VIEW_METHOD_POST_MESSAGE: {
          const uint32_t sid = r.read_u32();
          backend.postMessage({0u, 0u}, sid, r.read_str());
          break;
        }
        default:
          return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_UNSUPPORTED, "method"));
      }
      auto bytes = w.bytes();
      return std::vector<uint8_t>(bytes.begin(), bytes.end());
    } catch (const nv::host::DirectError& e) {
      return nv::host::Unexpected<nv::host::DirectError>(e);
    }
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError>)> on_done) override {
    if (service_id == WebViewClient::kServiceId && method_id == NV_MOD_WEB_VIEW_METHOD_EVALUATE_SCRIPT) {
      nv::host::WireReader r(request);
      const uint32_t sid = r.read_u32();
      const auto script = r.read_str();
      backend.evaluateScript({0u, 0u}, 1u, sid, script, [&](int32_t st, std::string out) {
        if (st < 0) {
          on_done(nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(st, "eval failed")));
        } else {
          on_done(std::vector<uint8_t>(out.begin(), out.end()));
        }
      });
      return {};
    }
    if (on_done) on_done(invoke_sync(service_id, method_id, request));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t service_id,
      std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> on_event) override {
    if (service_id != WebViewClient::kServiceId || !on_event) return {};
    const uint64_t id = ++next_sub_;
    subs_.push_back(Sub{id, std::move(on_event)});
    return nv::host::EventSubscription([this, id]() {
      for (size_t i = 0u; i < subs_.size(); ++i) {
        if (subs_[i].id == id) {
          subs_.erase(subs_.begin() + static_cast<ptrdiff_t>(i));
          break;
        }
      }
    });
  }

  void emit_raw(uint32_t eid, std::span<const uint8_t> payload) {
    auto snap = subs_;
    for (const auto& s : snap) s.fn(eid, 0u, payload);
  }

  void emit_load_start(uint32_t sid, std::string url) {
    nv::host::WireWriter w;
    WebViewLoadStartEvent{sid, std::move(url)}.encode_wire(w);
    emit_raw(NV_MOD_WEB_VIEW_EVENT_LOAD_START, w.bytes());
  }

  void emit_load_end(uint32_t sid, std::string url, bool back, bool fwd) {
    nv::host::WireWriter w;
    WebViewLoadEndEvent{sid, std::move(url), back, fwd}.encode_wire(w);
    emit_raw(NV_MOD_WEB_VIEW_EVENT_LOAD_END, w.bytes());
  }

  void emit_error(uint32_t sid, int32_t code, std::string msg) {
    nv::host::WireWriter w;
    WebViewErrorEvent{sid, code, std::move(msg)}.encode_wire(w);
    emit_raw(NV_MOD_WEB_VIEW_EVENT_ERROR, w.bytes());
  }

  void emit_message(uint32_t sid, std::string body) {
    nv::host::WireWriter w;
    WebViewMessageEvent{sid, std::move(body)}.encode_wire(w);
    emit_raw(NV_MOD_WEB_VIEW_EVENT_MESSAGE, w.bytes());
  }

  [[nodiscard]] size_t subscriber_count() const noexcept { return subs_.size(); }

 private:
  struct Sub {
    uint64_t id;
    std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> fn;
  };
  uint64_t next_sub_ = 0u;
  std::vector<Sub> subs_;
};

void test_in_process_and_default_registry() {
  auto provider = std::make_shared<MemoryWebViewProvider>();
  nv::host::ServiceRegistry::register_provider(WebViewClient::kServiceId, provider);
  WebViewClient client;

  assert(client.capabilities().value().supported);
  const uint32_t sid = client.create_session(make_config("https://example.com/")).value();
  assert(client.navigate(sid, "https://example.com/docs").has_value());
  assert(client.current_url(sid).value() == "https://example.com/docs");
  assert(client.navigation_state(sid).value().canGoBack);
  assert(client.go_back(sid).has_value());
  assert(client.current_url(sid).value() == "https://example.com/");
  assert(client.go_forward(sid).has_value());
  assert(client.post_message(sid, "hello").has_value());

  std::string eval_res;
  (void)client.evaluate_script(sid, "1+1", [&](auto r) {
    assert(r.has_value());
    eval_res = r.value();
  });
  assert(eval_res == "eval:1+1");

  // Cancellation
  provider->defer_eval = true;
  int32_t cancel_code = 0;
  auto h = client.evaluate_script(sid, "pending()", [&](auto r) {
    assert(!r.has_value());
    cancel_code = r.error().code();
  });
  h.cancel();
  assert(provider->last_cancelled != 0u && cancel_code == NV_MOD_CANCELLED);
  provider->defer_eval = false;

  assert(!client.navigate(sid, "javascript:alert(1)").has_value());
  assert(client.close_session(sid).has_value());
  nv::host::ServiceRegistry::unregister_provider(WebViewClient::kServiceId);
}

void test_wire_transport_and_events() {
  auto tx = std::make_shared<MemoryWebViewTransport>();
  WebViewClient client(tx);
  const uint32_t sid = client.create_session(make_config("https://example.com/")).value();
  assert(client.current_url(sid).value() == "https://example.com/");

  std::string eval_out;
  (void)client.evaluate_script(sid, "document.title", [&](auto r) {
    assert(r.has_value());
    eval_out = r.value();
  });
  assert(eval_out == "eval:document.title");

  std::vector<std::string> end_a;
  std::vector<std::string> end_b;
  std::vector<std::string> msgs;
  int start_hits = 0;
  int err_hits = 0;

  auto sub_a = client.on_load_end([&](const WebViewLoadEndEvent& ev) { end_a.push_back(ev.url); });
  {
    auto sub_b = client.on_load_end([&](const WebViewLoadEndEvent& ev) { end_b.push_back(ev.url); });
    auto sub_s = client.on_load_start([&](const WebViewLoadStartEvent&) { ++start_hits; });
    auto sub_m = client.on_message([&](const WebViewMessageEvent& ev) { msgs.push_back(ev.body); });
    auto sub_e = client.on_error([&](const WebViewErrorEvent&) { ++err_hits; });
    assert(tx->subscriber_count() == 5u);

    const std::vector<uint8_t> bad{0xFFu, 0x00u};
    tx->emit_raw(NV_MOD_WEB_VIEW_EVENT_LOAD_END, bad);
    tx->emit_load_start(sid, "https://example.com/a");
    tx->emit_load_end(sid, "https://example.com/a", true, false);
    tx->emit_message(sid, "pong");
    tx->emit_error(sid, NV_MOD_IO_ERROR, "timeout");
  }
  assert(tx->subscriber_count() == 1u);
  tx->emit_load_end(sid, "https://example.com/b", true, false);

  assert(end_a.size() == 2u && end_a[1] == "https://example.com/b");
  assert(end_b.size() == 1u && end_b[0] == "https://example.com/a");
  assert(msgs.size() == 1u && msgs[0] == "pong");
  assert(start_hits == 1 && err_hits == 1);
  sub_a.reset();

  std::deque<std::string> ring;
  size_t dropped = 0u;
  auto rsub = client.on_message([&](const WebViewMessageEvent& ev) {
    if (ring.size() >= 2u) { ring.pop_front(); ++dropped; }
    ring.push_back(ev.body);
  });
  for (int i = 1; i <= 5; ++i) tx->emit_message(sid, "m" + std::to_string(i));
  assert(dropped == 3u && ring.size() == 2u && ring[0] == "m4" && ring[1] == "m5");
  rsub.reset();
}

void test_live_runtime_router_transport() {
  auto rt = nv::host::testing::DynamicRuntime::open_from_env();
  assert(rt.has_value());
  auto session = rt->create_session();
  assert(session.has_value());

  MemoryWebViewProvider provider;
  WebViewHostRegistration reg(provider);
  assert(reg.register_with(rt->api()->register_host_ops, rt->api()->unregister_host_ops) >= 0);

  struct SyncWireReply {
    int32_t status = NV_MOD_INTERNAL_ERROR;
    std::vector<uint8_t> bytes;
  };
  NvHostCallbacks hcb{};
  hcb.host_ctx = const_cast<NvModWebViewHostOps*>(reg.ops());
  hcb.invoke = [](void* ctx, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                  NvBufferSlice req, uint8_t* out_buf, size_t out_cap, size_t* out_len) -> int32_t {
    if (service_id != WebViewClient::kServiceId) return NV_HOST_UNSUPPORTED;
    SyncWireReply reply{};
    auto on_done = [](void* done_ctx, uint64_t, int32_t st, const uint8_t* ptr, size_t len) noexcept {
      auto* r = static_cast<SyncWireReply*>(done_ctx);
      r->status = st;
      if (ptr != nullptr && len > 0u) r->bytes.assign(ptr, ptr + len);
    };
    const int32_t rc = WebViewHostRegistration::wire_to_direct_web_view(
        ctx, {0u, 0u}, request_id, method_id, req.ptr, req.len, on_done, &reply);
    if (rc < 0) return rc;
    if (reply.status < 0) return reply.status;
    if (out_len != nullptr) *out_len = reply.bytes.size();
    if (reply.bytes.size() > out_cap) return NV_HOST_BUFFER_TOO_SMALL;
    if (!reply.bytes.empty() && out_buf != nullptr) {
      std::memcpy(out_buf, reply.bytes.data(), reply.bytes.size());
    }
    return NV_HOST_OK;
  };
  assert(session->set_host_callbacks(&hcb) == NV_RUNTIME_OK);

  auto tx = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  WebViewClient client(tx);

  const uint32_t sid = client.create_session(make_config("https://example.com/")).value();
  assert(client.current_url(sid).value() == "https://example.com/");

  const NvDirectEventSink sink{nullptr, rt->api()->direct_event_emit};
  std::vector<std::string> seen_urls;
  auto sub = client.on_load_end([&](const WebViewLoadEndEvent& ev) { seen_urls.push_back(ev.url); });
  assert(WebViewHostRegistration::pushLoadEnd(sink, {0u, 0u}, sid, "https://example.com/", false, false) >= 0);
  assert(seen_urls.size() == 1u && seen_urls[0] == "https://example.com/");
  sub.reset();

  // Stress loop
  {
    std::atomic<bool> stop{false};
    std::atomic<size_t> hits{0u};
    std::vector<std::thread> workers;
    for (int t = 0; t < 4; ++t) {
      workers.emplace_back([&]() {
        for (int i = 0; i < 60; ++i) {
          auto s = client.on_message([&](const WebViewMessageEvent&) {
            hits.fetch_add(1u, std::memory_order_relaxed);
          });
          std::this_thread::yield();
          s.reset();
        }
      });
    }
    std::thread emitter([&]() {
      while (!stop.load(std::memory_order_relaxed)) {
        (void)WebViewHostRegistration::pushMessage(sink, {0u, 0u}, sid, "tick");
      }
    });
    for (auto& w : workers) w.join();
    stop.store(true, std::memory_order_relaxed);
    emitter.join();
    assert(hits.load(std::memory_order_relaxed) > 0u);
  }

  assert(client.close_session(sid).has_value());
  auto dangling = client.on_error([](const WebViewErrorEvent&) {});
  tx.reset();
  dangling.reset();
  (void)session->clear_host_callbacks();
  reg.unregister();
}

}  // namespace

int main() {
  test_in_process_and_default_registry();
  test_wire_transport_and_events();
  test_live_runtime_router_transport();
  std::cout << "webview C++ WebViewClient tests passed\n";
  return 0;
}
