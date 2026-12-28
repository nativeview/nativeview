// Real Qt 6 WebEngineWidgets Direct-FFI WebView host (`0x001B`, `surface_scoped = true`).
// When `NV_HAS_QT_WEBENGINE == 0`, honestly reports `supported = false` and `NV_MOD_UNSUPPORTED`.
#include <nv/webview/qt/host.hpp>

#include <nv/webview/helpers.hpp>
#include <nv/webview/validation.hpp>

#include <QPointer>
#include <QWidget>

#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
#include "Bridge.hpp"
#include "Page.hpp"
#include "Proxy.hpp"

#include <QDir>
#include <QLayout>
#include <QStandardPaths>
#include <QUrl>
#include <QWebChannel>
#include <QWebEngineHistory>
#include <QWebEngineSettings>
#include <QWebEngineView>
#endif

#include <algorithm>
#include <mutex>
#include <optional>
#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nv::webview_qt {

namespace hy = nv::hybrid;
namespace wv = nv::webview_cxx;

struct QtWebViewSession {
  uint32_t session_id = 0u;
  NvSurfaceToken owner{0u, 0u};
  std::weak_ptr<QtWebViewRegistry> registry;
  bool allows_back_forward = true;
  bool javascript_enabled = true;
  bool ephemeral = false;
  bool is_loading = false;
  bool attached = false;
  uint32_t progress_bps = 0u;
  std::string last_url;
  std::optional<std::string> data_partition;
  QPointer<QWidget> container;
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  bool owns_profile = true;
  bool proxy_ready = true;
  bool has_pending_html = false;
  std::string pending_url;
  std::string pending_html;
  std::optional<std::string> pending_base_url;
  QPointer<QWebEngineProfile> profile;
  QPointer<QWebEngineView> view;
  QPointer<detail::GuestRequests> guest_requests;
  std::shared_ptr<detail::ProxyLease> proxy_lease;
#endif
};

class QtWebViewRegistry : public std::enable_shared_from_this<QtWebViewRegistry> {
 public:
  ~QtWebViewRegistry() { teardown_all(); }

  void set_sink(NvDirectEventSink sink) noexcept {
    std::lock_guard<std::mutex> lock(sink_mu_);
    sink_ = sink;
  }

  [[nodiscard]] NvDirectEventSink sink() const noexcept {
    std::lock_guard<std::mutex> lock(sink_mu_);
    return sink_;
  }

  void teardown_session(const std::shared_ptr<QtWebViewSession>& s) noexcept {
    if (!s) return;
    evals_.cancel_for_session(s->session_id);
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
    // Lock the guest interceptor closed before stopping or releasing the process-wide proxy lease.
    if (!s->guest_requests.isNull()) {
      s->guest_requests->close();
      s->guest_requests.clear();
    }
    s->proxy_ready = false;
    s->pending_url.clear();
    s->pending_html.clear();
    s->has_pending_html = false;
    QWebEngineProfile* prof = s->profile.data();
    const bool owns_prof = s->owns_profile;
    s->profile.clear();
    if (!s->view.isNull()) {
      QWebEngineView* v = s->view.data();
      v->stop();
      v->disconnect();
      // Disconnect only signals targeting `v` so `page::destroyed -> profile::deleteLater` stays intact.
      if (v->page() != nullptr) v->page()->disconnect(v);
      v->setParent(nullptr);
      v->hide();
      v->deleteLater();
      s->view.clear();
    } else if (owns_prof && prof != nullptr) {
      prof->deleteLater();
    }
    s->proxy_lease.reset();
#endif
    s->container.clear();
    s->attached = false;
  }

  void teardown_all() noexcept {
    evals_.close_all();
    nv::host::SessionRegistryOps::teardown_all(*this);
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
    std::vector<std::shared_ptr<PartitionProfileState>> retired;
    {
      std::lock_guard<std::mutex> lock(partition_mu_);
      for (auto& [_, state] : partition_profiles_) {
        if (state) retired.push_back(std::move(state));
      }
      partition_profiles_.clear();
    }
    for (auto& state : retired) {
      QPointer<QWebEngineProfile> to_delete;
      {
        std::lock_guard<std::mutex> lock(state->mu);
        state->retired = true;
        if (state->active_pages == 0u) to_delete = state->profile;
      }
      if (!to_delete.isNull()) to_delete->deleteLater();
    }
#endif
  }

#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  struct PartitionProfileState {
    std::mutex mu;
    QPointer<QWebEngineProfile> profile;
    size_t active_pages = 0u;
    bool retired = false;
  };

  std::shared_ptr<PartitionProfileState> acquire_partition_profile(const std::string& partition) {
    const std::string key = wv::format_partition_key(partition);
    std::lock_guard<std::mutex> lock(partition_mu_);
    if (const auto it = partition_profiles_.find(key);
        it != partition_profiles_.end() && it->second && !it->second->profile.isNull()) {
      return it->second;
    }
    const QString data_base = QStandardPaths::writableLocation(QStandardPaths::AppDataLocation);
    const QString cache_base = QStandardPaths::writableLocation(QStandardPaths::CacheLocation);
    if (data_base.isEmpty() || cache_base.isEmpty()) return nullptr;
    const QString key_q = QString::fromUtf8(key.data(), static_cast<qsizetype>(key.size()));
    const QString data_dir = data_base + QStringLiteral("/nv-webview/") + key_q;
    const QString cache_dir = cache_base + QStringLiteral("/nv-webview/") + key_q;
    if (!QDir().mkpath(data_dir) || !QDir().mkpath(cache_dir)) return nullptr;
    auto* prof = new QWebEngineProfile(key_q);
    prof->setPersistentStoragePath(data_dir);
    prof->setCachePath(cache_dir);
    auto state = std::make_shared<PartitionProfileState>();
    state->profile = prof;
    partition_profiles_[key] = state;
    return state;
  }

  void track_partition_page(const std::shared_ptr<PartitionProfileState>& state,
                            QWebEnginePage* page) {
    {
      std::lock_guard<std::mutex> lock(state->mu);
      ++state->active_pages;
    }
    QWebEngineProfile* prof = state->profile.data();
    QObject::connect(page, &QObject::destroyed, prof, [state]() {
      QPointer<QWebEngineProfile> to_delete;
      {
        std::lock_guard<std::mutex> lock(state->mu);
        if (state->active_pages > 0u) --state->active_pages;
        if (state->retired && state->active_pages == 0u) to_delete = state->profile;
      }
      if (!to_delete.isNull()) to_delete->deleteLater();
    });
  }
#endif

  wv::SessionTable<QtWebViewSession> sessions_;
  wv::EvalCancelTracker evals_;

 private:
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  std::mutex partition_mu_;
  std::unordered_map<std::string, std::shared_ptr<PartitionProfileState>> partition_profiles_;
#endif
  mutable std::mutex sink_mu_;
  NvDirectEventSink sink_{nullptr, nullptr};
};

std::shared_ptr<QtWebViewRegistry> shared_registry() {
  static auto* const kShared = new std::shared_ptr<QtWebViewRegistry>(
      std::make_shared<QtWebViewRegistry>());
  return *kShared;
}

std::shared_ptr<QtWebViewRegistry> create_isolated_registry() {
  return std::make_shared<QtWebViewRegistry>();
}

bool attach_session_widget(const std::shared_ptr<QtWebViewRegistry>& registry, uint32_t session_id,
                           QWidget* container, bool scrollable) noexcept {
  (void)scrollable;
  if (!registry || container == nullptr || session_id == 0u) return false;
  auto s = registry->sessions_.find_any(session_id);
  if (!s) return false;
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  if (s->view.isNull()) return false;
  QWebEngineView* v = s->view.data();
  if (v->parentWidget() != container) {
    if (QWidget* prev = v->parentWidget(); prev != nullptr && prev->layout() != nullptr) {
      prev->layout()->removeWidget(v);
    }
    v->setParent(container);
    if (QLayout* lay = container->layout(); lay != nullptr) {
      lay->addWidget(v);
    } else {
      v->setGeometry(container->rect());
    }
    v->show();
  }
  s->container = container;
  s->attached = true;
  return true;
#else
  return false;
#endif
}

