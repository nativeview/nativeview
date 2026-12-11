// Real Qt 6 WebEngineWidgets Direct-FFI WebView host (`0x001B`, `surface_scoped = true`).
// When `NV_HAS_QT_WEBENGINE == 0`, honestly reports `supported = false` and `NV_MOD_UNSUPPORTED`.
#include <nv/webview/qt/host.hpp>

#include <nv/webview/helpers.hpp>
#include <nv/webview/validation.hpp>

#include <QPointer>
#include <QWidget>

#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
#include "Bridge.hpp"

#include <QDir>
#include <QFile>
#include <QIODevice>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QJsonValue>
#include <QLayout>
#include <QStandardPaths>
#include <QUrl>
#include <QVariant>
#include <QWebChannel>
#include <QWebEngineHistory>
#include <QWebEnginePage>
#include <QWebEngineProfile>
#include <QWebEngineScript>
#include <QWebEngineScriptCollection>
#include <QWebEngineSettings>
#include <QWebEngineView>
#endif

#include <algorithm>
#include <mutex>
#include <optional>
#include <string>
#include <unordered_map>
#include <utility>

namespace nv::webview_qt {

namespace hy = nv::hybrid;
namespace wv = nv::webview_cxx;

#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
namespace {

class PolicyWebEnginePage final : public QWebEnginePage {
 public:
  explicit PolicyWebEnginePage(QWebEngineProfile* profile, QObject* parent = nullptr)
      : QWebEnginePage(profile, parent) {}

  void allowNextHtmlLoad() noexcept { allow_next_html_load_ = true; }
  void clearPendingHtmlLoad() noexcept { allow_next_html_load_ = false; }

 protected:
  bool acceptNavigationRequest(const QUrl& url, NavigationType, bool isMainFrame) override {
    if (allow_next_html_load_ && isMainFrame) {
      allow_next_html_load_ = false;
      if (url.scheme() == QLatin1String("data") ||
          url == QUrl(QStringLiteral("about:blank"))) {
        return true;
      }
    }
    const QByteArray utf8 = url.toString().toUtf8();
    return wv::is_safe_url(std::string_view(utf8.constData(), static_cast<size_t>(utf8.size())));
  }

 private:
  bool allow_next_html_load_ = false;
};

void install_bridge_script(QWebEnginePage* page) {
  if (page == nullptr) return;
  QFile qwc_file(QStringLiteral(":/qtwebchannel/qwebchannel.js"));
  if (!qwc_file.open(QIODevice::ReadOnly)) return;
  const QString qwc_src = QString::fromUtf8(qwc_file.readAll());
  const QString bootstrap = QStringLiteral(
      "\n(function(){\n"
      "  if (window.nvBridge) return;\n"
      "  var queue = [];\n"
      "  var nativeObj = null;\n"
      "  window.nvBridge = { postMessage: function(msg) {\n"
      "    var s = String(msg);\n"
      "    if (nativeObj) { nativeObj.postMessage(s); } else { queue.push(s); }\n"
      "  } };\n"
      "  if (typeof QWebChannel === 'function' && window.qt && window.qt.webChannelTransport) {\n"
      "    new QWebChannel(window.qt.webChannelTransport, function(ch) {\n"
      "      nativeObj = ch.objects.nvBridge || null;\n"
      "      if (nativeObj) {\n"
      "        while (queue.length > 0) nativeObj.postMessage(queue.shift());\n"
      "      }\n"
      "    });\n"
      "  }\n"
      "})();\n");
  QWebEngineScript script;
  script.setName(QStringLiteral("nv-webchannel-bridge"));
  script.setInjectionPoint(QWebEngineScript::DocumentCreation);
  script.setWorldId(QWebEngineScript::MainWorld);
  script.setRunsOnSubFrames(false);
  script.setSourceCode(qwc_src + bootstrap);
  page->scripts().insert(script);
}

std::string stringify_qvariant(const QVariant& val) {
  if (!val.isValid()) return "undefined";
  if (val.isNull() || val.typeId() == QMetaType::Nullptr) return "null";
  if (val.typeId() == QMetaType::Bool) return val.toBool() ? "true" : "false";
  if (val.typeId() == QMetaType::QString) return val.toString().toStdString();
  if (val.typeId() == QMetaType::QVariantMap) {
    return QJsonDocument(QJsonObject::fromVariantMap(val.toMap()))
        .toJson(QJsonDocument::Compact)
        .toStdString();
  }
  if (val.typeId() == QMetaType::QVariantList) {
    return QJsonDocument(QJsonArray::fromVariantList(val.toList()))
        .toJson(QJsonDocument::Compact)
        .toStdString();
  }
  return val.toString().toStdString();
}

}  // namespace
#endif  // NV_HAS_QT_WEBENGINE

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
  QPointer<QWebEngineProfile> profile;
  QPointer<QWebEngineView> view;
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
#endif
    s->container.clear();
    s->attached = false;
  }

  void teardown_all() noexcept {
    evals_.close_all();
    for (auto& s : sessions_.take_all()) teardown_session(s);
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
    for (auto& [_, prof] : partition_profiles_) {
      if (!prof.isNull()) prof->deleteLater();
    }
    partition_profiles_.clear();
#endif
  }

