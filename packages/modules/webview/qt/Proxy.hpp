#pragma once

#include "Page.hpp"

#include <nv/webview/helpers.hpp>
#include <nv/webview/proxy_c.h>

#include <QAuthenticator>
#include <QCoreApplication>
#include <QHostAddress>
#include <QMetaObject>
#include <QNetworkProxy>
#include <QNetworkProxyFactory>
#include <QRegularExpression>
#include <QThread>
#include <QTimer>
#include <QVersionNumber>
#include <QWebEnginePage>
#include <QWebEngineProfile>
#include <QWebEngineScript>
#include <QWebEngineScriptCollection>
#include <QWebEngineSettings>
#include <QWebEngineUrlRequestInterceptor>
#include <QWebEngineView>
#include <QtGlobal>

#include <atomic>
#include <functional>
#include <mutex>
#include <utility>

namespace nv::webview_qt::detail {

inline constexpr const char* kProxyProbeUrl = "https://nv-proxy-probe.invalid/";

[[nodiscard]] inline bool has_supported_qt_version() {
#if QT_VERSION < QT_VERSION_CHECK(6, 4, 0)
  return false;
#else
  return QVersionNumber::fromString(QString::fromLatin1(qVersion())) >= QVersionNumber(6, 4, 0);
#endif
}

[[nodiscard]] inline bool has_required_chromium_flags() {
  bool no_udp_webrtc = false;
  bool no_quic = false;
  auto scan = [&](const QStringList& tokens) {
    for (const QString& tok : tokens) {
      if (tok == QLatin1String("--force-webrtc-ip-handling-policy=disable_non_proxied_udp")) {
        no_udp_webrtc = true;
      } else if (tok == QLatin1String("--disable-quic")) {
        no_quic = true;
      }
    }
  };
  const QString env = qEnvironmentVariable("QTWEBENGINE_CHROMIUM_FLAGS");
  if (!env.isEmpty()) {
    scan(env.split(QRegularExpression(QStringLiteral("\\s+")), Qt::SkipEmptyParts));
  }
  if (QCoreApplication::instance() != nullptr) {
    scan(QCoreApplication::arguments());
  }
  return no_udp_webrtc && no_quic;
}

// QWebEngine has a process-wide proxy. A guest exclusively leases it until teardown
// locks its request interceptor closed; host sessions may preempt an active guest.
class ProxyLease final {
 public:
  explicit ProxyLease(const std::optional<nv::webview_cxx::Proxy>& route,
                      std::function<void()> on_preempt = {}) {
    if (QCoreApplication::instance() != nullptr &&
        QThread::currentThread() != QCoreApplication::instance()->thread()) {
      throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "WebEngine proxy requires GUI thread");
    }
    if (route) {
      if (!has_supported_qt_version()) {
        throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "Qt WebEngine >= 6.4 required for guest proxy");
      }
      if (!has_required_chromium_flags()) {
        throw nv::host::DirectError(
            NV_MOD_UNSUPPORTED,
            "QtWebEngine requires --force-webrtc-ip-handling-policy=disable_non_proxied_udp --disable-quic");
      }
    }
    std::unique_lock<std::mutex> lock(mu_);
    if (!route && exclusive_) {
      auto preempt = std::move(preempt_guest_);
      lock.unlock();
      if (preempt) preempt();
      lock.lock();
    }
    if (exclusive_ || (route && count_ != 0u)) {
      throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED, "WebEngine proxy is in use");
    }
    if (route) {
      previous_ = QNetworkProxy::applicationProxy();
      system_ = QNetworkProxyFactory::usesSystemConfiguration();
      QNetworkProxy::setApplicationProxy(
          QNetworkProxy(QNetworkProxy::HttpProxy, QStringLiteral("127.0.0.1"), route->port));
      exclusive_ = true;
      is_guest_ = true;
      preempt_guest_ = std::move(on_preempt);
    }
    ++count_;
  }

  ProxyLease(const ProxyLease&) = delete;
  ProxyLease& operator=(const ProxyLease&) = delete;

  ~ProxyLease() {
    std::lock_guard<std::mutex> lock(mu_);
    if (count_ > 0u) --count_;
    if (is_guest_) {
      preempt_guest_ = nullptr;
      exclusive_ = false;
      if (system_) QNetworkProxyFactory::setUseSystemConfiguration(true);
      else QNetworkProxy::setApplicationProxy(previous_);
    }
  }

 private:
  inline static std::mutex mu_;
  inline static bool exclusive_ = false;
  inline static unsigned count_ = 0u;
  inline static std::function<void()> preempt_guest_;
  bool is_guest_ = false;
  bool system_ = false;
  QNetworkProxy previous_;
};

