// Internal Qt 6 WebEngine page policy, per-page User-Agent interceptor, QWebChannel bootstrap,
// and QVariant JS-result serialization helpers used by `qt/Host.cpp`.
#pragma once

#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE

#include <nv/webview/validation.hpp>

#include <QByteArray>
#include <QFile>
#include <QIODevice>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QMetaType>
#include <QString>
#include <QUrl>
#include <QVariant>
#include <QWebEnginePage>
#include <QWebEngineProfile>
#include <QWebEngineScript>
#include <QWebEngineScriptCollection>
#include <QWebEngineUrlRequestInfo>
#include <QWebEngineUrlRequestInterceptor>

#include <string>
#include <string_view>
#include <utility>

namespace nv::webview_qt::detail {

namespace wv = nv::webview_cxx;

class UserAgentInterceptor final : public QWebEngineUrlRequestInterceptor {
 public:
  explicit UserAgentInterceptor(QByteArray ua, QObject* parent = nullptr)
      : QWebEngineUrlRequestInterceptor(parent), ua_(std::move(ua)) {}

  void interceptRequest(QWebEngineUrlRequestInfo& info) override {
    info.setHttpHeader(QByteArrayLiteral("User-Agent"), ua_);
  }

 private:
  QByteArray ua_;
};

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

inline void install_bridge_script(QWebEnginePage* page) {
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

inline std::string stringify_qvariant(const QVariant& val) {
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

}  // namespace nv::webview_qt::detail

#endif  // defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE
