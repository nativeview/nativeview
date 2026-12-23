#include <nv/filesystem/windows/host.hpp>
#include "core.h"

#include <nv/filesystem/helpers.hpp>

#include <utility>

namespace nv::filesystem_win {

namespace {

struct WinCancelHolder {
  NvFsWinCancelToken token{};
  WinCancelHolder() { nv_fs_win_cancel_token_init(&token); }
  void trigger() noexcept { nv_fs_win_cancel_request(&token); }
};

}  // namespace

struct WinFilesystemHost::State {
  std::shared_ptr<nv::filesystem_cxx::AsyncDialogPool<WinCancelHolder>> pool =
      std::make_shared<nv::filesystem_cxx::AsyncDialogPool<WinCancelHolder>>();
};

WinFilesystemHost::WinFilesystemHost(void* owner_hwnd)
    : owner_hwnd_(owner_hwnd), state_(std::make_shared<State>()) {}

WinFilesystemHost::~WinFilesystemHost() { state_->pool->shutdown(); }

nv::hybrid::FilesystemCapabilities WinFilesystemHost::capabilities(NvSurfaceToken /*surface*/) {
  return nv::filesystem_cxx::make_desktop_capabilities();
}

std::string WinFilesystemHost::standardPath(
    NvSurfaceToken /*surface*/, nv::hybrid::StandardPathKind kind) {
  std::string out;
  const int32_t st = nv_fs_win_standard_path(
      static_cast<uint8_t>(kind), &nv::filesystem_cxx::collect_utf8_string, &out);
  if (st != NV_FS_WIN_OK || out.empty()) {
    throw nv::host::DirectError(
        st != NV_FS_WIN_OK ? st : NV_MOD_IO_ERROR, "Win32 standard path failed");
  }
  return out;
}

void WinFilesystemHost::pickFiles(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    const nv::hybrid::FilePickerOptions& opts,
    std::function<void(int32_t, std::vector<std::string>)> on_done) {
  void* owner = owner_hwnd_.load(std::memory_order_acquire);
  state_->pool->spawn(
      request_id,
      [owner, opts, cb = on_done](WinCancelHolder& cancel, auto finish) mutable {
        nv::filesystem_cxx::PackedCFilters<NvFsWinFilter> pf(opts.filters);
        const NvFsWinPickOpts c_opts{
            .title = opts.title ? opts.title->data() : nullptr,
            .title_len = opts.title ? opts.title->size() : 0u,
            .initial_dir = opts.initialDir ? opts.initialDir->data() : nullptr,
            .initial_dir_len = opts.initialDir ? opts.initialDir->size() : 0u,
            .filters = pf.filters.empty() ? nullptr : pf.filters.data(),
            .filter_count = pf.filters.size(),
            .allow_multiple = static_cast<uint8_t>(opts.allowMultiple ? 1u : 0u),
            .pick_directories = static_cast<uint8_t>(opts.pickDirectories ? 1u : 0u),
            .owner_hwnd = owner,
        };
        nv::filesystem_cxx::PickResultCollect collected;
        (void)nv_fs_win_pick_files(
            &c_opts, &cancel.token, &nv::filesystem_cxx::collect_pick_result, &collected);
        finish();
        cb(collected.status, std::move(collected.paths));
      },
      [&](int32_t st) { on_done(st, {}); });
}

void WinFilesystemHost::saveFile(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    const nv::hybrid::SaveFileOptions& opts,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  void* owner = owner_hwnd_.load(std::memory_order_acquire);
  state_->pool->spawn(
      request_id,
      [owner, opts, cb = on_done](WinCancelHolder& cancel, auto finish) mutable {
        nv::filesystem_cxx::PackedCFilters<NvFsWinFilter> pf(opts.filters);
        const NvFsWinSaveOpts c_opts{
            .title = opts.title ? opts.title->data() : nullptr,
            .title_len = opts.title ? opts.title->size() : 0u,
            .default_name = opts.defaultName ? opts.defaultName->data() : nullptr,
            .default_name_len = opts.defaultName ? opts.defaultName->size() : 0u,
            .initial_dir = opts.initialDir ? opts.initialDir->data() : nullptr,
            .initial_dir_len = opts.initialDir ? opts.initialDir->size() : 0u,
            .filters = pf.filters.empty() ? nullptr : pf.filters.data(),
            .filter_count = pf.filters.size(),
            .owner_hwnd = owner,
        };
        nv::filesystem_cxx::SaveResultCollect collected;
        (void)nv_fs_win_save_file(
            &c_opts, &cancel.token, &nv::filesystem_cxx::collect_save_result, &collected);
        finish();
        cb(collected.status, std::move(collected.path));
      },
      [&](int32_t st) { on_done(st, std::nullopt); });
}

void WinFilesystemHost::readFile(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    std::function<void(int32_t, std::vector<uint8_t>)> on_done) {
  nv::filesystem_cxx::dispatch_local_read_file(uri, on_done);
}

void WinFilesystemHost::writeFile(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    std::span<const uint8_t> data,
    std::function<void(int32_t)> on_done) {
  nv::filesystem_cxx::dispatch_local_write_file(uri, data, on_done);
}

void WinFilesystemHost::deleteFile(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    std::function<void(int32_t)> on_done) {
  nv::filesystem_cxx::dispatch_local_delete_file(uri, on_done);
}

void WinFilesystemHost::persistGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    nv::hybrid::AccessMode mode,
    std::function<void(int32_t, std::string)> on_done) {
  nv::filesystem_cxx::dispatch_local_persist_grant(uri, mode, on_done);
}

void WinFilesystemHost::resolveGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view token,
    std::function<void(int32_t, std::string)> on_done) {
  nv::filesystem_cxx::dispatch_local_resolve_grant(token, on_done);
}

void WinFilesystemHost::checkGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    nv::hybrid::AccessMode mode,
    std::function<void(int32_t, nv::hybrid::GrantState)> on_done) {
  nv::filesystem_cxx::dispatch_local_check_grant(uri, mode, on_done);
}

void WinFilesystemHost::requestGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    nv::hybrid::AccessMode mode,
    std::function<void(int32_t, nv::hybrid::GrantState)> on_done) {
  nv::filesystem_cxx::dispatch_local_check_grant(uri, mode, on_done);
}

void WinFilesystemHost::releaseGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view token,
    std::function<void(int32_t)> on_done) {
  nv::filesystem_cxx::dispatch_local_release_grant(token, on_done);
}

void WinFilesystemHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  state_->pool->cancel(request_id);
}

namespace {
struct FilesystemWinAutoRegister {
  FilesystemWinAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::FilesystemProvider>(
        nv::hybrid::FilesystemClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::FilesystemProvider> {
          return std::make_shared<WinFilesystemHost>();
        });
  }
};
const FilesystemWinAutoRegister g_filesystem_win_autoregister{};
}  // namespace

}  // namespace nv::filesystem_win

extern "C" void nv_filesystem_win_autoregister_anchor() noexcept {}
