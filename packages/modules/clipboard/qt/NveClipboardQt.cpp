#include "NveClipboardQt.hpp"

#include <nve/os_modules/ui_dispatch_qt.hpp>

#include <QByteArray>
#include <QClipboard>
#include <QGuiApplication>
#include <QMimeData>
#include <QString>

namespace nve::clipboard_qt {

namespace {

QClipboard* require_clipboard() {
  QClipboard* cb = QGuiApplication::clipboard();
  if (cb == nullptr) {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "QGuiApplication::clipboard() unavailable");
  }
  return cb;
}

}  // namespace

QtClipboardHost::QtClipboardHost(std::shared_ptr<nve::os_modules::UiDispatchGate> gate)
    : gate_(gate != nullptr ? std::move(gate) : std::make_shared<nve::os_modules::UiDispatchGate>()) {}

void QtClipboardHost::set_dispatch_gate(
    std::shared_ptr<nve::os_modules::UiDispatchGate> gate) noexcept {
  if (gate != nullptr) gate_ = std::move(gate);
}

std::optional<std::string> QtClipboardHost::readText(NveSurfaceToken /*surface*/) {
  return nve::os_modules::run_sync_on_qt_main(gate_, []() -> std::optional<std::string> {
    QClipboard* cb = require_clipboard();
    const QMimeData* mime = cb->mimeData();
    if (mime == nullptr || !mime->hasText()) {
      return std::nullopt;
    }
    const QByteArray utf8 = cb->text().toUtf8();
    return std::string(utf8.constData(), static_cast<size_t>(utf8.size()));
  });
}

void QtClipboardHost::writeText(NveSurfaceToken /*surface*/, std::string_view text) {
  std::string owned(text);
  nve::os_modules::run_sync_on_qt_main(gate_, [owned = std::move(owned)]() {
    QClipboard* cb = require_clipboard();
    const QString qtext = QString::fromUtf8(owned.data(), static_cast<qsizetype>(owned.size()));
    cb->setText(qtext);
  });
}

bool QtClipboardHost::hasText(NveSurfaceToken /*surface*/) {
  return nve::os_modules::run_sync_on_qt_main(gate_, []() -> bool {
    QClipboard* cb = require_clipboard();
    const QMimeData* mime = cb->mimeData();
    return mime != nullptr && mime->hasText() && !cb->text().isEmpty();
  });
}

void QtClipboardHost::clear(NveSurfaceToken /*surface*/) {
  nve::os_modules::run_sync_on_qt_main(gate_, []() {
    QClipboard* cb = require_clipboard();
    cb->clear();
  });
}

void QtClipboardHost::readTextAsync(
    NveSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  auto shared_cb =
      std::make_shared<std::function<void(int32_t, std::optional<std::string>)>>(std::move(on_done));
  nve::os_modules::post_to_qt_main(
      gate_,
      [shared_cb]() {
        if (!*shared_cb) return;
        try {
          QClipboard* cb = require_clipboard();
          const QMimeData* mime = cb->mimeData();
          if (mime == nullptr || !mime->hasText()) {
            (*shared_cb)(NVE_MOD_OK, std::nullopt);
            return;
          }
          const QByteArray utf8 = cb->text().toUtf8();
          (*shared_cb)(NVE_MOD_OK, std::string(utf8.constData(), static_cast<size_t>(utf8.size())));
        } catch (const nve::host::DirectError& e) {
          (*shared_cb)(e.code() < 0 ? e.code() : NVE_MOD_INTERNAL_ERROR, std::nullopt);
        } catch (...) {
          (*shared_cb)(NVE_MOD_INTERNAL_ERROR, std::nullopt);
        }
      },
      [shared_cb]() {
        if (*shared_cb) (*shared_cb)(NVE_MOD_CANCELLED, std::nullopt);
      });
}

}  // namespace nve::clipboard_qt
