#include <nv/filesystem/qt/host.hpp>

#include <nv/filesystem/helpers.hpp>
#include <nv/os_modules/ui_dispatch_qt.hpp>

#include <QByteArray>
#include <QCoreApplication>
#include <QDir>
#include <QFileDialog>
#include <QMetaObject>
#include <QObject>
#include <QPointer>
#include <QStandardPaths>
#include <QString>
#include <QStringList>
#include <QThread>
#include <QWidget>

#include <atomic>
#include <mutex>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nv::filesystem_qt {

struct QtFilesystemHost::State {
  struct PendingDialog {
    QPointer<QFileDialog> dialog;
    std::atomic<bool> cancelled{false};
    std::atomic<bool> completed{false};
  };

  QPointer<QWidget> parent;
  std::mutex mu;
  std::unordered_map<uint64_t, std::shared_ptr<PendingDialog>> pending;
};

namespace {

QStringList to_qstring_filters(const std::vector<nv::hybrid::FileFilter>& filters) {
  const auto formatted = nv::filesystem_cxx::format_qt_name_filters(filters);
  QStringList out;
  out.reserve(static_cast<qsizetype>(formatted.size()));
  for (const auto& s : formatted) {
    out.append(QString::fromUtf8(s.data(), static_cast<qsizetype>(s.size())));
  }
  return out;
}

std::string qstring_to_utf8(const QString& s) {
  const QByteArray utf8 = s.toUtf8();
  return std::string(utf8.constData(), static_cast<size_t>(utf8.size()));
}

void reject_entry_on_qt_thread(
    const std::shared_ptr<nv::os_modules::UiDispatchGate>& gate,
    std::shared_ptr<QtFilesystemHost::State::PendingDialog> entry,
    bool delete_later) {
  // Mirror `cancel_g_cancellable_on_gtk_main`: teardown/cancellation dismissal must NOT be gated
  // on `gate->is_closed()`, otherwise open parentless `QFileDialog` instances leak after
  // `dispatch_gate_->close()` during `unregister_all()`.
  auto dismiss = [entry = std::move(entry), delete_later]() {
    if (entry->dialog != nullptr) {
      entry->dialog->reject();
      if (delete_later && entry->dialog != nullptr) {
        entry->dialog->deleteLater();
      }
    }
  };
  QCoreApplication* app = QCoreApplication::instance();
  const bool on_qt_main = (gate != nullptr && nv::os_modules::is_on_qt_main_thread(*gate)) ||
                          (app != nullptr && QThread::currentThread() == app->thread());
  if (on_qt_main) {
    dismiss();
    return;
  }
  if (app != nullptr) {
    QMetaObject::invokeMethod(app, std::move(dismiss), Qt::QueuedConnection);
  }
}

}  // namespace

QtFilesystemHost::QtFilesystemHost(
    QWidget* parent, std::shared_ptr<nv::os_modules::UiDispatchGate> gate)
    : gate_(gate != nullptr ? std::move(gate) : std::make_shared<nv::os_modules::UiDispatchGate>()),
      state_(std::make_shared<State>()) {
  state_->parent = parent;
}

void QtFilesystemHost::set_dispatch_gate(
    std::shared_ptr<nv::os_modules::UiDispatchGate> gate) noexcept {
  if (gate != nullptr) gate_ = std::move(gate);
}

QtFilesystemHost::~QtFilesystemHost() {
  std::vector<std::shared_ptr<State::PendingDialog>> active;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    active.reserve(state_->pending.size());
    for (auto& [id, entry] : state_->pending) {
      (void)id;
      entry->cancelled.store(true, std::memory_order_release);
      entry->completed.store(true, std::memory_order_release);
      active.push_back(std::move(entry));
    }
    state_->pending.clear();
  }
  for (auto& entry : active) {
    reject_entry_on_qt_thread(gate_, std::move(entry), true);
  }
}

void QtFilesystemHost::set_parent_widget(QWidget* parent) noexcept { state_->parent = parent; }

nv::hybrid::FilesystemCapabilities QtFilesystemHost::capabilities(NvSurfaceToken /*surface*/) {
  return nv::filesystem_cxx::make_desktop_capabilities();
}

