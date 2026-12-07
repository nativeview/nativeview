#include <nv/clipboard/qt/host.hpp>

#include <nv/clipboard/host_helpers.hpp>
#include <nv/os_modules/ui_dispatch_qt.hpp>

#include <QByteArray>
#include <QClipboard>
#include <QGuiApplication>
#include <QMimeData>
#include <QString>

#include <atomic>
#include <mutex>
#include <unordered_map>
#include <utility>

namespace nv::clipboard_qt {

namespace {

QClipboard* require_clipboard() {
  QClipboard* cb = QGuiApplication::clipboard();
  if (cb == nullptr) {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "QGuiApplication::clipboard() unavailable");
  }
  return cb;
}

std::optional<std::string> read_mime_text_utf8(QClipboard* cb) {
  const QMimeData* mime = cb->mimeData();
  if (mime == nullptr || !mime->hasText()) {
    return std::nullopt;
  }
  const QByteArray utf8 = mime->text().toUtf8();
  return std::string(utf8.constData(), static_cast<size_t>(utf8.size()));
}

std::optional<nv::hybrid::RichClipboardPayload> read_mime_rich(QClipboard* cb) {
  const QMimeData* mime = cb->mimeData();
  if (mime == nullptr) return std::nullopt;
  nv::hybrid::RichClipboardPayload out{};
  if (mime->hasText()) {
    const QByteArray utf8 = mime->text().toUtf8();
    out.plainText = std::string(utf8.constData(), static_cast<size_t>(utf8.size()));
  }
  if (mime->hasHtml()) {
    const QByteArray utf8 = mime->html().toUtf8();
    out.html = std::string(utf8.constData(), static_cast<size_t>(utf8.size()));
  }
  if (mime->hasFormat(QStringLiteral("text/rtf"))) {
    const QByteArray raw = mime->data(QStringLiteral("text/rtf"));
    out.rtf = std::string(raw.constData(), static_cast<size_t>(raw.size()));
  } else if (mime->hasFormat(QStringLiteral("application/rtf"))) {
    const QByteArray raw = mime->data(QStringLiteral("application/rtf"));
    out.rtf = std::string(raw.constData(), static_cast<size_t>(raw.size()));
  }
  if (!out.plainText.has_value() && !out.html.has_value() && !out.rtf.has_value()) {
    return std::nullopt;
  }
  return out;
}

void write_mime_rich(QClipboard* cb, const nv::hybrid::RichClipboardPayload& payload) {
  auto* mime = new QMimeData();
  if (payload.plainText.has_value()) {
    mime->setText(QString::fromUtf8(
        payload.plainText->data(), static_cast<qsizetype>(payload.plainText->size())));
  }
  if (payload.html.has_value()) {
    mime->setHtml(
        QString::fromUtf8(payload.html->data(), static_cast<qsizetype>(payload.html->size())));
  }
  if (payload.rtf.has_value()) {
    mime->setData(
        QStringLiteral("text/rtf"),
        QByteArray(payload.rtf->data(), static_cast<qsizetype>(payload.rtf->size())));
  }
  cb->setMimeData(mime);
}

void validate_qt_rich(const nv::hybrid::RichClipboardPayload& payload) {
  if (!payload.plainText.has_value() && !payload.html.has_value() && !payload.rtf.has_value()) {
    throw nv::host::DirectError(
        NV_MOD_INVALID_ARG, "Qt rich clipboard payload must have at least one representation");
  }
  auto check = [](const std::optional<std::string>& opt) {
    if (opt.has_value() && opt->find('\0') != std::string::npos) {
      throw nv::host::DirectError(
          NV_MOD_INVALID_ARG, "Qt clipboard text must not contain NUL bytes");
    }
  };
  check(payload.plainText);
  check(payload.html);
  check(payload.rtf);
}

}  // namespace

struct QtClipboardHost::State {
  struct PendingOp {
    std::function<void(int32_t, std::optional<std::string>)> on_read_done;
    std::function<void(int32_t)> on_write_done;
    std::atomic<bool> cancelled{false};
    std::atomic<bool> completed{false};

    void complete_cancelled() { nv::clipboard_detail::complete_pending_cancelled(*this); }
  };

  std::mutex mu;
  std::unordered_map<uint64_t, std::shared_ptr<PendingOp>> pending;
  nv::clipboard_detail::CancelTombstones tombstones;

  void erase_if_match(uint64_t request_id, const std::shared_ptr<PendingOp>& entry) {
    nv::clipboard_detail::erase_pending_if_match(mu, pending, request_id, entry);
  }
};

QtClipboardHost::QtClipboardHost(std::shared_ptr<nv::os_modules::UiDispatchGate> gate)
    : gate_(gate != nullptr ? std::move(gate) : std::make_shared<nv::os_modules::UiDispatchGate>()),
      state_(std::make_shared<State>()) {}

