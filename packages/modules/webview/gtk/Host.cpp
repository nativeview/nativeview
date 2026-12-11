// Real GTK4 WebKitGTK 6.0 Direct-FFI WebView host (`0x001B`, `surface_scoped = true`).
// When `NV_HAS_WEBKITGTK == 0`, honestly reports `supported = false` and `NV_MOD_UNSUPPORTED`.
#include <nv/webview/gtk/host.hpp>

#include <nv/webview/helpers.hpp>
#include <nv/webview/validation.hpp>

#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
#include <webkit/webkit.h>
#endif

#include <mutex>
#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nv::webview_gtk {

namespace hy = nv::hybrid;
namespace wv = nv::webview_cxx;

#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
namespace {
void unparent_from_box(GtkWidget* w) noexcept {
  if (w == nullptr) return;
  if (GtkWidget* p = gtk_widget_get_parent(w); p != nullptr) {
    if (GTK_IS_BOX(p)) {
      gtk_box_remove(GTK_BOX(p), w);
    } else {
      gtk_widget_unparent(w);
    }
  }
}
}  // namespace
#endif

struct GtkWebViewSession {
  uint32_t session_id = 0u;
  NvSurfaceToken owner{0u, 0u};
  std::weak_ptr<GtkWebViewRegistry> registry;
  bool allows_back_forward = true;
  bool javascript_enabled = true;
  bool ephemeral = false;
  bool is_loading = false;
  bool attached = false;
  uint32_t progress_bps = 0u;
  std::string last_url;
  std::optional<std::string> data_partition;
  GtkWidget* container = nullptr;
#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
  WebKitWebView* web_view = nullptr;
  WebKitUserContentManager* content_manager = nullptr;
  WebKitNetworkSession* network_session = nullptr;
  gulong h_decide_policy = 0u;
  gulong h_load_changed = 0u;
  gulong h_load_failed = 0u;
  gulong h_progress = 0u;
  gulong h_script_msg = 0u;
#endif
};

class GtkWebViewRegistry : public std::enable_shared_from_this<GtkWebViewRegistry> {
 public:
  ~GtkWebViewRegistry() { teardown_all(); }

  void set_sink(NvDirectEventSink sink) noexcept {
    std::lock_guard<std::mutex> lock(sink_mu_);
    sink_ = sink;
  }

  [[nodiscard]] NvDirectEventSink sink() const noexcept {
    std::lock_guard<std::mutex> lock(sink_mu_);
    return sink_;
  }

  void teardown_session(const std::shared_ptr<GtkWebViewSession>& s) noexcept {
    if (!s) return;
    evals_.cancel_for_session(s->session_id);
#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
    std::vector<GCancellable*> to_cancel;
    {
      std::lock_guard<std::mutex> lock(cancellable_mu_);
      for (auto it = cancellables_.begin(); it != cancellables_.end();) {
        if (it->second.session_id == s->session_id) {
          to_cancel.push_back(it->second.cancellable);
          it = cancellables_.erase(it);
        } else {
          ++it;
        }
      }
    }
    for (GCancellable* c : to_cancel) {
      g_cancellable_cancel(c);
      g_object_unref(c);
    }
    if (s->content_manager != nullptr) {
      if (s->h_script_msg != 0u) {
        g_signal_handler_disconnect(s->content_manager, s->h_script_msg);
        s->h_script_msg = 0u;
      }
      webkit_user_content_manager_unregister_script_message_handler(
          s->content_manager, "nativeview", nullptr);
      g_object_unref(s->content_manager);
      s->content_manager = nullptr;
    }
    if (s->web_view != nullptr) {
      if (s->h_decide_policy != 0u) g_signal_handler_disconnect(s->web_view, s->h_decide_policy);
      if (s->h_load_changed != 0u) g_signal_handler_disconnect(s->web_view, s->h_load_changed);
      if (s->h_load_failed != 0u) g_signal_handler_disconnect(s->web_view, s->h_load_failed);
      if (s->h_progress != 0u) g_signal_handler_disconnect(s->web_view, s->h_progress);
      s->h_decide_policy = s->h_load_changed = s->h_load_failed = s->h_progress = 0u;
      webkit_web_view_stop_loading(s->web_view);
      unparent_from_box(GTK_WIDGET(s->web_view));
      g_object_unref(s->web_view);
      s->web_view = nullptr;
    }
    if (s->network_session != nullptr) {
      g_object_unref(s->network_session);
      s->network_session = nullptr;
    }
#endif
    s->container = nullptr;
    s->attached = false;
  }