std::string QtFilesystemHost::standardPath(
    NvSurfaceToken /*surface*/, nv::hybrid::StandardPathKind kind) {
  QString path;
  switch (kind) {
    case nv::hybrid::StandardPathKind::Data:
      path = QStandardPaths::writableLocation(QStandardPaths::AppDataLocation);
      if (path.isEmpty()) path = QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation);
      break;
    case nv::hybrid::StandardPathKind::Cache:
      path = QStandardPaths::writableLocation(QStandardPaths::CacheLocation);
      if (path.isEmpty()) path = QStandardPaths::writableLocation(QStandardPaths::GenericCacheLocation);
      break;
    case nv::hybrid::StandardPathKind::Config:
      path = QStandardPaths::writableLocation(QStandardPaths::AppConfigLocation);
      if (path.isEmpty()) path = QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation);
      break;
    case nv::hybrid::StandardPathKind::Temp:
      path = QStandardPaths::writableLocation(QStandardPaths::TempLocation);
      break;
    case nv::hybrid::StandardPathKind::Documents:
      path = QStandardPaths::writableLocation(QStandardPaths::DocumentsLocation);
      break;
    case nv::hybrid::StandardPathKind::Downloads:
      path = QStandardPaths::writableLocation(QStandardPaths::DownloadLocation);
      break;
  }
  if (path.isEmpty()) {
    throw nv::host::DirectError(NV_MOD_IO_ERROR, "QStandardPaths returned empty location");
  }
  return qstring_to_utf8(QDir::toNativeSeparators(path));
}

void QtFilesystemHost::pickFiles(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    const nv::hybrid::FilePickerOptions& opts,
    std::function<void(int32_t, std::vector<std::string>)> on_done) {
  auto entry = std::make_shared<State::PendingDialog>();
  std::shared_ptr<State::PendingDialog> displaced;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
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
    reject_entry_on_qt_thread(gate_, std::move(displaced), false);
  }

  auto shared_cb =
      std::make_shared<std::function<void(int32_t, std::vector<std::string>)>>(std::move(on_done));
  const auto state = state_;
  auto abort_fn = [state, entry, request_id, shared_cb]() {
    nv::filesystem_cxx::untrack_pending(state, request_id, entry);
    if (!entry->completed.exchange(true, std::memory_order_acq_rel) && *shared_cb) {
      (*shared_cb)(NV_MOD_CANCELLED, {});
    }
  };

  nv::os_modules::post_to_qt_main(
      gate_,
      [state, entry, request_id, opts, shared_cb]() mutable {
        if (entry->completed.load(std::memory_order_acquire)) return;
        if (entry->cancelled.load(std::memory_order_acquire)) {
          nv::filesystem_cxx::untrack_pending(state, request_id, entry);
          if (!entry->completed.exchange(true, std::memory_order_acq_rel) && *shared_cb) {
            (*shared_cb)(NV_MOD_CANCELLED, {});
          }
          return;
        }

        auto* dialog = new QFileDialog(state->parent.data());
        dialog->setAcceptMode(QFileDialog::AcceptOpen);
        dialog->setWindowModality(Qt::WindowModal);
        if (opts.title.has_value() && !opts.title->empty()) {
          dialog->setWindowTitle(
              QString::fromUtf8(opts.title->data(), static_cast<qsizetype>(opts.title->size())));
        }
        if (opts.initialDir.has_value() && !opts.initialDir->empty()) {
          dialog->setDirectory(QString::fromUtf8(
              opts.initialDir->data(), static_cast<qsizetype>(opts.initialDir->size())));
        }
        if (opts.pickDirectories) {
          dialog->setFileMode(QFileDialog::Directory);
          dialog->setOption(QFileDialog::ShowDirsOnly, true);
        } else if (opts.allowMultiple) {
          dialog->setFileMode(QFileDialog::ExistingFiles);
        } else {
          dialog->setFileMode(QFileDialog::ExistingFile);
        }
        if (!opts.pickDirectories && !opts.filters.empty()) {
          const QStringList qfilters = to_qstring_filters(opts.filters);
          if (!qfilters.isEmpty()) dialog->setNameFilters(qfilters);
        }
        entry->dialog = dialog;

        QObject::connect(
            dialog, &QFileDialog::finished, dialog,
            [state, entry, request_id, dialog, shared_cb](int result) {
              nv::filesystem_cxx::untrack_pending(state, request_id, entry);
              dialog->deleteLater();
              if (entry->completed.exchange(true, std::memory_order_acq_rel) || !*shared_cb) return;
              if (entry->cancelled.load(std::memory_order_acquire)) {
                (*shared_cb)(NV_MOD_CANCELLED, {});
                return;
              }
              if (result != QDialog::Accepted) {
                (*shared_cb)(NV_MOD_OK, {});
                return;
              }
              const QStringList selected = dialog->selectedFiles();
              std::vector<std::string> out;
              out.reserve(static_cast<size_t>(selected.size()));
              for (const QString& f : selected) {
                out.push_back(qstring_to_utf8(f));
              }
              (*shared_cb)(NV_MOD_OK, std::move(out));
            });

        // If the parent QWidget closes and destroys this child dialog without emitting `finished`,
        // complete cleanly with `NV_MOD_CANCELLED` instead of leaking the pending request.
        QObject::connect(
            dialog, &QObject::destroyed,
            [state, entry, request_id, shared_cb](QObject*) {
              nv::filesystem_cxx::untrack_pending(state, request_id, entry);
              if (!entry->completed.exchange(true, std::memory_order_acq_rel) && *shared_cb) {
                (*shared_cb)(NV_MOD_CANCELLED, {});
              }
            });

        dialog->open();
      },
      std::move(abort_fn));
}

void QtFilesystemHost::saveFile(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    const nv::hybrid::SaveFileOptions& opts,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  auto entry = std::make_shared<State::PendingDialog>();
  std::shared_ptr<State::PendingDialog> displaced;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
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
    reject_entry_on_qt_thread(gate_, std::move(displaced), false);
  }

  auto shared_cb =
      std::make_shared<std::function<void(int32_t, std::optional<std::string>)>>(std::move(on_done));
  const auto state = state_;
  auto abort_fn = [state, entry, request_id, shared_cb]() {
    nv::filesystem_cxx::untrack_pending(state, request_id, entry);
    if (!entry->completed.exchange(true, std::memory_order_acq_rel) && *shared_cb) {
      (*shared_cb)(NV_MOD_CANCELLED, std::nullopt);
    }
  };

  nv::os_modules::post_to_qt_main(
      gate_,
      [state, entry, request_id, opts, shared_cb]() mutable {
        if (entry->completed.load(std::memory_order_acquire)) return;
        if (entry->cancelled.load(std::memory_order_acquire)) {
          nv::filesystem_cxx::untrack_pending(state, request_id, entry);
          if (!entry->completed.exchange(true, std::memory_order_acq_rel) && *shared_cb) {
            (*shared_cb)(NV_MOD_CANCELLED, std::nullopt);
          }
          return;
        }

        auto* dialog = new QFileDialog(state->parent.data());
        dialog->setAcceptMode(QFileDialog::AcceptSave);
        dialog->setFileMode(QFileDialog::AnyFile);
        dialog->setWindowModality(Qt::WindowModal);
        if (opts.title.has_value() && !opts.title->empty()) {
          dialog->setWindowTitle(
              QString::fromUtf8(opts.title->data(), static_cast<qsizetype>(opts.title->size())));
        }
        if (opts.initialDir.has_value() && !opts.initialDir->empty()) {
          dialog->setDirectory(QString::fromUtf8(
              opts.initialDir->data(), static_cast<qsizetype>(opts.initialDir->size())));
        }
        if (opts.defaultName.has_value() && !opts.defaultName->empty()) {
          dialog->selectFile(QString::fromUtf8(
              opts.defaultName->data(), static_cast<qsizetype>(opts.defaultName->size())));
        }
        if (!opts.filters.empty()) {
          const QStringList qfilters = to_qstring_filters(opts.filters);
          if (!qfilters.isEmpty()) dialog->setNameFilters(qfilters);
        }
        entry->dialog = dialog;

        QObject::connect(
            dialog, &QFileDialog::finished, dialog,
            [state, entry, request_id, dialog, shared_cb](int result) {
              nv::filesystem_cxx::untrack_pending(state, request_id, entry);
              dialog->deleteLater();
              if (entry->completed.exchange(true, std::memory_order_acq_rel) || !*shared_cb) return;
              if (entry->cancelled.load(std::memory_order_acquire)) {
                (*shared_cb)(NV_MOD_CANCELLED, std::nullopt);
                return;
              }
              if (result != QDialog::Accepted) {
                (*shared_cb)(NV_MOD_OK, std::nullopt);
                return;
              }
              const QStringList selected = dialog->selectedFiles();
              if (selected.isEmpty()) {
                (*shared_cb)(NV_MOD_OK, std::nullopt);
                return;
              }
              (*shared_cb)(NV_MOD_OK, qstring_to_utf8(selected.first()));
            });

        QObject::connect(
            dialog, &QObject::destroyed,
            [state, entry, request_id, shared_cb](QObject*) {
              nv::filesystem_cxx::untrack_pending(state, request_id, entry);
              if (!entry->completed.exchange(true, std::memory_order_acq_rel) && *shared_cb) {
                (*shared_cb)(NV_MOD_CANCELLED, std::nullopt);
              }
            });

        dialog->open();
      },
      std::move(abort_fn));
}

