#include "NveFilesystemLinux.hpp"
#include "nve_filesystem_linux_core.h"

#include <nve/filesystem/filesystem_helpers.hpp>

#include <utility>

namespace nve::filesystem_linux {

namespace {

struct LinuxCancelHolder {
  NveFsLinuxCancel* handle = nve_fs_linux_cancel_create();
  ~LinuxCancelHolder() { nve_fs_linux_cancel_destroy(handle); }
  LinuxCancelHolder() = default;
  LinuxCancelHolder(const LinuxCancelHolder&) = delete;
  LinuxCancelHolder& operator=(const LinuxCancelHolder&) = delete;
  void trigger() noexcept { nve_fs_linux_cancel_trigger(handle); }
};

}  // namespace

struct LinuxFilesystemHost::State {
  std::shared_ptr<nve::filesystem_cxx::AsyncDialogPool<LinuxCancelHolder>> pool =
      std::make_shared<nve::filesystem_cxx::AsyncDialogPool<LinuxCancelHolder>>();
};

LinuxFilesystemHost::LinuxFilesystemHost() : state_(std::make_shared<State>()) {}

LinuxFilesystemHost::~LinuxFilesystemHost() { state_->pool->shutdown(); }

std::string LinuxFilesystemHost::standardPath(
    NveSurfaceToken /*surface*/, nve::hybrid::StandardPathKind kind) {
  std::string out;
  const int32_t st = nve_fs_linux_standard_path(
      static_cast<uint8_t>(kind), &nve::filesystem_cxx::collect_utf8_string, &out);
  if (st != NVE_FS_LINUX_OK || out.empty()) {
    throw nve::host::DirectError(
        st != NVE_FS_LINUX_OK ? st : NVE_MOD_IO_ERROR, "Linux XDG standard path unavailable");
  }
  return out;
}

void LinuxFilesystemHost::pickFiles(
    NveSurfaceToken /*surface*/,
    uint64_t request_id,
    const nve::hybrid::FilePickerOptions& opts,
    std::function<void(int32_t, std::vector<std::string>)> on_done) {
  state_->pool->spawn(
      request_id,
      [opts, cb = on_done](LinuxCancelHolder& cancel, auto finish) mutable {
        nve::filesystem_cxx::PackedCFilters<NveFsLinuxFilter> pf(opts.filters);
        const NveFsLinuxPickOpts c_opts{
            .title = opts.title ? opts.title->data() : nullptr,
            .title_len = opts.title ? opts.title->size() : 0u,
            .initial_dir = opts.initialDir ? opts.initialDir->data() : nullptr,
            .initial_dir_len = opts.initialDir ? opts.initialDir->size() : 0u,
            .filters = pf.filters.empty() ? nullptr : pf.filters.data(),
            .filter_count = pf.filters.size(),
            .allow_multiple = static_cast<uint8_t>(opts.allowMultiple ? 1u : 0u),
            .pick_directories = static_cast<uint8_t>(opts.pickDirectories ? 1u : 0u),
            .parent_window = nullptr,
            .parent_window_len = 0u,
        };
        nve::filesystem_cxx::PickResultCollect collected;
        (void)nve_fs_linux_pick_files(
            &c_opts, cancel.handle, &nve::filesystem_cxx::collect_pick_result, &collected);
        finish();
        cb(collected.status, std::move(collected.paths));
      },
      [&](int32_t st) { on_done(st, {}); });
}

void LinuxFilesystemHost::saveFile(
    NveSurfaceToken /*surface*/,
    uint64_t request_id,
    const nve::hybrid::SaveFileOptions& opts,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  state_->pool->spawn(
      request_id,
      [opts, cb = on_done](LinuxCancelHolder& cancel, auto finish) mutable {
        nve::filesystem_cxx::PackedCFilters<NveFsLinuxFilter> pf(opts.filters);
        const NveFsLinuxSaveOpts c_opts{
            .title = opts.title ? opts.title->data() : nullptr,
            .title_len = opts.title ? opts.title->size() : 0u,
            .default_name = opts.defaultName ? opts.defaultName->data() : nullptr,
            .default_name_len = opts.defaultName ? opts.defaultName->size() : 0u,
            .initial_dir = opts.initialDir ? opts.initialDir->data() : nullptr,
            .initial_dir_len = opts.initialDir ? opts.initialDir->size() : 0u,
            .filters = pf.filters.empty() ? nullptr : pf.filters.data(),
            .filter_count = pf.filters.size(),
            .parent_window = nullptr,
            .parent_window_len = 0u,
        };
        nve::filesystem_cxx::SaveResultCollect collected;
        (void)nve_fs_linux_save_file(
            &c_opts, cancel.handle, &nve::filesystem_cxx::collect_save_result, &collected);
        finish();
        cb(collected.status, std::move(collected.path));
      },
      [&](int32_t st) { on_done(st, std::nullopt); });
}

void LinuxFilesystemHost::cancel(NveSurfaceToken /*surface*/, uint64_t request_id) {
  state_->pool->cancel(request_id);
}

}  // namespace nve::filesystem_linux