void detach_session_widget(const std::shared_ptr<QtWebViewRegistry>& registry, uint32_t session_id,
                           QWidget* container) noexcept {
  if (!registry || session_id == 0u) return;
  auto s = registry->sessions_.find_any(session_id);
  if (!s) return;
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  if (!s->view.isNull() && (container == nullptr || s->container == container)) {
    QWebEngineView* v = s->view.data();
    if (QWidget* prev = v->parentWidget(); prev != nullptr && prev->layout() != nullptr) {
      prev->layout()->removeWidget(v);
    }
    v->setParent(nullptr);
    v->hide();
    s->container.clear();
    s->attached = false;
  }
#else
  (void)container;
  s->container.clear();
  s->attached = false;
#endif
}

QtWebViewHost::QtWebViewHost() : QtWebViewHost(shared_registry()) {}

QtWebViewHost::QtWebViewHost(std::shared_ptr<QtWebViewRegistry> registry)
    : registry_(registry ? std::move(registry) : create_isolated_registry()) {}

QtWebViewHost::~QtWebViewHost() { set_event_sink(NvDirectEventSink{nullptr, nullptr}); }

void QtWebViewHost::set_event_sink(NvDirectEventSink sink) noexcept {
  if (registry_) registry_->set_sink(sink);
}

hy::WebViewCapabilities QtWebViewHost::capabilities(NvSurfaceToken) {
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  return wv::make_supported_capabilities();
#else
  return wv::make_unsupported_capabilities();
#endif
}

uint32_t QtWebViewHost::createSession(NvSurfaceToken surface, const hy::WebViewConfig& config) {
  std::optional<wv::Proxy> proxy;
  const std::string initial_url = wv::validate_config_or_throw(config, &proxy);
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  auto s = std::make_shared<QtWebViewSession>();
  s->registry = registry_;
  s->allows_back_forward = config.allowsBackForward;
  s->javascript_enabled = config.javascriptEnabled;
  s->ephemeral = config.ephemeral;
  s->data_partition = proxy ? std::optional(proxy->partition) : config.dataPartition;
  s->last_url = initial_url;

  std::weak_ptr<QtWebViewSession> weak_s = s;
  std::weak_ptr<QtWebViewRegistry> weak_reg = registry_;
  auto on_preempt = [weak_reg, weak_s]() {
    auto reg = weak_reg.lock();
    auto sess = weak_s.lock();
    if (!reg || !sess) return;
    if (auto taken = reg->sessions_.take_for_surface(NvSurfaceToken{0u, 0u}, sess->session_id)) {
      reg->teardown_session(taken);
    } else {
      reg->teardown_session(sess);
    }
  };
  auto lease = std::make_shared<detail::ProxyLease>(proxy, proxy ? std::function<void()>(on_preempt)
                                                                 : std::function<void()>());
  auto* view = new QWebEngineView();
  QWebEngineProfile* profile = nullptr;
  std::shared_ptr<QtWebViewRegistry::PartitionProfileState> shared_state;
  bool owns_profile = false;
  if (config.ephemeral) {
    profile = new QWebEngineProfile();
    owns_profile = true;
  } else if (config.dataPartition.has_value()) {
    shared_state = registry_->acquire_partition_profile(*config.dataPartition);
    if (!shared_state || shared_state->profile.isNull()) {
      delete view;
      throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR,
                                  "failed to initialize Qt WebEngine partition profile");
    }
    profile = shared_state->profile.data();
  } else {
    profile = QWebEngineProfile::defaultProfile();
  }
  auto* page = new detail::PolicyWebEnginePage(profile, view);
  if (owns_profile) {
    // Guarantee ephemeral `profile` outlives `page` regardless of teardown order.
    QObject::connect(page, &QObject::destroyed, profile, &QObject::deleteLater);
  } else if (shared_state) {
    registry_->track_partition_page(shared_state, page);
  }
  if (config.userAgent.has_value() && !config.userAgent->empty()) {
    if (owns_profile) {
      profile->setHttpUserAgent(QString::fromStdString(*config.userAgent));
    } else {
      // Never mutate a shared or default QWebEngineProfile's global User-Agent.
      page->setUrlRequestInterceptor(new detail::UserAgentInterceptor(
          QByteArray(config.userAgent->data(), static_cast<qsizetype>(config.userAgent->size())),
          page));
    }
  }
  s->owns_profile = owns_profile;
  s->proxy_lease = std::move(lease);
  s->proxy_ready = !proxy.has_value();
  view->setPage(page);
  if (QWebEngineSettings* settings = page->settings()) {
    settings->setAttribute(QWebEngineSettings::JavascriptEnabled, config.javascriptEnabled);
    if (proxy) {
      settings->setAttribute(QWebEngineSettings::WebRTCPublicInterfacesOnly, true);
      settings->setAttribute(QWebEngineSettings::ScreenCaptureEnabled, false);
    }
  }
  if (proxy && config.javascriptEnabled) detail::install_webrtc_disable_script(page);

  auto* channel = new QWebChannel(page);
  auto* bridge = new NvWebBridge(
      [weak_s](const QString& body) {
        auto sess = weak_s.lock();
        if (!sess) return;
        auto reg = sess->registry.lock();
        if (!reg) return;
        const NvDirectEventSink sink = reg->sink();
        if (sink.emit_fn == nullptr || sess->owner.surface_id == 0u) return;
        const QByteArray utf8 = body.toUtf8();
        const std::string_view bounded = wv::clamp_message_body(
            std::string_view(utf8.constData(), static_cast<size_t>(utf8.size())));
        (void)hy::WebViewHostRegistration::pushMessage(sink, sess->owner, sess->session_id,
                                                       bounded);
      },
      channel);
  channel->registerObject(QStringLiteral("nvBridge"), bridge);
  page->setWebChannel(channel);
  detail::install_bridge_script(page);

  QObject::connect(page, &QWebEnginePage::loadStarted, view, [weak_s, view]() {
    auto sess = weak_s.lock();
    if (!sess || !sess->proxy_ready) return;
    const QString u = view->url().toString();
    if (u == QLatin1String(detail::kProxyProbeUrl)) return;
    sess->is_loading = true;
    auto reg = sess->registry.lock();
    if (!reg) return;
    const NvDirectEventSink sink = reg->sink();
    if (sink.emit_fn == nullptr || sess->owner.surface_id == 0u) return;
    const std::string url = u.isEmpty() ? sess->last_url : u.toStdString();
    (void)hy::WebViewHostRegistration::pushLoadStart(sink, sess->owner, sess->session_id, url);
  });

  QObject::connect(page, &QWebEnginePage::loadProgress, view, [weak_s](int pct) {
    if (auto sess = weak_s.lock(); sess && sess->proxy_ready) {
      sess->progress_bps = static_cast<uint32_t>(std::clamp(pct, 0, 100) * 100);
    }
  });

  QObject::connect(page, &QWebEnginePage::loadFinished, view, [weak_s, view](bool ok) {
    auto sess = weak_s.lock();
    if (!sess || !sess->proxy_ready) return;
    const QString u = view->url().toString();
    if (u == QLatin1String(detail::kProxyProbeUrl)) return;
    sess->is_loading = false;
    sess->progress_bps = ok ? 10000u : 0u;
    const std::string url = u.isEmpty() ? sess->last_url : u.toStdString();
    if (!url.empty()) sess->last_url = url;
    auto reg = sess->registry.lock();
    if (!reg) return;
    const NvDirectEventSink sink = reg->sink();
    if (sink.emit_fn == nullptr || sess->owner.surface_id == 0u) return;
    if (ok) {
      const QWebEngineHistory* hist = view->history();
      const bool can_back = sess->allows_back_forward && hist != nullptr && hist->canGoBack();
      const bool can_fwd = sess->allows_back_forward && hist != nullptr && hist->canGoForward();
      (void)hy::WebViewHostRegistration::pushLoadEnd(sink, sess->owner, sess->session_id, url,
                                                     can_back, can_fwd);
    } else {
      (void)hy::WebViewHostRegistration::pushError(sink, sess->owner, sess->session_id, -1,
                                                   "QWebEngineView navigation failed");
    }
  });

  s->profile = profile;
  s->view = view;
  const uint32_t sid = registry_->sessions_.insert(surface, s);
  if (proxy) {
    s->pending_url = initial_url;
    s->guest_requests = detail::configure_proxy(
        page, *proxy,
        [weak_s]() {
          auto sess = weak_s.lock();
          if (!sess || sess->view.isNull()) return;
          sess->proxy_ready = true;
          auto* p = static_cast<detail::PolicyWebEnginePage*>(sess->view->page());
          if (sess->has_pending_html) {
            const std::string html = std::move(sess->pending_html);
            const auto base = std::move(sess->pending_base_url);
            sess->has_pending_html = false;
            sess->pending_html.clear();
            sess->pending_base_url.reset();
            detail::load_html_coordinated(sess->view, p, sess->guest_requests, html, base);
          } else if (!sess->pending_url.empty()) {
            const std::string target = std::move(sess->pending_url);
            sess->pending_url.clear();
            detail::load_url_coordinated(sess->view, p, sess->guest_requests, target);
          }
        },
        [weak_s]() {
          auto sess = weak_s.lock();
          if (!sess) return;
          auto reg = sess->registry.lock();
          if (!reg) return;
          const NvDirectEventSink sink = reg->sink();
          if (sink.emit_fn != nullptr && sess->owner.surface_id != 0u) {
            (void)hy::WebViewHostRegistration::pushError(
                sink, sess->owner, sess->session_id, NV_MOD_UNSUPPORTED,
                "QWebEngineView guest proxy confirmation timed out");
          }
        });
  } else {
    view->setUrl(QUrl(QString::fromStdString(initial_url)));
  }
  return sid;