  void teardown_all() noexcept {
    evals_.close_all();
    for (auto& s : sessions_.take_all()) teardown_session(s);
#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
    {
      std::lock_guard<std::mutex> lock(partition_mu_);
      for (auto& [_, ns] : partition_sessions_) {
        if (ns != nullptr) g_object_unref(ns);
      }
      partition_sessions_.clear();
    }
#endif
  }

#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
  WebKitNetworkSession* acquire_partition_network_session(const std::string& partition) {
    std::lock_guard<std::mutex> lock(partition_mu_);
    if (const auto it = partition_sessions_.find(partition); it != partition_sessions_.end()) {
      return WEBKIT_NETWORK_SESSION(g_object_ref(it->second));
    }
    gchar* data_dir = g_build_filename(g_get_user_data_dir(), "nv-webview", partition.c_str(), nullptr);
    gchar* cache_dir = g_build_filename(g_get_user_cache_dir(), "nv-webview", partition.c_str(), nullptr);
    (void)g_mkdir_with_parents(data_dir, 0700);
    (void)g_mkdir_with_parents(cache_dir, 0700);
    WebKitNetworkSession* ns = webkit_network_session_new(data_dir, cache_dir);
    g_free(data_dir);
    g_free(cache_dir);
    if (ns == nullptr) return nullptr;
    partition_sessions_.emplace(partition, ns);
    return WEBKIT_NETWORK_SESSION(g_object_ref(ns));
  }
#endif

  wv::SessionTable<GtkWebViewSession> sessions_;
  wv::EvalCancelTracker evals_;

#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
  struct ActiveCancel {
    uint32_t session_id = 0u;
    GCancellable* cancellable = nullptr;
  };
  std::mutex cancellable_mu_;
  std::unordered_map<uint64_t, ActiveCancel> cancellables_;
  std::mutex partition_mu_;
  std::unordered_map<std::string, WebKitNetworkSession*> partition_sessions_;
#endif

 private:
  mutable std::mutex sink_mu_;
  NvDirectEventSink sink_{nullptr, nullptr};
};