void QtFilesystemHost::readFile(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    std::function<void(int32_t, std::vector<uint8_t>)> on_done) {
  nv::filesystem_cxx::dispatch_local_read_file(uri, on_done);
}

void QtFilesystemHost::writeFile(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    std::span<const uint8_t> data,
    std::function<void(int32_t)> on_done) {
  nv::filesystem_cxx::dispatch_local_write_file(uri, data, on_done);
}

void QtFilesystemHost::deleteFile(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    std::function<void(int32_t)> on_done) {
  nv::filesystem_cxx::dispatch_local_delete_file(uri, on_done);
}

void QtFilesystemHost::persistGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    nv::hybrid::AccessMode mode,
    std::function<void(int32_t, std::string)> on_done) {
  nv::filesystem_cxx::dispatch_local_persist_grant(uri, mode, on_done);
}

void QtFilesystemHost::resolveGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view token,
    std::function<void(int32_t, std::string)> on_done) {
  nv::filesystem_cxx::dispatch_local_resolve_grant(token, on_done);
}

void QtFilesystemHost::checkGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    nv::hybrid::AccessMode mode,
    std::function<void(int32_t, nv::hybrid::GrantState)> on_done) {
  nv::filesystem_cxx::dispatch_local_check_grant(uri, mode, on_done);
}

void QtFilesystemHost::requestGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    nv::hybrid::AccessMode mode,
    std::function<void(int32_t, nv::hybrid::GrantState)> on_done) {
  nv::filesystem_cxx::dispatch_local_check_grant(uri, mode, on_done);
}

void QtFilesystemHost::releaseGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view token,
    std::function<void(int32_t)> on_done) {
  nv::filesystem_cxx::dispatch_local_release_grant(token, on_done);
}

void QtFilesystemHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  std::shared_ptr<State::PendingDialog> entry;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    const auto it = state_->pending.find(request_id);
    if (it != state_->pending.end()) {
      entry = std::move(it->second);
      state_->pending.erase(it);
    }
  }
  if (entry != nullptr) {
    entry->cancelled.store(true, std::memory_order_release);
    reject_entry_on_qt_thread(gate_, std::move(entry), false);
  }
}

namespace {
struct FilesystemQtAutoRegister {
  FilesystemQtAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::FilesystemProvider>(
        nv::hybrid::FilesystemClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::FilesystemProvider> {
          return std::make_shared<QtFilesystemHost>();
        });
  }
};
const FilesystemQtAutoRegister g_filesystem_qt_autoregister{};
}  // namespace

}  // namespace nv::filesystem_qt

extern "C" void nv_filesystem_qt_autoregister_anchor() noexcept {}
