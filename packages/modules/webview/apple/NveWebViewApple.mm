#import "NveWebViewApple.h"

#include <memory>
#include <utility>

static_assert(static_cast<int32_t>(NVE_WEBVIEW_APPLE_OK) == static_cast<int32_t>(NVE_MOD_OK), "status mismatch");
static_assert(static_cast<int32_t>(NVE_WEBVIEW_APPLE_UNSUPPORTED) == static_cast<int32_t>(NVE_MOD_UNSUPPORTED), "status mismatch");
static_assert(static_cast<int32_t>(NVE_WEBVIEW_APPLE_PERMISSION_DENIED) == static_cast<int32_t>(NVE_MOD_PERMISSION_DENIED), "status mismatch");
static_assert(static_cast<int32_t>(NVE_WEBVIEW_APPLE_INVALID_ARG) == static_cast<int32_t>(NVE_MOD_INVALID_ARG), "status mismatch");
static_assert(static_cast<int32_t>(NVE_WEBVIEW_APPLE_NOT_FOUND) == static_cast<int32_t>(NVE_MOD_NOT_FOUND), "status mismatch");
static_assert(static_cast<int32_t>(NVE_WEBVIEW_APPLE_CANCELLED) == static_cast<int32_t>(NVE_MOD_CANCELLED), "status mismatch");
static_assert(static_cast<int32_t>(NVE_WEBVIEW_APPLE_INTERNAL) == static_cast<int32_t>(NVE_MOD_INTERNAL_ERROR), "status mismatch");