#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
namespace {

gboolean on_decide_policy(WebKitWebView*, WebKitPolicyDecision* decision,
                          WebKitPolicyDecisionType type, gpointer) {
  if (type != WEBKIT_POLICY_DECISION_TYPE_NAVIGATION_ACTION &&
      type != WEBKIT_POLICY_DECISION_TYPE_NEW_WINDOW_ACTION) {
    return FALSE;
  }
  auto* nav = WEBKIT_NAVIGATION_POLICY_DECISION(decision);
  WebKitNavigationAction* action = webkit_navigation_policy_decision_get_navigation_action(nav);
  WebKitURIRequest* req = action ? webkit_navigation_action_get_request(action) : nullptr;
  const char* uri = req ? webkit_uri_request_get_uri(req) : nullptr;
  if (uri == nullptr || !wv::is_safe_url(uri)) {
    webkit_policy_decision_ignore(decision);
    return TRUE;
  }
  return FALSE;
}

void destroy_weak_session(gpointer p, GClosure*) {
  delete static_cast<std::weak_ptr<GtkWebViewSession>*>(p);
}

std::shared_ptr<GtkWebViewSession> lock_weak_session(gpointer data) noexcept {
  auto* weak = static_cast<std::weak_ptr<GtkWebViewSession>*>(data);
  return weak != nullptr ? weak->lock() : nullptr;
}

void on_load_changed(WebKitWebView* view, WebKitLoadEvent ev, gpointer data) {
  auto s = lock_weak_session(data);
  if (!s) return;
  auto reg = s->registry.lock();
  if (!reg) return;
  const char* raw_uri = webkit_web_view_get_uri(view);
  const std::string url = (raw_uri != nullptr && raw_uri[0] != '\0') ? std::string(raw_uri)
                                                                     : s->last_url;
  const NvDirectEventSink sink = reg->sink();
  if (ev == WEBKIT_LOAD_STARTED) {
    s->is_loading = true;
    if (sink.emit_fn != nullptr && s->owner.surface_id != 0u) {
      (void)hy::WebViewHostRegistration::pushLoadStart(sink, s->owner, s->session_id, url);
    }
  } else if (ev == WEBKIT_LOAD_FINISHED) {
    s->is_loading = false;
    s->progress_bps = 10000u;
    if (!url.empty()) s->last_url = url;
    const bool can_back = s->allows_back_forward && (webkit_web_view_can_go_back(view) != FALSE);
    const bool can_fwd = s->allows_back_forward && (webkit_web_view_can_go_forward(view) != FALSE);
    if (sink.emit_fn != nullptr && s->owner.surface_id != 0u) {
      (void)hy::WebViewHostRegistration::pushLoadEnd(sink, s->owner, s->session_id, url, can_back,
                                                     can_fwd);
    }
  }
}

gboolean on_load_failed(WebKitWebView*, WebKitLoadEvent, const gchar*, GError* err, gpointer data) {
  auto s = lock_weak_session(data);
  if (!s) return FALSE;
  s->is_loading = false;
  auto reg = s->registry.lock();
  if (!reg) return FALSE;
  const NvDirectEventSink sink = reg->sink();
  if (sink.emit_fn != nullptr && s->owner.surface_id != 0u) {
    const int32_t code = err != nullptr ? static_cast<int32_t>(err->code) : -1;
    const char* msg = (err != nullptr && err->message != nullptr) ? err->message
                                                                  : "WebKitGTK load failed";
    (void)hy::WebViewHostRegistration::pushError(sink, s->owner, s->session_id, code, msg);
  }
  return FALSE;
}

void on_progress_notify(GObject* obj, GParamSpec*, gpointer data) {
  auto s = lock_weak_session(data);
  if (!s) return;
  const double p = webkit_web_view_get_estimated_load_progress(WEBKIT_WEB_VIEW(obj));
  s->progress_bps = wv::progress_fraction_to_bps(p);
}

void on_script_message(WebKitUserContentManager*, JSCValue* value, gpointer data) {
  auto s = lock_weak_session(data);
  if (!s || value == nullptr) return;
  auto reg = s->registry.lock();
  if (!reg) return;
  const NvDirectEventSink sink = reg->sink();
  if (sink.emit_fn == nullptr || s->owner.surface_id == 0u) return;
  char* raw = jsc_value_is_string(value) ? jsc_value_to_string(value)
                                         : jsc_value_to_json(value, 0u);
  if (raw == nullptr) raw = jsc_value_to_string(value);
  if (raw == nullptr) return;
  const std::string_view bounded = wv::clamp_message_body(raw);
  (void)hy::WebViewHostRegistration::pushMessage(sink, s->owner, s->session_id, bounded);
  g_free(raw);
}

struct EvalBox {
  std::weak_ptr<GtkWebViewRegistry> registry;
  uint64_t request_id = 0u;
};

void on_eval_finished(GObject* src, GAsyncResult* res, gpointer user_data) {
  std::unique_ptr<EvalBox> box(static_cast<EvalBox*>(user_data));
  auto reg = box ? box->registry.lock() : nullptr;
  GError* err = nullptr;
  JSCValue* val = webkit_web_view_evaluate_javascript_finish(WEBKIT_WEB_VIEW(src), res, &err);
  if (reg) {
    std::lock_guard<std::mutex> lock(reg->cancellable_mu_);
    if (const auto it = reg->cancellables_.find(box->request_id); it != reg->cancellables_.end()) {
      g_object_unref(it->second.cancellable);
      reg->cancellables_.erase(it);
    }
  }
  int32_t status = NV_MOD_OK;
  std::string result;
  if (err != nullptr) {
    status = g_error_matches(err, G_IO_ERROR, G_IO_ERROR_CANCELLED) ? NV_MOD_CANCELLED
                                                                     : NV_MOD_INTERNAL_ERROR;
    g_error_free(err);
  } else if (val != nullptr) {
    if (jsc_value_is_undefined(val)) {
      result = "undefined";
    } else if (jsc_value_is_null(val)) {
      result = "null";
    } else if (jsc_value_is_string(val)) {
      if (char* str = jsc_value_to_string(val)) {
        result = str;
        g_free(str);
      }
    } else if (char* json = jsc_value_to_json(val, 0u)) {
      result = json;
      g_free(json);
    } else if (char* str = jsc_value_to_string(val)) {
      result = str;
      g_free(str);
    }
    g_object_unref(val);
  } else {
    result = "undefined";
  }
  if (reg) {
    (void)reg->evals_.complete(box->request_id, status, std::move(result));
  }
}

}  // namespace
#endif  // NV_HAS_WEBKITGTK

