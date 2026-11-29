#include "NveClipboardQt.hpp"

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

std::optional<std::string> QtClipboardHost::readText(NveSurfaceToken /*surface*/) {
  QClipboard* cb = require_clipboard();
  const QMimeData* mime = cb->mimeData();
  if (mime == nullptr || !mime->hasText()) {
    return std::nullopt;
  }
  const QByteArray utf8 = cb->text().toUtf8();
  return std::string(utf8.constData(), static_cast<size_t>(utf8.size()));
}

void QtClipboardHost::writeText(NveSurfaceToken /*surface*/, std::string_view text) {
  QClipboard* cb = require_clipboard();
  const QString qtext = QString::fromUtf8(text.data(), static_cast<qsizetype>(text.size()));
  cb->setText(qtext);
}

bool QtClipboardHost::hasText(NveSurfaceToken /*surface*/) {
  QClipboard* cb = require_clipboard();
  const QMimeData* mime = cb->mimeData();
  return mime != nullptr && mime->hasText() && !cb->text().isEmpty();
}

void QtClipboardHost::clear(NveSurfaceToken /*surface*/) {
  QClipboard* cb = require_clipboard();
  cb->clear();
}

void QtClipboardHost::readTextAsync(
    NveSurfaceToken surface,
    uint64_t /*request_id*/,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  try {
    on_done(NVE_MOD_OK, readText(surface));
  } catch (const nve::host::DirectError& e) {
    on_done(e.code() < 0 ? e.code() : NVE_MOD_INTERNAL_ERROR, std::nullopt);
  } catch (...) {
    on_done(NVE_MOD_INTERNAL_ERROR, std::nullopt);
  }
}

}  // namespace nve::clipboard_qt
