#import <nv/webview/apple/host.h>

#include <nv/host/service_registry.hpp>

#include <memory>
#include <mutex>
#include <utility>

static_assert(static_cast<int32_t>(NV_WEBVIEW_APPLE_OK) == static_cast<int32_t>(NV_MOD_OK), "status mismatch");
static_assert(static_cast<int32_t>(NV_WEBVIEW_APPLE_UNSUPPORTED) == static_cast<int32_t>(NV_MOD_UNSUPPORTED), "status mismatch");
static_assert(static_cast<int32_t>(NV_WEBVIEW_APPLE_PERMISSION_DENIED) == static_cast<int32_t>(NV_MOD_PERMISSION_DENIED), "status mismatch");
static_assert(static_cast<int32_t>(NV_WEBVIEW_APPLE_INVALID_ARG) == static_cast<int32_t>(NV_MOD_INVALID_ARG), "status mismatch");
static_assert(static_cast<int32_t>(NV_WEBVIEW_APPLE_NOT_FOUND) == static_cast<int32_t>(NV_MOD_NOT_FOUND), "status mismatch");
static_assert(static_cast<int32_t>(NV_WEBVIEW_APPLE_CANCELLED) == static_cast<int32_t>(NV_MOD_CANCELLED), "status mismatch");
static_assert(static_cast<int32_t>(NV_WEBVIEW_APPLE_INTERNAL) == static_cast<int32_t>(NV_MOD_INTERNAL_ERROR), "status mismatch");

