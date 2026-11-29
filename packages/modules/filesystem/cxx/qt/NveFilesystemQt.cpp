#include "NveFilesystemQt.hpp"

#include <nve/filesystem/filesystem_helpers.hpp>

#include <QByteArray>
#include <QDir>
#include <QFileDialog>
#include <QObject>
#include <QPointer>
#include <QStandardPaths>
#include <QString>
#include <QStringList>
#include <QWidget>

#include <atomic>
#include <mutex>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nve::filesystem_qt {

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

QStringList to_qstring_filters(const std::vector<nve::hybrid::FileFilter>& filters) {
  const auto formatted = nve::filesystem_cxx::format_qt_name_filters(filters);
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

}  // namespace

QtFilesystemHost::QtFilesystemHost(QWidget* parent) : state_(std::make_shared<State>()) {
  state_->parent = parent;
}

QtFilesystemHost::~QtFilesystemHost() {
  std::vector<std::shared_ptr<State::PendingDialog>> active;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    active.reserve(state_->pending.size());
    for (auto& [id, entry] : state_->pending) {
      (void)id;
      active.push_back(entry);
    }
    state_->pending.clear();
  }
  for (const auto& entry : active) {
    entry->cancelled.store(true, std::memory_order_release);
    entry->completed.store(true, std::memory_order_release);
    if (entry->dialog != nullptr) {
      entry->dialog->reject();
      entry->dialog->deleteLater();
    }
  }
}

void QtFilesystemHost::set_parent_widget(QWidget* parent) noexcept { state_->parent = parent; }

std::string QtFilesystemHost::standardPath(
    NveSurfaceToken /*surface*/, nve::hybrid::StandardPathKind kind) {
  QString path;
  switch (kind) {
    case nve::hybrid::StandardPathKind::Data:
      path = QStandardPaths::writableLocation(QStandardPaths::AppDataLocation);
      if (path.isEmpty()) path = QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation);
      break;
    case nve::hybrid::StandardPathKind::Cache:
      path = QStandardPaths::writableLocation(QStandardPaths::CacheLocation);
      if (path.isEmpty()) path = QStandardPaths::writableLocation(QStandardPaths::GenericCacheLocation);
      break;
    case nve::hybrid::StandardPathKind::Config:
      path = QStandardPaths::writableLocation(QStandardPaths::AppConfigLocation);
      if (path.isEmpty()) path = QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation);
      break;
    case nve::hybrid::StandardPathKind::Temp:
      path = QStandardPaths::writableLocation(QStandardPaths::TempLocation);
      break;
    case nve::hybrid::StandardPathKind::Documents:
      path = QStandardPaths::writableLocation(QStandardPaths::DocumentsLocation);
      break;
    case nve::hybrid::StandardPathKind::Downloads:
      path = QStandardPaths::writableLocation(QStandardPaths::DownloadLocation);
      break;
  }
  if (path.isEmpty()) {
    throw nve::host::DirectError(NVE_MOD_IO_ERROR, "QStandardPaths returned empty location");
  }
  return qstring_to_utf8(QDir::toNativeSeparators(path));
}

void QtFilesystemHost::pickFiles(
    NveSurfaceToken /*surface*/,
    uint64_t request_id,
    const nve::hybrid::FilePickerOptions& opts,
    std::function<void(int32_t, std::vector<std::string>)> on_done) {
  auto* dialog = new QFileDialog(state_->parent.data());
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

  auto entry = std::make_shared<State::PendingDialog>();
  entry->dialog = dialog;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->pending[request_id] = entry;
  }

  const auto state = state_;
  QObject::connect(
      dialog, &QFileDialog::finished, dialog,
      [state, entry, request_id, dialog, cb = std::move(on_done)](int result) mutable {
        {
          std::lock_guard<std::mutex> lock(state->mu);
          state->pending.erase(request_id);
        }
        dialog->deleteLater();
        if (entry->completed.exchange(true, std::memory_order_acq_rel)) return;
        if (entry->cancelled.load(std::memory_order_acquire)) {
          cb(NVE_MOD_CANCELLED, {});
          return;
        }
        if (result != QDialog::Accepted) {
          cb(NVE_MOD_OK, {});
          return;
        }
        const QStringList selected = dialog->selectedFiles();
        std::vector<std::string> out;
        out.reserve(static_cast<size_t>(selected.size()));
        for (const QString& f : selected) {
          out.push_back(qstring_to_utf8(f));
        }
        cb(NVE_MOD_OK, std::move(out));
      });

  dialog->open();
}

void QtFilesystemHost::saveFile(
    NveSurfaceToken /*surface*/,
    uint64_t request_id,
    const nve::hybrid::SaveFileOptions& opts,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  auto* dialog = new QFileDialog(state_->parent.data());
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

  auto entry = std::make_shared<State::PendingDialog>();
  entry->dialog = dialog;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->pending[request_id] = entry;
  }

  const auto state = state_;
  QObject::connect(
      dialog, &QFileDialog::finished, dialog,
      [state, entry, request_id, dialog, cb = std::move(on_done)](int result) mutable {
        {
          std::lock_guard<std::mutex> lock(state->mu);
          state->pending.erase(request_id);
        }
        dialog->deleteLater();
        if (entry->completed.exchange(true, std::memory_order_acq_rel)) return;
        if (entry->cancelled.load(std::memory_order_acquire)) {
          cb(NVE_MOD_CANCELLED, std::nullopt);
          return;
        }
        if (result != QDialog::Accepted) {
          cb(NVE_MOD_OK, std::nullopt);
          return;
        }
        const QStringList selected = dialog->selectedFiles();
        if (selected.isEmpty()) {
          cb(NVE_MOD_OK, std::nullopt);
          return;
        }
        cb(NVE_MOD_OK, qstring_to_utf8(selected.first()));
      });

  dialog->open();
}

void QtFilesystemHost::cancel(NveSurfaceToken /*surface*/, uint64_t request_id) {
  std::shared_ptr<State::PendingDialog> entry;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    const auto it = state_->pending.find(request_id);
    if (it != state_->pending.end()) {
      entry = it->second;
      state_->pending.erase(it);
    }
  }
  if (entry != nullptr) {
    entry->cancelled.store(true, std::memory_order_release);
    if (entry->dialog != nullptr) {
      entry->dialog->reject();
    }
  }
}

}  // namespace nve::filesystem_qt
