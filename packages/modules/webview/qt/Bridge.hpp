// Internal QWebChannel bridge QObject exposed to hosted pages as `nvBridge`.
#pragma once

#if defined(NV_HAS_QT_WEBENGINE) && NV_HAS_QT_WEBENGINE

#include <QObject>
#include <QString>

#include <functional>
#include <utility>

namespace nv::webview_qt {

class NvWebBridge final : public QObject {
  Q_OBJECT
 public:
  explicit NvWebBridge(std::function<void(const QString&)> on_message, QObject* parent = nullptr)
      : QObject(parent), on_message_(std::move(on_message)) {}

  Q_INVOKABLE void postMessage(const QString& body) {
    if (on_message_) on_message_(body);
  }

 private:
  std::function<void(const QString&)> on_message_;
};

}  // namespace nv::webview_qt

#endif  // NV_HAS_QT_WEBENGINE