// Blocks all external traffic until Chromium confirms the loopback proxy via its
// secret realm, rejects IP literals / localhost / invalid hosts, and fails closed on teardown.
class GuestRequests final : public QWebEngineUrlRequestInterceptor {
 public:
  using QWebEngineUrlRequestInterceptor::QWebEngineUrlRequestInterceptor;

  void close() noexcept {
    closed_.store(true, std::memory_order_release);
    allow_next_html_.store(false, std::memory_order_release);
  }
  void markReady() noexcept { ready_.store(true, std::memory_order_release); }
  [[nodiscard]] bool isClosed() const noexcept { return closed_.load(std::memory_order_acquire); }
  [[nodiscard]] bool isReady() const noexcept { return ready_.load(std::memory_order_acquire); }
  void allowNextHtmlLoad() noexcept { allow_next_html_.store(true, std::memory_order_release); }
  void clearPendingHtmlLoad() noexcept { allow_next_html_.store(false, std::memory_order_release); }

  void interceptRequest(QWebEngineUrlRequestInfo& request) override {
    if (closed_.load(std::memory_order_acquire)) {
      request.block(true);
      return;
    }
    const QUrl url = request.requestUrl();
    if (url == QUrl(QStringLiteral("about:blank"))) return;
    if (!ready_.load(std::memory_order_acquire)) {
      if (url != QUrl(QString::fromLatin1(kProxyProbeUrl))) request.block(true);
      return;
    }
    if (url.scheme() == QLatin1String("data")) {
      const bool ok =
          request.resourceType() == QWebEngineUrlRequestInfo::ResourceTypeMainFrame &&
          url.toString().startsWith(QLatin1String("data:text/html"), Qt::CaseInsensitive) &&
          allow_next_html_.exchange(false, std::memory_order_acq_rel);
      if (!ok) request.block(true);
      return;
    }
    if (url.scheme() != QLatin1String("https") && url.scheme() != QLatin1String("wss")) {
      request.block(true);
      return;
    }
    const QString host_q = url.host();
    const QByteArray raw = url.host(QUrl::FullyEncoded).toUtf8();
    if (!nv_webview_is_guest_allowed_hostname(raw.constData(), static_cast<size_t>(raw.size())) ||
        !QHostAddress(host_q).isNull()) {
      request.block(true);
    }
  }

 private:
  std::atomic<bool> closed_{false};
  std::atomic<bool> ready_{false};
  std::atomic<bool> allow_next_html_{false};
};

inline void install_webrtc_disable_script(QWebEnginePage* page) {
  if (page == nullptr) return;
  QWebEngineScript script;
  script.setName(QStringLiteral("nv-disable-webrtc"));
  script.setInjectionPoint(QWebEngineScript::DocumentCreation);
  script.setWorldId(QWebEngineScript::MainWorld);
  script.setRunsOnSubFrames(true);
  script.setSourceCode(QString::fromUtf8(NV_WEBVIEW_DISABLE_WEBRTC_JS));
  page->scripts().insert(script);
}

