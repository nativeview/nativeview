#include "NveClipboardQt.hpp"

#include <nve/clipboard/clipboard_host_helpers.hpp>
#include <nve/os_modules/ui_dispatch_qt.hpp>

#include <QByteArray>
#include <QClipboard>
#include <QGuiApplication>
#include <QMimeData>
#include <QString>

#include <atomic>
#include <mutex>
#include <unordered_map>
#include <utility>

namespace nve::clipboard_qt {

namespace {

QClipboard* require_clipboard() {
  QClipboard* cb = QGuiApplication::clipboard();
  if (cb == nullptr) {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "QGuiApplication::clipboard() unavailable");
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

}  // namespace

struct QtClipboardHost::State {
  struct PendingOp {
    std::function<void(int32_t, std::optional<std::string>)> on_read_done;
    std::function<void(int32_t)> on_write_done;
    std::atomic<bool> cancelled{false};
    std::atomic<bool> completed{false};

    void complete_cancelled() { nve::clipboard_detail::complete_pending_cancelled(*this); }
  };

  std::mutex mu;
  std::unordered_map<uint64_t, std::shared_ptr<PendingOp>> pending;
  nve::clipboard_detail::CancelTombstones tombstones;

  void erase_if_match(uint64_t request_id, const std::shared_ptr<PendingOp>& entry) {
    nve::clipboard_detail::erase_pending_if_match(mu, pending, request_id, entry);
  }
};

QtClipboardHost::QtClipboardHost(std::shared_ptr<nve::os_modules::UiDispatchGate> gate)
    : gate_(gate != nullptr ? std::move(gate) : std::make_shared<nve::os_modules::UiDispatchGate>()),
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
    std::shared_ptr<nve::os_modules::UiDispatchGate> gate) noexcept {
  if (gate != nullptr) gate_ = std::move(gate);
}

std::optional<std::string> QtClipboardHost::readText(NveSurfaceToken /*surface*/) {
  return nve::os_modules::run_sync_on_qt_main(gate_, []() -> std::optional<std::string> {
    return read_mime_text_utf8(require_clipboard());
  });
}

void QtClipboardHost::writeText(NveSurfaceToken /*surface*/, std::string_view text) {
  if (text.find('\0') != std::string_view::npos) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "Qt clipboard text must not contain NUL bytes");
  }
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
    return mime != nullptr && mime->hasText() && !mime->text().isEmpty();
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
  nve::os_modules::post_to_qt_main(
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
          cb(NVE_MOD_OK, read_mime_text_utf8(require_clipboard()));
        } catch (const nve::host::DirectError& e) {
          cb(e.code() < 0 ? e.code() : NVE_MOD_INTERNAL_ERROR, std::nullopt);
        } catch (...) {
          cb(NVE_MOD_INTERNAL_ERROR, std::nullopt);
        }
      },
      [state, entry, request_id]() {
        state->erase_if_match(request_id, entry);
        entry->complete_cancelled();
      });
}

void QtClipboardHost::writeTextAsync(
    NveSurfaceToken /*surface*/,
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
      if (auto cb = std::move(entry->on_write_done)) cb(NVE_MOD_INVALID_ARG);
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
  nve::os_modules::post_to_qt_main(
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
          cb(NVE_MOD_OK);
        } catch (const nve::host::DirectError& e) {
          cb(e.code() < 0 ? e.code() : NVE_MOD_INTERNAL_ERROR);
        } catch (...) {
          cb(NVE_MOD_INTERNAL_ERROR);
        }
      },
      [state, entry, request_id]() {
        state->erase_if_match(request_id, entry);
        entry->complete_cancelled();
      });
}

void QtClipboardHost::cancel(NveSurfaceToken /*surface*/, uint64_t request_id) {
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

}  // namespace nve::clipboard_qt
