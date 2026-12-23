#include <nv/filesystem/linux/host.hpp>
#include <nv/filesystem/linux/core.h>

#include <nv/filesystem/helpers.hpp>

#include <utility>

namespace nv::filesystem_linux {

namespace {

struct LinuxCancelHolder {
  NvFsLinuxCancel* handle = nv_fs_linux_cancel_create();
  ~LinuxCancelHolder() { nv_fs_linux_cancel_destroy(handle); }
  LinuxCancelHolder() = default;
  LinuxCancelHolder(const LinuxCancelHolder&) = delete;
  LinuxCancelHolder& operator=(const LinuxCancelHolder&) = delete;
  void trigger() noexcept { nv_fs_linux_cancel_trigger(handle); }
};

}  // namespace

struct LinuxFilesystemHost::State {
  std::shared_ptr<nv::filesystem_cxx::AsyncDialogPool<LinuxCancelHolder>> pool =
      std::make_shared<nv::filesystem_cxx::AsyncDialogPool<LinuxCancelHolder>>();
};

LinuxFilesystemHost::LinuxFilesystemHost() : state_(std::make_shared<State>()) {}

LinuxFilesystemHost::~LinuxFilesystemHost() { state_->pool->shutdown(); }

nv::hybrid::FilesystemCapabilities LinuxFilesystemHost::capabilities(NvSurfaceToken /*surface*/) {
#ifdef NV_FILESYSTEM_LINUX_HAS_GIO
  constexpr bool kHasPortal = true;
#else
  constexpr bool kHasPortal = false;
#endif
  return nv::filesystem_cxx::make_desktop_capabilities(kHasPortal, kHasPortal, kHasPortal);
}

std::string LinuxFilesystemHost::standardPath(
    NvSurfaceToken /*surface*/, nv::hybrid::StandardPathKind kind) {
  std::string out;
  const int32_t st = nv_fs_linux_standard_path(
      static_cast<uint8_t>(kind), &nv::filesystem_cxx::collect_utf8_string, &out);
  if (st != NV_FS_LINUX_OK || out.empty()) {
    throw nv::host::DirectError(
        st != NV_FS_LINUX_OK ? st : NV_MOD_IO_ERROR, "Linux XDG standard path unavailable");
  }
  return out;
}

void LinuxFilesystemHost::pickFiles(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    const nv::hybrid::FilePickerOptions& opts,
    std::function<void(int32_t, std::vector<std::string>)> on_done) {
  state_->pool->spawn(
      request_id,
      [opts, cb = on_done](LinuxCancelHolder& cancel, auto finish) mutable {
        nv::filesystem_cxx::PackedCFilters<NvFsLinuxFilter> pf(opts.filters);
        const NvFsLinuxPickOpts c_opts{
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
        nv::filesystem_cxx::PickResultCollect collected;
        (void)nv_fs_linux_pick_files(
            &c_opts, cancel.handle, &nv::filesystem_cxx::collect_pick_result, &collected);
        finish();
        cb(collected.status, std::move(collected.paths));
      },
      [&](int32_t st) { on_done(st, {}); });
}

void LinuxFilesystemHost::saveFile(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    const nv::hybrid::SaveFileOptions& opts,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  state_->pool->spawn(
      request_id,
      [opts, cb = on_done](LinuxCancelHolder& cancel, auto finish) mutable {
        nv::filesystem_cxx::PackedCFilters<NvFsLinuxFilter> pf(opts.filters);
        const NvFsLinuxSaveOpts c_opts{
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
        nv::filesystem_cxx::SaveResultCollect collected;
        (void)nv_fs_linux_save_file(
            &c_opts, cancel.handle, &nv::filesystem_cxx::collect_save_result, &collected);
        finish();
        cb(collected.status, std::move(collected.path));
      },
      [&](int32_t st) { on_done(st, std::nullopt); });
}

void LinuxFilesystemHost::readFile(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    std::function<void(int32_t, std::vector<uint8_t>)> on_done) {
  nv::filesystem_cxx::dispatch_local_read_file(uri, on_done);
}

void LinuxFilesystemHost::writeFile(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    std::span<const uint8_t> data,
    std::function<void(int32_t)> on_done) {
  nv::filesystem_cxx::dispatch_local_write_file(uri, data, on_done);
}

void LinuxFilesystemHost::deleteFile(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    std::function<void(int32_t)> on_done) {
  nv::filesystem_cxx::dispatch_local_delete_file(uri, on_done);
}

void LinuxFilesystemHost::persistGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    nv::hybrid::AccessMode mode,
    std::function<void(int32_t, std::string)> on_done) {
  nv::filesystem_cxx::dispatch_local_persist_grant(uri, mode, on_done);
}

void LinuxFilesystemHost::resolveGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view token,
    std::function<void(int32_t, std::string)> on_done) {
  nv::filesystem_cxx::dispatch_local_resolve_grant(token, on_done);
}

void LinuxFilesystemHost::checkGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    nv::hybrid::AccessMode mode,
    std::function<void(int32_t, nv::hybrid::GrantState)> on_done) {
  nv::filesystem_cxx::dispatch_local_check_grant(uri, mode, on_done);
}

void LinuxFilesystemHost::requestGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    nv::hybrid::AccessMode mode,
    std::function<void(int32_t, nv::hybrid::GrantState)> on_done) {
  nv::filesystem_cxx::dispatch_local_check_grant(uri, mode, on_done);
}

void LinuxFilesystemHost::releaseGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view token,
    std::function<void(int32_t)> on_done) {
  nv::filesystem_cxx::dispatch_local_release_grant(token, on_done);
}

void LinuxFilesystemHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  state_->pool->cancel(request_id);
}

namespace {
struct FilesystemLinuxAutoRegister {
  FilesystemLinuxAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::FilesystemProvider>(
        nv::hybrid::FilesystemClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::FilesystemProvider> {
          return std::make_shared<LinuxFilesystemHost>();
        });
  }
};
const FilesystemLinuxAutoRegister g_filesystem_linux_autoregister{};
}  // namespace

}  // namespace nv::filesystem_linux

extern "C" void nv_filesystem_linux_autoregister_anchor() noexcept {}