#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  QWebEngineProfile* acquire_partition_profile(const std::string& partition) {
    if (const auto it = partition_profiles_.find(partition);
        it != partition_profiles_.end() && !it->second.isNull()) {
      return it->second.data();
    }
    const QString part_q = QString::fromUtf8(partition.data(), static_cast<qsizetype>(partition.size()));
    const QString storage_name = QStringLiteral("nv_part_") + part_q;
    auto* prof = new QWebEngineProfile(storage_name);
    const QString data_base = QStandardPaths::writableLocation(QStandardPaths::AppDataLocation);
    const QString cache_base = QStandardPaths::writableLocation(QStandardPaths::CacheLocation);
    if (!data_base.isEmpty()) {
      const QString data_dir = data_base + QStringLiteral("/nv-webview/") + part_q;
      (void)QDir().mkpath(data_dir);
      prof->setPersistentStoragePath(data_dir);
    }
    if (!cache_base.isEmpty()) {
      const QString cache_dir = cache_base + QStringLiteral("/nv-webview/") + part_q;
      (void)QDir().mkpath(cache_dir);
      prof->setCachePath(cache_dir);
    }
    partition_profiles_[partition] = prof;
    return prof;
  }
#endif

  wv::SessionTable<QtWebViewSession> sessions_;
  wv::EvalCancelTracker evals_;

 private:
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  std::unordered_map<std::string, QPointer<QWebEngineProfile>> partition_profiles_;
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

size_t registry_session_count(const std::shared_ptr<QtWebViewRegistry>& registry) noexcept {
  return registry ? registry->sessions_.count() : 0u;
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
  const std::string initial_url = wv::validate_config_or_throw(config);
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  auto s = std::make_shared<QtWebViewSession>();
  s->registry = registry_;
  s->allows_back_forward = config.allowsBackForward;
  s->javascript_enabled = config.javascriptEnabled;
  s->ephemeral = config.ephemeral;
  s->data_partition = config.dataPartition;
  s->last_url = initial_url;

  auto* view = new QWebEngineView();
  QWebEngineProfile* profile = nullptr;
  bool owns_profile = true;
  if (config.ephemeral) {
    profile = new QWebEngineProfile();
    owns_profile = true;
  } else if (config.dataPartition.has_value()) {
    profile = registry_->acquire_partition_profile(*config.dataPartition);
    owns_profile = false;
  } else {
    profile = new QWebEngineProfile();
    owns_profile = true;
  }
  if (config.userAgent.has_value() && !config.userAgent->empty()) {
    profile->setHttpUserAgent(QString::fromStdString(*config.userAgent));
  }
  auto* page = new PolicyWebEnginePage(profile, view);
  if (owns_profile) {
    // Guarantee ephemeral/owned `profile` outlives `page` regardless of teardown order.
    QObject::connect(page, &QObject::destroyed, profile, &QObject::deleteLater);
  }
  s->owns_profile = owns_profile;
  view->setPage(page);
  if (QWebEngineSettings* settings = page->settings()) {
    settings->setAttribute(QWebEngineSettings::JavascriptEnabled, config.javascriptEnabled);
  }

  std::weak_ptr<QtWebViewSession> weak_s = s;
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
  install_bridge_script(page);

  QObject::connect(page, &QWebEnginePage::loadStarted, view, [weak_s, view]() {
    auto sess = weak_s.lock();
    if (!sess) return;
    sess->is_loading = true;
    auto reg = sess->registry.lock();
    if (!reg) return;
    const NvDirectEventSink sink = reg->sink();
    if (sink.emit_fn == nullptr || sess->owner.surface_id == 0u) return;
    const QString u = view->url().toString();
    const std::string url = u.isEmpty() ? sess->last_url : u.toStdString();
    (void)hy::WebViewHostRegistration::pushLoadStart(sink, sess->owner, sess->session_id, url);
  });

  QObject::connect(page, &QWebEnginePage::loadProgress, view, [weak_s](int pct) {
    if (auto sess = weak_s.lock()) {
      sess->progress_bps = static_cast<uint32_t>(std::clamp(pct, 0, 100) * 100);
    }
  });

  QObject::connect(page, &QWebEnginePage::loadFinished, view, [weak_s, view](bool ok) {
    auto sess = weak_s.lock();
    if (!sess) return;
    sess->is_loading = false;
    sess->progress_bps = ok ? 10000u : 0u;
    const QString u = view->url().toString();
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
  view->setUrl(QUrl(QString::fromStdString(initial_url)));
  return sid;
#else
  (void)surface;
  (void)initial_url;
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED,
                              "Qt6::WebEngineWidgets is not installed on this host");
#endif
}

void QtWebViewHost::closeSession(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.take_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  registry_->teardown_session(s);
}

void QtWebViewHost::navigate(NvSurfaceToken surface, uint32_t sessionId, std::string_view url) {
  const std::string clean = wv::validate_url_or_throw(url);
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  s->last_url = clean;
  if (!s->view.isNull()) {
    if (auto* page = static_cast<PolicyWebEnginePage*>(s->view->page())) {
      page->clearPendingHtmlLoad();
    }
    s->view->setUrl(QUrl(QString::fromStdString(clean)));
  }
#endif
}

void QtWebViewHost::loadHtml(NvSurfaceToken surface, uint32_t sessionId, std::string_view html,
                             const std::optional<std::string>& baseUrl) {
  const auto clean_base = wv::validate_base_url_or_throw(baseUrl);
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  s->last_url = clean_base.value_or("about:blank");
  if (!s->view.isNull()) {
    const QString qhtml = QString::fromUtf8(html.data(), static_cast<qsizetype>(html.size()));
    const QUrl qbase = clean_base ? QUrl(QString::fromStdString(*clean_base))
                                  : QUrl(QStringLiteral("about:blank"));
    if (auto* page = static_cast<PolicyWebEnginePage*>(s->view->page())) {
      if (!clean_base.has_value()) {
        page->allowNextHtmlLoad();
      } else {
        page->clearPendingHtmlLoad();
      }
    }
    s->view->setHtml(qhtml, qbase);
  }
#else
  (void)html;
#endif
}

void QtWebViewHost::reload(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  if (!s->view.isNull()) s->view->reload();
#endif
}

void QtWebViewHost::stopLoading(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  if (!s->view.isNull()) s->view->stop();
  s->is_loading = false;
#endif
}

void QtWebViewHost::goBack(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  if (!s->allows_back_forward) {
    throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED, "back/forward navigation disabled");
  }
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  if (!s->view.isNull() && s->view->history() != nullptr && s->view->history()->canGoBack()) {
    s->view->back();
  }
#endif
}

void QtWebViewHost::goForward(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  if (!s->allows_back_forward) {
    throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED, "back/forward navigation disabled");
  }
#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
  if (!s->view.isNull() && s->view->history() != nullptr && s->view->history()->canGoForward()) {
    s->view->forward();
  }
#endif
}

void QtWebViewHost::setAllowsBackForward(NvSurfaceToken surface, uint32_t sessionId, bool enabled) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  s->allows_back_forward = enabled;
}

hy::WebViewNavigationState QtWebViewHost::navigationState(NvSurfaceToken surface,
                                                          uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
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
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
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
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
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
      (void)reg->evals_.complete(request_id, NV_MOD_OK, stringify_qvariant(result));
    }
  });
#else
  (void)request_id;
  (void)script;
  if (on_done) on_done(NV_MOD_UNSUPPORTED, {});
#endif
}

void QtWebViewHost::onSurfaceTeardown(NvSurfaceToken surface) noexcept {
  if (!registry_) return;
  for (auto& s : registry_->sessions_.take_by_surface(surface)) {
    registry_->teardown_session(s);
  }
}

void QtWebViewHost::cancel(NvSurfaceToken, uint64_t request_id) {
  if (registry_) registry_->evals_.cancel(request_id);
}

}  // namespace nv::webview_qt