QtClipboardHost::~QtClipboardHost() {
  std::lock_guard<std::mutex> lock(state_->mu);
  for (auto& [id, entry] : state_->pending) {
    (void)id;
    entry->cancelled.store(true, std::memory_order_release);
    entry->completed.store(true, std::memory_order_release);
  }
  state_->pending.clear();
}

void QtClipboardHost::set_dispatch_gate(
    std::shared_ptr<nv::os_modules::UiDispatchGate> gate) noexcept {
  if (gate != nullptr) gate_ = std::move(gate);
}

std::optional<std::string> QtClipboardHost::readText(NvSurfaceToken /*surface*/) {
  return nv::os_modules::run_sync_on_qt_main(gate_, []() -> std::optional<std::string> {
    return read_mime_text_utf8(require_clipboard());
  });
}

void QtClipboardHost::writeText(NvSurfaceToken /*surface*/, std::string_view text) {
  if (text.find('\0') != std::string_view::npos) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "Qt clipboard text must not contain NUL bytes");
  }
  std::string owned(text);
  nv::os_modules::run_sync_on_qt_main(gate_, [owned = std::move(owned)]() {
    QClipboard* cb = require_clipboard();
    const QString qtext = QString::fromUtf8(owned.data(), static_cast<qsizetype>(owned.size()));
    cb->setText(qtext);
  });
}

bool QtClipboardHost::hasText(NvSurfaceToken /*surface*/) {
  return nv::os_modules::run_sync_on_qt_main(gate_, []() -> bool {
    QClipboard* cb = require_clipboard();
    const QMimeData* mime = cb->mimeData();
    return mime != nullptr && mime->hasText() && !mime->text().isEmpty();
  });
}

void QtClipboardHost::clear(NvSurfaceToken /*surface*/) {
  nv::os_modules::run_sync_on_qt_main(gate_, []() {
    QClipboard* cb = require_clipboard();
    cb->clear();
  });
}

void QtClipboardHost::readTextAsync(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  auto entry = std::make_shared<State::PendingOp>();
  entry->on_read_done = std::move(on_done);
  std::shared_ptr<State::PendingOp> displaced;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    if (state_->tombstones.consume_unlocked(request_id)) {
      entry->complete_cancelled();
      return;
    }
    auto it = state_->pending.find(request_id);
    if (it != state_->pending.end()) {
      displaced = std::move(it->second);
      it->second = entry;
    } else {
      state_->pending.emplace(request_id, entry);
    }
  }
  if (displaced != nullptr) {
    displaced->cancelled.store(true, std::memory_order_release);
    displaced->complete_cancelled();
  }

  const auto state = state_;
  nv::os_modules::post_to_qt_main(
      gate_,
      [state, entry, request_id]() {
        state->erase_if_match(request_id, entry);
        if (entry->cancelled.load(std::memory_order_acquire)) {
          entry->complete_cancelled();
          return;
        }
        if (entry->completed.exchange(true, std::memory_order_acq_rel)) return;
        auto cb = std::move(entry->on_read_done);
        if (!cb) return;
        try {
          cb(NV_MOD_OK, read_mime_text_utf8(require_clipboard()));
        } catch (const nv::host::DirectError& e) {
          cb(e.code() < 0 ? e.code() : NV_MOD_INTERNAL_ERROR, std::nullopt);
        } catch (...) {
          cb(NV_MOD_INTERNAL_ERROR, std::nullopt);
        }
      },
      [state, entry, request_id]() {
        state->erase_if_match(request_id, entry);
        entry->complete_cancelled();
      });
}

void QtClipboardHost::writeTextAsync(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    std::string_view text,
    std::function<void(int32_t)> on_done) {
  auto entry = std::make_shared<State::PendingOp>();
  entry->on_write_done = std::move(on_done);
  std::shared_ptr<State::PendingOp> displaced;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    if (state_->tombstones.consume_unlocked(request_id)) {
      entry->complete_cancelled();
      return;
    }
    if (text.find('\0') != std::string_view::npos) {
      if (auto cb = std::move(entry->on_write_done)) cb(NV_MOD_INVALID_ARG);
      return;
    }
    auto it = state_->pending.find(request_id);
    if (it != state_->pending.end()) {
      displaced = std::move(it->second);
      it->second = entry;
    } else {
      state_->pending.emplace(request_id, entry);
    }
  }
  if (displaced != nullptr) {
    displaced->cancelled.store(true, std::memory_order_release);
    displaced->complete_cancelled();
  }

  const auto state = state_;
  std::string owned(text);
  nv::os_modules::post_to_qt_main(
      gate_,
      [state, entry, request_id, owned = std::move(owned)]() {
        state->erase_if_match(request_id, entry);
        if (entry->cancelled.load(std::memory_order_acquire)) {
          entry->complete_cancelled();
          return;
        }
        if (entry->completed.exchange(true, std::memory_order_acq_rel)) return;
        auto cb = std::move(entry->on_write_done);
        if (!cb) return;
        try {
          QClipboard* qcb = require_clipboard();
          const QString qtext =
              QString::fromUtf8(owned.data(), static_cast<qsizetype>(owned.size()));
          qcb->setText(qtext);
          cb(NV_MOD_OK);
        } catch (const nv::host::DirectError& e) {
          cb(e.code() < 0 ? e.code() : NV_MOD_INTERNAL_ERROR);
        } catch (...) {
          cb(NV_MOD_INTERNAL_ERROR);
        }
      },
      [state, entry, request_id]() {
        state->erase_if_match(request_id, entry);
        entry->complete_cancelled();
      });
}

void QtClipboardHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  std::shared_ptr<State::PendingOp> entry;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    const auto it = state_->pending.find(request_id);
    if (it != state_->pending.end()) {
      entry = std::move(it->second);
      state_->pending.erase(it);
    } else {
      state_->tombstones.record_unlocked(request_id);
    }
  }
  if (entry != nullptr) {
    entry->cancelled.store(true, std::memory_order_release);
    entry->complete_cancelled();
  }
}

std::optional<nv::hybrid::RichClipboardPayload> QtClipboardHost::readRich(
    NvSurfaceToken /*surface*/) {
  return nv::os_modules::run_sync_on_qt_main(
      gate_, []() -> std::optional<nv::hybrid::RichClipboardPayload> {
        return read_mime_rich(require_clipboard());
      });
}

void QtClipboardHost::writeRich(
    NvSurfaceToken /*surface*/,
    const nv::hybrid::RichClipboardPayload& payload) {
  validate_qt_rich(payload);
  nv::hybrid::RichClipboardPayload owned = payload;
  nv::os_modules::run_sync_on_qt_main(gate_, [owned = std::move(owned)]() {
    write_mime_rich(require_clipboard(), owned);
  });
}

bool QtClipboardHost::hasFormat(
    NvSurfaceToken /*surface*/, nv::hybrid::ClipboardFormat format) {
  return nv::os_modules::run_sync_on_qt_main(gate_, [format]() -> bool {
    QClipboard* cb = require_clipboard();
    const QMimeData* mime = cb->mimeData();
    if (mime == nullptr) return false;
    switch (format) {
      case nv::hybrid::ClipboardFormat::PlainText:
        return mime->hasText() && !mime->text().isEmpty();
      case nv::hybrid::ClipboardFormat::Html:
        return mime->hasHtml() && !mime->html().isEmpty();
      case nv::hybrid::ClipboardFormat::Rtf:
        return (mime->hasFormat(QStringLiteral("text/rtf")) &&
                !mime->data(QStringLiteral("text/rtf")).isEmpty()) ||
               (mime->hasFormat(QStringLiteral("application/rtf")) &&
                !mime->data(QStringLiteral("application/rtf")).isEmpty());
    }
    return false;
  });
}

void QtClipboardHost::readRichAsync(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    std::function<void(int32_t, std::optional<nv::hybrid::RichClipboardPayload>)> on_done) {
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    if (state_->tombstones.consume_unlocked(request_id)) {
      if (on_done) on_done(NV_MOD_CANCELLED, std::nullopt);
      return;
    }
  }
  nv::os_modules::post_to_qt_main(
      gate_,
      [on_done]() {
        if (!on_done) return;
        try {
          on_done(NV_MOD_OK, read_mime_rich(require_clipboard()));
        } catch (const nv::host::DirectError& e) {
          on_done(e.code() < 0 ? e.code() : NV_MOD_INTERNAL_ERROR, std::nullopt);
        } catch (...) {
          on_done(NV_MOD_INTERNAL_ERROR, std::nullopt);
        }
      },
      [on_done]() {
        if (on_done) on_done(NV_MOD_CANCELLED, std::nullopt);
      });
}

void QtClipboardHost::writeRichAsync(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    const nv::hybrid::RichClipboardPayload& payload,
    std::function<void(int32_t)> on_done) {
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    if (state_->tombstones.consume_unlocked(request_id)) {
      if (on_done) on_done(NV_MOD_CANCELLED);
      return;
    }
  }
  try {
    validate_qt_rich(payload);
  } catch (const nv::host::DirectError& e) {
    if (on_done) on_done(e.code() < 0 ? e.code() : NV_MOD_INVALID_ARG);
    return;
  }
  nv::hybrid::RichClipboardPayload owned = payload;
  nv::os_modules::post_to_qt_main(
      gate_,
      [on_done, owned = std::move(owned)]() {
        if (!on_done) return;
        try {
          write_mime_rich(require_clipboard(), owned);
          on_done(NV_MOD_OK);
        } catch (const nv::host::DirectError& e) {
          on_done(e.code() < 0 ? e.code() : NV_MOD_INTERNAL_ERROR);
        } catch (...) {
          on_done(NV_MOD_INTERNAL_ERROR);
        }
      },
      [on_done]() {
        if (on_done) on_done(NV_MOD_CANCELLED);
      });
}

}  // namespace nv::clipboard_qt