namespace nv::webview::apple {

namespace {

[[noreturn]] void throw_status(int32_t st, const char* msg) {
  throw nv::host::DirectError(st, msg);
}

void check_status(int32_t st, const char* msg) {
  if (st != NV_WEBVIEW_APPLE_OK) {
    throw_status(st, msg);
  }
}

struct EvalDoneBox {
  std::function<void(int32_t, std::string)> on_done;
};

void eval_done_trampoline(void* ctx, int32_t status, const char* utf8, size_t len) noexcept {
  std::unique_ptr<EvalDoneBox> box(static_cast<EvalDoneBox*>(ctx));
  if (!box || !box->on_done) return;
  try {
    std::string out = (utf8 != nullptr && len > 0u) ? std::string(utf8, len) : std::string();
    box->on_done(status, std::move(out));
  } catch (...) {
  }
}

void current_url_sink(void* ctx, const char* utf8, size_t len) noexcept {
  auto* out = static_cast<std::string*>(ctx);
  if (out != nullptr && utf8 != nullptr && len > 0u) {
    out->assign(utf8, len);
  }
}

}  // namespace

AppleWebViewHost::AppleWebViewHost() noexcept : AppleWebViewHost(false) {}

AppleWebViewHost::AppleWebViewHost(bool isolated) noexcept
    : registry_(isolated ? nv_webview_apple_registry_create() : nullptr),
      owns_registry_(isolated) {}

NvWebViewAppleRegistry* AppleWebViewHost::ensureRegistry() const noexcept {
  if (auto* reg = registry_.load(std::memory_order_acquire); reg != nullptr) return reg;
  std::lock_guard<std::mutex> lock(init_mu_);
  if (auto* reg = registry_.load(std::memory_order_relaxed); reg != nullptr) return reg;
  if (destroyed_) return nullptr;
  auto* created = nv_webview_apple_registry_shared();
  const auto sink = snapshotSink();
  if (sink.emit_fn != nullptr) {
    const_cast<AppleWebViewHost*>(this)->bindCallbacks(created, sink);
  }
  registry_.store(created, std::memory_order_release);
  return created;
}

NvWebViewAppleRegistry* AppleWebViewHost::requireRegistry() const {
  auto* reg = ensureRegistry();
  if (reg == nullptr) {
    throw_status(NV_MOD_INTERNAL_ERROR, "Apple WebView host destroyed");
  }
  return reg;
}

NvWebViewAppleRegistry* AppleWebViewHost::registry() const noexcept { return ensureRegistry(); }

void AppleWebViewHost::bindCallbacks(NvWebViewAppleRegistry* reg, NvDirectEventSink sink) noexcept {
  if (reg == nullptr) return;
  if (sink.emit_fn != nullptr) {
    NvWebViewAppleEventCallbacks cbs{};
    cbs.ctx = this;
    cbs.on_load_start = &AppleWebViewHost::onLoadStartCb;
    cbs.on_load_end = &AppleWebViewHost::onLoadEndCb;
    cbs.on_error = &AppleWebViewHost::onErrorCb;
    cbs.on_message = &AppleWebViewHost::onMessageCb;
    nv_webview_apple_set_event_callbacks(reg, cbs);
  } else {
    nv_webview_apple_clear_callbacks(reg, this);
  }
}

AppleWebViewHost::~AppleWebViewHost() {
  NvWebViewAppleRegistry* reg = nullptr;
  {
    std::lock_guard<std::mutex> init_lock(init_mu_);
    destroyed_ = true;
    {
      std::lock_guard<std::mutex> sink_lock(sink_mu_);
      event_sink_ = NvDirectEventSink{nullptr, nullptr};
    }
    reg = registry_.exchange(nullptr, std::memory_order_acq_rel);
    if (reg != nullptr) {
      nv_webview_apple_clear_callbacks(reg, this);
    }
  }
  if (owns_registry_ && reg != nullptr) {
    nv_webview_apple_registry_destroy(reg);
  }
}

void AppleWebViewHost::setEventSink(NvDirectEventSink sink) noexcept {
  std::lock_guard<std::mutex> init_lock(init_mu_);
  if (destroyed_) return;
  {
    std::lock_guard<std::mutex> sink_lock(sink_mu_);
    event_sink_ = sink;
  }
  if (auto* reg = registry_.load(std::memory_order_relaxed); reg != nullptr) {
    bindCallbacks(reg, sink);
  }
}

NvDirectEventSink AppleWebViewHost::snapshotSink() const noexcept {
  std::lock_guard<std::mutex> lock(sink_mu_);
  return event_sink_;
}

void AppleWebViewHost::onLoadStartCb(void* ctx, uint32_t sid, uint32_t rgen, uint32_t session_id,
                                     const char* url, size_t url_len) noexcept {
  auto* self = static_cast<AppleWebViewHost*>(ctx);
  if (self == nullptr) return;
  const NvDirectEventSink sink = self->snapshotSink();
  if (sink.emit_fn == nullptr) return;
  const std::string_view sv(url != nullptr ? url : "", url_len);
  (void)nv::hybrid::WebViewHostRegistration::pushLoadStart(
      sink, NvSurfaceToken{sid, rgen}, session_id, sv);
}

void AppleWebViewHost::onLoadEndCb(void* ctx, uint32_t sid, uint32_t rgen, uint32_t session_id,
                                   const char* url, size_t url_len, bool can_back,
                                   bool can_fwd) noexcept {
  auto* self = static_cast<AppleWebViewHost*>(ctx);
  if (self == nullptr) return;
  const NvDirectEventSink sink = self->snapshotSink();
  if (sink.emit_fn == nullptr) return;
  const std::string_view sv(url != nullptr ? url : "", url_len);
  (void)nv::hybrid::WebViewHostRegistration::pushLoadEnd(
      sink, NvSurfaceToken{sid, rgen}, session_id, sv, can_back, can_fwd);
}

void AppleWebViewHost::onErrorCb(void* ctx, uint32_t sid, uint32_t rgen, uint32_t session_id,
                                 int32_t code, const char* msg, size_t msg_len) noexcept {
  auto* self = static_cast<AppleWebViewHost*>(ctx);
  if (self == nullptr) return;
  const NvDirectEventSink sink = self->snapshotSink();
  if (sink.emit_fn == nullptr) return;
  const std::string_view sv(msg != nullptr ? msg : "", msg_len);
  (void)nv::hybrid::WebViewHostRegistration::pushError(
      sink, NvSurfaceToken{sid, rgen}, session_id, code, sv);
}

void AppleWebViewHost::onMessageCb(void* ctx, uint32_t sid, uint32_t rgen, uint32_t session_id,
                                   const char* body, size_t body_len) noexcept {
  auto* self = static_cast<AppleWebViewHost*>(ctx);
  if (self == nullptr) return;
  const NvDirectEventSink sink = self->snapshotSink();
  if (sink.emit_fn == nullptr) return;
  const std::string_view sv(body != nullptr ? body : "", body_len);
  (void)nv::hybrid::WebViewHostRegistration::pushMessage(
      sink, NvSurfaceToken{sid, rgen}, session_id, sv);
}

nv::hybrid::WebViewCapabilities AppleWebViewHost::capabilities(NvSurfaceToken /*surface*/) {
  const NvWebViewAppleCapabilities raw = nv_webview_apple_capabilities();
  nv::hybrid::WebViewCapabilities out{};
  out.supported = raw.supported;
  out.supportsEvaluateScript = raw.supports_evaluate_script;
  out.supportsPostMessage = raw.supports_post_message;
  out.supportsHistoryQuery = raw.supports_history_query;
  out.supportsLoadHtml = raw.supports_load_html;
  out.reserved0 = 0u;
  out.reserved1 = 0u;
  out.reserved2 = 0u;
  return out;
}

uint32_t AppleWebViewHost::createSession(NvSurfaceToken surface,
                                         const nv::hybrid::WebViewConfig& config) {
  uint32_t sid = 0u;
  const char* ua_ptr = config.userAgent.has_value() ? config.userAgent->data() : nullptr;
  const size_t ua_len = config.userAgent.has_value() ? config.userAgent->size() : 0u;
  const bool has_part = config.dataPartition.has_value();
  const char* part_ptr = has_part ? config.dataPartition->data() : nullptr;
  const size_t part_len = has_part ? config.dataPartition->size() : 0u;
  const int32_t st = nv_webview_apple_create_session(
      requireRegistry(), surface.surface_id, surface.reload_gen, config.initialUrl.data(),
      config.initialUrl.size(), config.allowsBackForward, config.javascriptEnabled, ua_ptr, ua_len,
      has_part, part_ptr, part_len, config.ephemeral, &sid);
  check_status(st, "Apple WebView createSession failed");
  return sid;
}

void AppleWebViewHost::closeSession(NvSurfaceToken surface, uint32_t sessionId) {
  check_status(
      nv_webview_apple_close_session(requireRegistry(), surface.surface_id, surface.reload_gen, sessionId),
      "Apple WebView closeSession failed");
}

void AppleWebViewHost::navigate(NvSurfaceToken surface, uint32_t sessionId,
                                std::string_view url) {
  check_status(nv_webview_apple_navigate(requireRegistry(), surface.surface_id, surface.reload_gen,
                                          sessionId, url.data(), url.size()),
               "Apple WebView navigate failed");
}

void AppleWebViewHost::loadHtml(NvSurfaceToken surface, uint32_t sessionId, std::string_view html,
                                const std::optional<std::string>& baseUrl) {
  const char* base_ptr = baseUrl.has_value() ? baseUrl->data() : nullptr;
  const size_t base_len = baseUrl.has_value() ? baseUrl->size() : 0u;
  check_status(nv_webview_apple_load_html(requireRegistry(), surface.surface_id, surface.reload_gen,
                                           sessionId, html.data(), html.size(), base_ptr, base_len),
               "Apple WebView loadHtml failed");
}

void AppleWebViewHost::reload(NvSurfaceToken surface, uint32_t sessionId) {
  check_status(
      nv_webview_apple_reload(requireRegistry(), surface.surface_id, surface.reload_gen, sessionId),
      "Apple WebView reload failed");
}

void AppleWebViewHost::stopLoading(NvSurfaceToken surface, uint32_t sessionId) {
  check_status(
      nv_webview_apple_stop_loading(requireRegistry(), surface.surface_id, surface.reload_gen, sessionId),
      "Apple WebView stopLoading failed");
}

void AppleWebViewHost::goBack(NvSurfaceToken surface, uint32_t sessionId) {
  check_status(
      nv_webview_apple_go_back(requireRegistry(), surface.surface_id, surface.reload_gen, sessionId),
      "Apple WebView goBack failed");
}

void AppleWebViewHost::goForward(NvSurfaceToken surface, uint32_t sessionId) {
  check_status(
      nv_webview_apple_go_forward(requireRegistry(), surface.surface_id, surface.reload_gen, sessionId),
      "Apple WebView goForward failed");
}

void AppleWebViewHost::setAllowsBackForward(NvSurfaceToken surface, uint32_t sessionId,
                                            bool enabled) {
  check_status(nv_webview_apple_set_allows_back_forward(
                   requireRegistry(), surface.surface_id, surface.reload_gen, sessionId, enabled),
               "Apple WebView setAllowsBackForward failed");
}

nv::hybrid::WebViewNavigationState AppleWebViewHost::navigationState(NvSurfaceToken surface,
                                                                      uint32_t sessionId) {
  NvWebViewAppleNavState raw{};
  check_status(nv_webview_apple_navigation_state(requireRegistry(), surface.surface_id, surface.reload_gen,
                                                  sessionId, &raw),
               "Apple WebView navigationState failed");
  nv::hybrid::WebViewNavigationState out{};
  out.progressBps = raw.progress_bps;
  out.canGoBack = raw.can_go_back;
  out.canGoForward = raw.can_go_forward;
  out.isLoading = raw.is_loading;
  out.attached = raw.attached;
  return out;
}

std::string AppleWebViewHost::currentUrl(NvSurfaceToken surface, uint32_t sessionId) {
  std::string out;
  check_status(nv_webview_apple_current_url(requireRegistry(), surface.surface_id, surface.reload_gen,
                                             sessionId, &current_url_sink, &out),
               "Apple WebView currentUrl failed");
  return out;
}

void AppleWebViewHost::postMessage(NvSurfaceToken surface, uint32_t sessionId,
                                   std::string_view message) {
  check_status(nv_webview_apple_post_message(requireRegistry(), surface.surface_id, surface.reload_gen,
                                              sessionId, message.data(), message.size()),
               "Apple WebView postMessage failed");
}

void AppleWebViewHost::evaluateScript(NvSurfaceToken surface, uint64_t request_id,
                                      uint32_t sessionId, std::string_view script,
                                      std::function<void(int32_t, std::string)> on_done) {
  auto* reg = ensureRegistry();
  if (reg == nullptr) {
    if (on_done) on_done(NV_MOD_CANCELLED, {});
    return;
  }
  auto* box = new EvalDoneBox{std::move(on_done)};
  nv_webview_apple_evaluate_script(reg, surface.surface_id, surface.reload_gen, request_id,
                                    sessionId, script.data(), script.size(), &eval_done_trampoline,
                                    box);
}

void AppleWebViewHost::onSurfaceTeardown(NvSurfaceToken surface) noexcept {
  if (auto* reg = registry_.load(std::memory_order_acquire); reg != nullptr) {
    nv_webview_apple_on_surface_teardown(reg, surface.surface_id, surface.reload_gen);
  }
}

void AppleWebViewHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  if (auto* reg = registry_.load(std::memory_order_acquire); reg != nullptr) {
    nv_webview_apple_cancel(reg, request_id);
  }
}