std::shared_ptr<GtkWebViewRegistry> shared_registry() {
  static auto* const kShared = new std::shared_ptr<GtkWebViewRegistry>(
      std::make_shared<GtkWebViewRegistry>());
  return *kShared;
}

std::shared_ptr<GtkWebViewRegistry> create_isolated_registry() {
  return std::make_shared<GtkWebViewRegistry>();
}

bool attach_session_widget(const std::shared_ptr<GtkWebViewRegistry>& registry, uint32_t session_id,
                           GtkWidget* container_box, bool scrollable) noexcept {
  (void)scrollable;
  if (!registry || container_box == nullptr || session_id == 0u) return false;
  auto s = registry->sessions_.find_any(session_id);
  if (!s) return false;
#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
  if (s->web_view == nullptr) return false;
  GtkWidget* w = GTK_WIDGET(s->web_view);
  GtkWidget* parent = gtk_widget_get_parent(w);
  if (parent != container_box) {
    unparent_from_box(w);
    gtk_widget_set_hexpand(w, TRUE);
    gtk_widget_set_vexpand(w, TRUE);
    gtk_box_append(GTK_BOX(container_box), w);
  }
  s->container = container_box;
  s->attached = true;
  return true;
#else
  return false;
#endif
}

void detach_session_widget(const std::shared_ptr<GtkWebViewRegistry>& registry, uint32_t session_id,
                           GtkWidget* container_box) noexcept {
  if (!registry || session_id == 0u) return;
  auto s = registry->sessions_.find_any(session_id);
  if (!s) return;
#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
  if (s->web_view != nullptr && (container_box == nullptr || s->container == container_box)) {
    unparent_from_box(GTK_WIDGET(s->web_view));
    s->container = nullptr;
    s->attached = false;
  }
#else
  (void)container_box;
  s->container = nullptr;
  s->attached = false;
#endif
}

size_t registry_session_count(const std::shared_ptr<GtkWebViewRegistry>& registry) noexcept {
  return registry ? registry->sessions_.count() : 0u;
}

GtkWebViewHost::GtkWebViewHost() : GtkWebViewHost(shared_registry()) {}

GtkWebViewHost::GtkWebViewHost(std::shared_ptr<GtkWebViewRegistry> registry)
    : registry_(registry ? std::move(registry) : create_isolated_registry()) {}

GtkWebViewHost::~GtkWebViewHost() { set_event_sink(NvDirectEventSink{nullptr, nullptr}); }

void GtkWebViewHost::set_event_sink(NvDirectEventSink sink) noexcept {
  if (registry_) registry_->set_sink(sink);
}

hy::WebViewCapabilities GtkWebViewHost::capabilities(NvSurfaceToken) {
#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
  return wv::make_supported_capabilities();
#else
  return wv::make_unsupported_capabilities();
#endif
}