namespace nve::webview::apple {

namespace {

[[noreturn]] void throw_status(int32_t st, const char* msg) {
  throw nve::host::DirectError(st, msg);
}

void check_status(int32_t st, const char* msg) {
  if (st != NVE_WEBVIEW_APPLE_OK) {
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
    : registry_(isolated ? nve_webview_apple_registry_create()
                         : nve_webview_apple_registry_shared()),
      owns_registry_(isolated) {}

AppleWebViewHost::~AppleWebViewHost() {
  setEventSink(NveDirectEventSink{nullptr, nullptr});
  if (owns_registry_ && registry_ != nullptr) {
    nve_webview_apple_registry_destroy(registry_);
    registry_ = nullptr;
  }
}

void AppleWebViewHost::setEventSink(NveDirectEventSink sink) noexcept {
  {
    std::lock_guard<std::mutex> lock(sink_mu_);
    event_sink_ = sink;
  }
  if (registry_ == nullptr) return;
  if (sink.emit_fn != nullptr) {
    NveWebViewAppleEventCallbacks cbs{};
    cbs.ctx = this;
    cbs.on_load_start = &AppleWebViewHost::onLoadStartCb;
    cbs.on_load_end = &AppleWebViewHost::onLoadEndCb;
    cbs.on_error = &AppleWebViewHost::onErrorCb;
    cbs.on_message = &AppleWebViewHost::onMessageCb;
    nve_webview_apple_set_event_callbacks(registry_, cbs);
  } else {
    NveWebViewAppleEventCallbacks empty{};
    nve_webview_apple_set_event_callbacks(registry_, empty);
  }
}

NveDirectEventSink AppleWebViewHost::snapshotSink() const noexcept {
  std::lock_guard<std::mutex> lock(sink_mu_);
  return event_sink_;
}

void AppleWebViewHost::onLoadStartCb(void* ctx, uint32_t sid, uint32_t rgen, uint32_t session_id,
                                     const char* url, size_t url_len) noexcept {
  auto* self = static_cast<AppleWebViewHost*>(ctx);
  if (self == nullptr) return;
  const NveDirectEventSink sink = self->snapshotSink();
  if (sink.emit_fn == nullptr) return;
  const std::string_view sv(url != nullptr ? url : "", url_len);
  (void)nve::hybrid::WebViewHostRegistration::pushLoadStart(
      sink, NveSurfaceToken{sid, rgen}, session_id, sv);
}

void AppleWebViewHost::onLoadEndCb(void* ctx, uint32_t sid, uint32_t rgen, uint32_t session_id,
                                   const char* url, size_t url_len, bool can_back,
                                   bool can_fwd) noexcept {
  auto* self = static_cast<AppleWebViewHost*>(ctx);
  if (self == nullptr) return;
  const NveDirectEventSink sink = self->snapshotSink();
  if (sink.emit_fn == nullptr) return;
  const std::string_view sv(url != nullptr ? url : "", url_len);
  (void)nve::hybrid::WebViewHostRegistration::pushLoadEnd(
      sink, NveSurfaceToken{sid, rgen}, session_id, sv, can_back, can_fwd);
}

void AppleWebViewHost::onErrorCb(void* ctx, uint32_t sid, uint32_t rgen, uint32_t session_id,
                                 int32_t code, const char* msg, size_t msg_len) noexcept {
  auto* self = static_cast<AppleWebViewHost*>(ctx);
  if (self == nullptr) return;
  const NveDirectEventSink sink = self->snapshotSink();
  if (sink.emit_fn == nullptr) return;
  const std::string_view sv(msg != nullptr ? msg : "", msg_len);
  (void)nve::hybrid::WebViewHostRegistration::pushError(
      sink, NveSurfaceToken{sid, rgen}, session_id, code, sv);
}

void AppleWebViewHost::onMessageCb(void* ctx, uint32_t sid, uint32_t rgen, uint32_t session_id,
                                   const char* body, size_t body_len) noexcept {
  auto* self = static_cast<AppleWebViewHost*>(ctx);
  if (self == nullptr) return;
  const NveDirectEventSink sink = self->snapshotSink();
  if (sink.emit_fn == nullptr) return;
  const std::string_view sv(body != nullptr ? body : "", body_len);
  (void)nve::hybrid::WebViewHostRegistration::pushMessage(
      sink, NveSurfaceToken{sid, rgen}, session_id, sv);
}

nve::hybrid::WebViewCapabilities AppleWebViewHost::capabilities(NveSurfaceToken /*surface*/) {
  const NveWebViewAppleCapabilities raw = nve_webview_apple_capabilities();
  nve::hybrid::WebViewCapabilities out{};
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

uint32_t AppleWebViewHost::createSession(NveSurfaceToken surface,
                                         const nve::hybrid::WebViewConfig& config) {
  uint32_t sid = 0u;
  const char* ua_ptr = config.userAgent.has_value() ? config.userAgent->data() : nullptr;
  const size_t ua_len = config.userAgent.has_value() ? config.userAgent->size() : 0u;
  const int32_t st = nve_webview_apple_create_session(
      registry_, surface.surface_id, surface.reload_gen, config.initialUrl.data(),
      config.initialUrl.size(), config.allowsBackForward, config.javascriptEnabled, ua_ptr, ua_len,
      &sid);
  check_status(st, "Apple WebView createSession failed");
  return sid;
}

void AppleWebViewHost::closeSession(NveSurfaceToken surface, uint32_t sessionId) {
  check_status(
      nve_webview_apple_close_session(registry_, surface.surface_id, surface.reload_gen, sessionId),
      "Apple WebView closeSession failed");
}

void AppleWebViewHost::navigate(NveSurfaceToken surface, uint32_t sessionId,
                                std::string_view url) {
  check_status(nve_webview_apple_navigate(registry_, surface.surface_id, surface.reload_gen,
                                          sessionId, url.data(), url.size()),
               "Apple WebView navigate failed");
}

void AppleWebViewHost::loadHtml(NveSurfaceToken surface, uint32_t sessionId, std::string_view html,
                                const std::optional<std::string>& baseUrl) {
  const char* base_ptr = baseUrl.has_value() ? baseUrl->data() : nullptr;
  const size_t base_len = baseUrl.has_value() ? baseUrl->size() : 0u;
  check_status(nve_webview_apple_load_html(registry_, surface.surface_id, surface.reload_gen,
                                           sessionId, html.data(), html.size(), base_ptr, base_len),
               "Apple WebView loadHtml failed");
}

void AppleWebViewHost::reload(NveSurfaceToken surface, uint32_t sessionId) {
  check_status(
      nve_webview_apple_reload(registry_, surface.surface_id, surface.reload_gen, sessionId),
      "Apple WebView reload failed");
}

void AppleWebViewHost::stopLoading(NveSurfaceToken surface, uint32_t sessionId) {
  check_status(
      nve_webview_apple_stop_loading(registry_, surface.surface_id, surface.reload_gen, sessionId),
      "Apple WebView stopLoading failed");
}

void AppleWebViewHost::goBack(NveSurfaceToken surface, uint32_t sessionId) {
  check_status(
      nve_webview_apple_go_back(registry_, surface.surface_id, surface.reload_gen, sessionId),
      "Apple WebView goBack failed");
}

void AppleWebViewHost::goForward(NveSurfaceToken surface, uint32_t sessionId) {
  check_status(
      nve_webview_apple_go_forward(registry_, surface.surface_id, surface.reload_gen, sessionId),
      "Apple WebView goForward failed");
}

void AppleWebViewHost::setAllowsBackForward(NveSurfaceToken surface, uint32_t sessionId,
                                            bool enabled) {
  check_status(nve_webview_apple_set_allows_back_forward(
                   registry_, surface.surface_id, surface.reload_gen, sessionId, enabled),
               "Apple WebView setAllowsBackForward failed");
}

nve::hybrid::WebViewNavigationState AppleWebViewHost::navigationState(NveSurfaceToken surface,
                                                                      uint32_t sessionId) {
  NveWebViewAppleNavState raw{};
  check_status(nve_webview_apple_navigation_state(registry_, surface.surface_id, surface.reload_gen,
                                                  sessionId, &raw),
               "Apple WebView navigationState failed");
  nve::hybrid::WebViewNavigationState out{};
  out.progressBps = raw.progress_bps;
  out.canGoBack = raw.can_go_back;
  out.canGoForward = raw.can_go_forward;
  out.isLoading = raw.is_loading;
  out.attached = raw.attached;
  return out;
}

std::string AppleWebViewHost::currentUrl(NveSurfaceToken surface, uint32_t sessionId) {
  std::string out;
  check_status(nve_webview_apple_current_url(registry_, surface.surface_id, surface.reload_gen,
                                             sessionId, &current_url_sink, &out),
               "Apple WebView currentUrl failed");
  return out;
}

void AppleWebViewHost::postMessage(NveSurfaceToken surface, uint32_t sessionId,
                                   std::string_view message) {
  check_status(nve_webview_apple_post_message(registry_, surface.surface_id, surface.reload_gen,
                                              sessionId, message.data(), message.size()),
               "Apple WebView postMessage failed");
}

void AppleWebViewHost::evaluateScript(NveSurfaceToken surface, uint64_t request_id,
                                      uint32_t sessionId, std::string_view script,
                                      std::function<void(int32_t, std::string)> on_done) {
  auto* box = new EvalDoneBox{std::move(on_done)};
  nve_webview_apple_evaluate_script(registry_, surface.surface_id, surface.reload_gen, request_id,
                                    sessionId, script.data(), script.size(), &eval_done_trampoline,
                                    box);
}

void AppleWebViewHost::onSurfaceTeardown(NveSurfaceToken surface) noexcept {
  nve_webview_apple_on_surface_teardown(registry_, surface.surface_id, surface.reload_gen);
}

void AppleWebViewHost::cancel(NveSurfaceToken /*surface*/, uint64_t request_id) {
  nve_webview_apple_cancel(registry_, request_id);
}

}  // namespace nve::webview::apple