#else
  (void)surface;
  (void)initial_url;
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED,
                              "Qt6::WebEngineWidgets is not installed on this host");
#endif
}

void QtWebViewHost::closeSession(NvSurfaceToken surface, uint32_t sessionId) {
  nv::host::SessionRegistryOps::close(*registry_, surface, sessionId);
}

void QtWebViewHost::navigate(NvSurfaceToken surface, uint32_t sessionId, std::string_view url) {
  const std::string clean = wv::validate_url_or_throw(url);
  auto s = registry_->sessions_.require(surface, sessionId);
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  s->last_url = clean;
  if (!s->proxy_ready) {
    s->has_pending_html = false;
    s->pending_html.clear();
    s->pending_base_url.reset();
    s->pending_url = clean;
    return;
  }
  if (!s->view.isNull()) {
    detail::load_url_coordinated(
        s->view, static_cast<detail::PolicyWebEnginePage*>(s->view->page()), s->guest_requests, clean);
  }
#endif
}

void QtWebViewHost::loadHtml(NvSurfaceToken surface, uint32_t sessionId, std::string_view html,
                             const std::optional<std::string>& baseUrl) {
  const auto clean_base = wv::validate_base_url_or_throw(baseUrl);
  auto s = registry_->sessions_.require(surface, sessionId);
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  detail::validate_guest_base_url_or_throw(s->guest_requests != nullptr, clean_base);
  s->last_url = clean_base.value_or("about:blank");
  if (!s->proxy_ready) {
    s->pending_url.clear();
    s->has_pending_html = true;
    s->pending_html.assign(html.data(), html.size());
    s->pending_base_url = clean_base;
    return;
  }
  if (!s->view.isNull()) {
    detail::load_html_coordinated(
        s->view, static_cast<detail::PolicyWebEnginePage*>(s->view->page()), s->guest_requests, html,
        clean_base);
  }
#else
  (void)html;
#endif
}

void QtWebViewHost::reload(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.require(surface, sessionId);
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  if (s->proxy_ready && !s->view.isNull()) s->view->reload();
#endif
}