uint32_t GtkWebViewHost::createSession(NvSurfaceToken surface, const hy::WebViewConfig& config) {
  const std::string initial_url = wv::validate_config_or_throw(config);
#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
  auto s = std::make_shared<GtkWebViewSession>();
  s->registry = registry_;
  s->allows_back_forward = config.allowsBackForward;
  s->javascript_enabled = config.javascriptEnabled;
  s->ephemeral = config.ephemeral;
  s->data_partition = config.dataPartition;
  s->last_url = initial_url;

  WebKitNetworkSession* net_session = nullptr;
  if (config.ephemeral) {
    net_session = webkit_network_session_new_ephemeral();
  } else if (config.dataPartition.has_value()) {
    net_session = registry_->acquire_partition_network_session(*config.dataPartition);
  }
  if ((config.ephemeral || config.dataPartition.has_value()) && net_session == nullptr) {
    throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "failed to create WebKitNetworkSession");
  }

  WebKitUserContentManager* ucm = webkit_user_content_manager_new();
  webkit_user_content_manager_register_script_message_handler(ucm, "nativeview", nullptr);
  WebKitSettings* settings = webkit_settings_new();
  webkit_settings_set_enable_javascript(settings, config.javascriptEnabled ? TRUE : FALSE);
  if (config.userAgent.has_value() && !config.userAgent->empty()) {
    webkit_settings_set_user_agent(settings, config.userAgent->c_str());
  }
  WebKitWebView* view = net_session != nullptr
      ? WEBKIT_WEB_VIEW(g_object_new(WEBKIT_TYPE_WEB_VIEW, "user-content-manager", ucm,
                                     "settings", settings, "network-session", net_session, nullptr))
      : WEBKIT_WEB_VIEW(g_object_new(WEBKIT_TYPE_WEB_VIEW, "user-content-manager", ucm,
                                     "settings", settings, nullptr));
  g_object_unref(settings);
  if (view == nullptr) {
    if (net_session != nullptr) g_object_unref(net_session);
    g_object_unref(ucm);
    throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "failed to create WebKitWebView");
  }
  g_object_ref_sink(view);
  s->web_view = view;
  s->content_manager = ucm;
  s->network_session = net_session;
  s->h_decide_policy = g_signal_connect(view, "decide-policy", G_CALLBACK(&on_decide_policy), nullptr);
  auto connect_weak = [&](gpointer obj, const char* sig, GCallback cb) {
    return g_signal_connect_data(obj, sig, cb, new std::weak_ptr<GtkWebViewSession>(s),
                                 &destroy_weak_session, static_cast<GConnectFlags>(0));
  };
  s->h_load_changed = connect_weak(view, "load-changed", G_CALLBACK(&on_load_changed));
  s->h_load_failed = connect_weak(view, "load-failed", G_CALLBACK(&on_load_failed));
  s->h_progress = connect_weak(view, "notify::estimated-load-progress", G_CALLBACK(&on_progress_notify));
  s->h_script_msg = connect_weak(ucm, "script-message-received::nativeview", G_CALLBACK(&on_script_message));

  const uint32_t sid = registry_->sessions_.insert(surface, s);
  webkit_web_view_load_uri(view, initial_url.c_str());
  return sid;
#else
  (void)surface;
  (void)initial_url;
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED,
                              "WebKitGTK 6.0 (webkitgtk-6.0) is not installed on this host");
#endif
}

void GtkWebViewHost::closeSession(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.take_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  registry_->teardown_session(s);
}

void GtkWebViewHost::navigate(NvSurfaceToken surface, uint32_t sessionId, std::string_view url) {
  const std::string clean = wv::validate_url_or_throw(url);
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
  s->last_url = clean;
  webkit_web_view_load_uri(s->web_view, clean.c_str());
#endif
}

void GtkWebViewHost::loadHtml(NvSurfaceToken surface, uint32_t sessionId, std::string_view html,
                              const std::optional<std::string>& baseUrl) {
  const auto clean_base = wv::validate_base_url_or_throw(baseUrl);
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
  const std::string html_copy(html);
  s->last_url = clean_base.value_or("about:blank");
  webkit_web_view_load_html(s->web_view, html_copy.c_str(),
                            clean_base ? clean_base->c_str() : nullptr);
#else
  (void)html;
#endif
}

void GtkWebViewHost::reload(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
  webkit_web_view_reload(s->web_view);
#endif
}

void GtkWebViewHost::stopLoading(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
  webkit_web_view_stop_loading(s->web_view);
  s->is_loading = false;
#endif
}

void GtkWebViewHost::goBack(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  if (!s->allows_back_forward) {
    throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED, "back/forward navigation disabled");
  }
#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
  if (webkit_web_view_can_go_back(s->web_view)) webkit_web_view_go_back(s->web_view);
#endif
}

