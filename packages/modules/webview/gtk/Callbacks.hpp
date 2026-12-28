// Internal GTK4 WebKitGTK signal & async evaluation callbacks shared by `gtk/Host.cpp`.
#pragma once

#if defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK

namespace nv::webview_gtk::detail {

namespace hy = nv::hybrid;
namespace wv = nv::webview_cxx;

inline void unparent_from_box(GtkWidget* w) noexcept {
  if (w == nullptr) return;
  if (GtkWidget* p = gtk_widget_get_parent(w); p != nullptr) {
    if (GTK_IS_BOX(p)) {
      gtk_box_remove(GTK_BOX(p), w);
    } else {
      gtk_widget_unparent(w);
    }
  }
}

inline gboolean on_decide_policy(WebKitWebView*, WebKitPolicyDecision* decision,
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

inline void destroy_weak_session(gpointer p, GClosure*) {
  delete static_cast<std::weak_ptr<GtkWebViewSession>*>(p);
}

inline std::shared_ptr<GtkWebViewSession> lock_weak_session(gpointer data) noexcept {
  auto* weak = static_cast<std::weak_ptr<GtkWebViewSession>*>(data);
  return weak != nullptr ? weak->lock() : nullptr;
}

inline gboolean on_authenticate(WebKitWebView*, WebKitAuthenticationRequest* request,
                                gpointer data) {
  auto s = lock_weak_session(data);
  if (!s || !s->proxy) return FALSE;
  const char* host = webkit_authentication_request_get_host(request);
  const guint port = webkit_authentication_request_get_port(request);
  const char* realm = webkit_authentication_request_get_realm(request);
  const bool match = webkit_authentication_request_is_for_proxy(request) != FALSE &&
                     webkit_authentication_request_is_retry(request) == FALSE &&
                     host != nullptr && std::string_view(host) == "127.0.0.1" &&
                     port == static_cast<guint>(s->proxy->port) && realm != nullptr &&
                     std::string_view(realm) == s->proxy->realm;
  if (match) {
    WebKitCredential* cred = webkit_credential_new(
        s->proxy->user.c_str(), s->proxy->password.c_str(), WEBKIT_CREDENTIAL_PERSISTENCE_NONE);
    webkit_authentication_request_authenticate(request, cred);
    webkit_credential_free(cred);
  } else {
    webkit_authentication_request_cancel(request);
  }
  return TRUE;
}

inline void on_load_changed(WebKitWebView* view, WebKitLoadEvent ev, gpointer data) {
  auto s = lock_weak_session(data);
  if (!s) return;
  auto reg = s->registry.lock();
  if (!reg) return;
  const char* raw_uri = webkit_web_view_get_uri(view);
  const std::string url =
      (raw_uri != nullptr && raw_uri[0] != '\0') ? std::string(raw_uri) : s->last_url;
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

inline gboolean on_load_failed(WebKitWebView*, WebKitLoadEvent, const gchar*, GError* err,
                               gpointer data) {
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

inline void on_progress_notify(GObject* obj, GParamSpec*, gpointer data) {
  auto s = lock_weak_session(data);
  if (!s) return;
  const double p = webkit_web_view_get_estimated_load_progress(WEBKIT_WEB_VIEW(obj));
  s->progress_bps = wv::progress_fraction_to_bps(p);
}

inline void on_script_message(WebKitUserContentManager*, JSCValue* value, gpointer data) {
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

inline void on_eval_finished(GObject* src, GAsyncResult* res, gpointer user_data) {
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

}  // namespace nv::webview_gtk::detail

#endif  // defined(NV_HAS_WEBKITGTK) && NV_HAS_WEBKITGTK