inline void validate_guest_base_url_or_throw(bool is_guest,
                                             const std::optional<std::string>& base_url) {
  if (!is_guest || !base_url.has_value() || base_url->empty()) return;
  const QUrl qurl =
      QUrl::fromEncoded(QByteArray(base_url->data(), static_cast<qsizetype>(base_url->size())));
  if (!qurl.isValid()) {
    throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED, "guest webview base_url is invalid");
  }
  if (qurl == QUrl(QStringLiteral("about:blank"))) return;
  if (qurl.scheme() != QLatin1String("https")) {
    throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED,
                                "guest webview base_url must use https");
  }
  const QString host_q = qurl.host();
  const QByteArray raw = qurl.host(QUrl::FullyEncoded).toUtf8();
  if (!nv_webview_is_guest_allowed_hostname(raw.constData(), static_cast<size_t>(raw.size())) ||
      !QHostAddress(host_q).isNull()) {
    throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED,
                                "guest webview base_url host is not allowed");
  }
}

inline void load_html_coordinated(QWebEngineView* view, PolicyWebEnginePage* page,
                                  GuestRequests* guard, std::string_view html,
                                  const std::optional<std::string>& base_url) {
  const QString qhtml = QString::fromUtf8(html.data(), static_cast<qsizetype>(html.size()));
  const QUrl qbase = base_url ? QUrl(QString::fromStdString(*base_url))
                              : QUrl(QStringLiteral("about:blank"));
  if (page != nullptr) page->allowNextHtmlLoad();
  if (guard != nullptr) guard->allowNextHtmlLoad();
  view->setHtml(qhtml, qbase);
}

inline void load_url_coordinated(QWebEngineView* view, PolicyWebEnginePage* page,
                                 GuestRequests* guard, const std::string& url) {
  if (page != nullptr) page->clearPendingHtmlLoad();
  if (guard != nullptr) guard->clearPendingHtmlLoad();
  view->setUrl(QUrl(QString::fromStdString(url)));
}

inline GuestRequests* configure_proxy(QWebEnginePage* page, const nv::webview_cxx::Proxy& route,
                                      std::function<void()> on_ready,
                                      std::function<void()> on_timeout) {
  auto* profile = page->profile();
  auto* guard = new GuestRequests(profile);
  profile->setUrlRequestInterceptor(guard);

  auto* probe_timer = new QTimer(page);
  probe_timer->setInterval(50);
  auto attempts = std::make_shared<int>(0);
  auto auth_fails = std::make_shared<int>(0);
  QObject::connect(probe_timer, &QTimer::timeout, page,
                   [page, guard, probe_timer, attempts, on_timeout]() {
    if (guard->isClosed() || guard->isReady()) {
      probe_timer->stop();
      return;
    }
    if (++(*attempts) > 40) {
      probe_timer->stop();
      guard->close();
      if (on_timeout) on_timeout();
      return;
    }
    page->setUrl(QUrl(QString::fromLatin1(kProxyProbeUrl)));
  });

  QObject::connect(page, &QWebEnginePage::proxyAuthenticationRequired, page,
                   [page, route, guard, probe_timer, auth_fails, on_ready = std::move(on_ready)](
                       const QUrl&, QAuthenticator* auth, const QString& host) {
    if (guard->isClosed()) return;
    const bool match = host == QLatin1String("127.0.0.1") &&
                       auth->realm() == QString::fromStdString(route.realm);
    if (!match || *auth_fails >= 4) return;
    ++(*auth_fails);
    auth->setUser(QString::fromStdString(route.user));
    auth->setPassword(QString::fromStdString(route.password));
    if (!guard->isReady()) {
      guard->markReady();
      probe_timer->stop();
      QMetaObject::invokeMethod(page, [on_ready] { if (on_ready) on_ready(); }, Qt::QueuedConnection);
    }
  });
  QObject::connect(page, &QWebEnginePage::loadStarted, page, [auth_fails]() { *auth_fails = 0; });

  page->setUrl(QUrl(QString::fromLatin1(kProxyProbeUrl)));
  probe_timer->start();
  return guard;
}

}  // namespace nv::webview_qt::detail