namespace {
struct WebViewAppleDefaultState {
  std::mutex mu;
  std::shared_ptr<AppleWebViewHost> host;
  std::shared_ptr<nv::host::LocalEventHub> hub;
};
WebViewAppleDefaultState& default_webview_state() {
  static auto* s = new WebViewAppleDefaultState();
  return *s;
}
std::shared_ptr<AppleWebViewHost> shared_default_webview_host() {
  auto& st = default_webview_state();
  std::lock_guard<std::mutex> lock(st.mu);
  if (!st.host) {
    st.host = std::make_shared<AppleWebViewHost>();
    if (st.hub) st.host->setEventSink(st.hub->direct_event_sink());
  }
  return st.host;
}
struct WebViewAppleAutoRegister {
  WebViewAppleAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::WebViewProvider>(
        nv::hybrid::WebViewClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::WebViewProvider> {
          return shared_default_webview_host();
        });
    nv::host::ServiceRegistry::register_default_event_transport_factory(
        nv::hybrid::WebViewClient::kServiceId,
        []() -> std::shared_ptr<nv::host::ServiceTransport> {
          auto& st = default_webview_state();
          std::lock_guard<std::mutex> lock(st.mu);
          if (!st.hub) st.hub = std::make_shared<nv::host::LocalEventHub>();
          if (st.host) st.host->setEventSink(st.hub->direct_event_sink());
          return st.hub;
        });
  }
};
const WebViewAppleAutoRegister g_webview_apple_autoregister{};
}  // namespace

}  // namespace nv::webview::apple

extern "C" void nv_webview_apple_autoregister_anchor() noexcept {}