void QtWebViewHost::stopLoading(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.require(surface, sessionId);
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  if (!s->view.isNull()) s->view->stop();
  s->is_loading = false;
#endif
}

void QtWebViewHost::goBack(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.require(surface, sessionId);
  if (!s->allows_back_forward) {
    throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED, "back/forward navigation disabled");
  }
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  if (s->proxy_ready && !s->view.isNull() && s->view->history() != nullptr &&
      s->view->history()->canGoBack()) {
    s->view->back();
  }
#endif
}

void QtWebViewHost::goForward(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.require(surface, sessionId);
  if (!s->allows_back_forward) {
    throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED, "back/forward navigation disabled");
  }
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  if (s->proxy_ready && !s->view.isNull() && s->view->history() != nullptr &&
      s->view->history()->canGoForward()) {
    s->view->forward();
  }
#endif
}

void QtWebViewHost::setAllowsBackForward(NvSurfaceToken surface, uint32_t sessionId, bool enabled) {
  auto s = registry_->sessions_.require(surface, sessionId);
  s->allows_back_forward = enabled;
}

hy::WebViewNavigationState QtWebViewHost::navigationState(NvSurfaceToken surface,
                                                          uint32_t sessionId) {
  auto s = registry_->sessions_.require(surface, sessionId);
  hy::WebViewNavigationState st{};
  st.progressBps = s->progress_bps;
  st.isLoading = s->is_loading;
  st.attached = s->attached;
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  if (!s->view.isNull() && s->view->history() != nullptr) {
    st.canGoBack = s->allows_back_forward && s->view->history()->canGoBack();
    st.canGoForward = s->allows_back_forward && s->view->history()->canGoForward();
  }
#endif
  return st;
}

std::string QtWebViewHost::currentUrl(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.require(surface, sessionId);
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  if (!s->view.isNull()) {
    const QString u = s->view->url().toString();
    if (!u.isEmpty()) return u.toStdString();
  }
#endif
  return s->last_url;
}

void QtWebViewHost::postMessage(NvSurfaceToken surface, uint32_t sessionId,
                                std::string_view message) {
  wv::validate_message_or_throw(message);
  auto s = registry_->sessions_.require(surface, sessionId);
  if (!s->javascript_enabled) {
    throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED, "JavaScript is disabled");
  }
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  if (!s->view.isNull() && s->view->page() != nullptr) {
    const std::string js = wv::build_post_message_js(message);
    s->view->page()->runJavaScript(QString::fromUtf8(js.data(), static_cast<qsizetype>(js.size())));
  }
#endif
}

void QtWebViewHost::evaluateScript(NvSurfaceToken surface, uint64_t request_id, uint32_t sessionId,
                                   std::string_view script,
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
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  if (s->view.isNull() || s->view->page() == nullptr) {
    if (on_done) on_done(NV_MOD_INTERNAL_ERROR, {});
    return;
  }
  if (!registry_->evals_.register_eval(request_id, sessionId, std::move(on_done))) return;
  std::weak_ptr<QtWebViewRegistry> weak_reg = registry_;
  const QString qjs = QString::fromUtf8(script.data(), static_cast<qsizetype>(script.size()));
  s->view->page()->runJavaScript(qjs, [weak_reg, request_id](const QVariant& result) {
    if (auto reg = weak_reg.lock()) {
      (void)reg->evals_.complete(request_id, NV_MOD_OK, detail::stringify_qvariant(result));
    }
  });
#else
  (void)request_id;
  (void)script;
  if (on_done) on_done(NV_MOD_UNSUPPORTED, {});
#endif
}

void QtWebViewHost::onSurfaceTeardown(NvSurfaceToken surface) noexcept {
  nv::host::SessionRegistryOps::teardown_surface(registry_, surface);
}

size_t QtWebViewHost::sessionCount() const noexcept {
  return nv::host::SessionRegistryOps::count(registry_);
}

void QtWebViewHost::cancel(NvSurfaceToken, uint64_t request_id) {
  if (registry_) registry_->evals_.cancel(request_id);
}

}  // namespace nv::webview_qt