void GtkWebViewHost::goForward(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  if (!s->allows_back_forward) {
    throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED, "back/forward navigation disabled");
  }
#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
  if (webkit_web_view_can_go_forward(s->web_view)) webkit_web_view_go_forward(s->web_view);
#endif
}

void GtkWebViewHost::setAllowsBackForward(NvSurfaceToken surface, uint32_t sessionId,
                                          bool enabled) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  s->allows_back_forward = enabled;
}

hy::WebViewNavigationState GtkWebViewHost::navigationState(NvSurfaceToken surface,
                                                           uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  hy::WebViewNavigationState st{};
  st.progressBps = s->progress_bps;
  st.isLoading = s->is_loading;
  st.attached = s->attached;
#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
  st.canGoBack = s->allows_back_forward && (webkit_web_view_can_go_back(s->web_view) != FALSE);
  st.canGoForward =
      s->allows_back_forward && (webkit_web_view_can_go_forward(s->web_view) != FALSE);
  st.isLoading = webkit_web_view_is_loading(s->web_view) != FALSE;
  st.progressBps =
      wv::progress_fraction_to_bps(webkit_web_view_get_estimated_load_progress(s->web_view));
#endif
  return st;
}

std::string GtkWebViewHost::currentUrl(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
  const char* live = webkit_web_view_get_uri(s->web_view);
  if (live != nullptr && live[0] != '\0') return std::string(live);
#endif
  return s->last_url;
}

void GtkWebViewHost::postMessage(NvSurfaceToken surface, uint32_t sessionId,
                                 std::string_view message) {
  wv::validate_message_or_throw(message);
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  if (!s->javascript_enabled) {
    throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED, "JavaScript is disabled");
  }
#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
  const std::string js = wv::build_post_message_js(message);
  webkit_web_view_evaluate_javascript(s->web_view, js.data(), static_cast<gssize>(js.size()),
                                      nullptr, nullptr, nullptr, nullptr, nullptr);
#endif
}

void GtkWebViewHost::evaluateScript(NvSurfaceToken surface, uint64_t request_id,
                                    uint32_t sessionId, std::string_view script,
                                    std::function<void(int32_t, std::string)> on_done) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) {
    if (on_done) on_done(NV_MOD_NOT_FOUND, {});
    return;
  }
  if (!s->javascript_enabled) {
    if (on_done) on_done(NV_MOD_PERMISSION_DENIED, {});
    return;
  }
#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
  if (!registry_->evals_.register_eval(request_id, sessionId, std::move(on_done))) return;
  GCancellable* cancellable = g_cancellable_new();
  {
    std::lock_guard<std::mutex> lock(registry_->cancellable_mu_);
    registry_->cancellables_[request_id] = {sessionId, cancellable};
    g_object_ref(cancellable);
  }
  auto* box = new EvalBox{registry_, request_id};
  webkit_web_view_evaluate_javascript(s->web_view, script.data(),
                                      static_cast<gssize>(script.size()), nullptr, nullptr,
                                      cancellable, &on_eval_finished, box);
  g_object_unref(cancellable);
#else
  (void)request_id;
  (void)script;
  if (on_done) on_done(NV_MOD_UNSUPPORTED, {});
#endif
}

void GtkWebViewHost::onSurfaceTeardown(NvSurfaceToken surface) noexcept {
  if (!registry_) return;
  for (auto& s : registry_->sessions_.take_by_surface(surface)) {
    registry_->teardown_session(s);
  }
}

void GtkWebViewHost::cancel(NvSurfaceToken, uint64_t request_id) {
  if (!registry_) return;
#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
  GCancellable* to_cancel = nullptr;
  {
    std::lock_guard<std::mutex> lock(registry_->cancellable_mu_);
    if (const auto it = registry_->cancellables_.find(request_id);
        it != registry_->cancellables_.end()) {
      to_cancel = it->second.cancellable;
      registry_->cancellables_.erase(it);
    }
  }
  if (to_cancel != nullptr) {
    g_cancellable_cancel(to_cancel);
    g_object_unref(to_cancel);
  }
#endif
  registry_->evals_.cancel(request_id);
}

}  // namespace nv::webview_gtk
