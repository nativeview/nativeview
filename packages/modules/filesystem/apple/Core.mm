#import <nv/filesystem/apple/host.h>
#include "nv/filesystem/apple/core.h"

#include <nv/filesystem/helpers.hpp>

#include <memory>
#include <string>
#include <utility>
#include <vector>

namespace nv::filesystem::apple {

namespace {

struct PickDoneBox {
  std::function<void(int32_t, std::vector<std::string>)> cb;
};

struct SaveDoneBox {
  std::function<void(int32_t, std::optional<std::string>)> cb;
};

void on_pick_done(
    void* ctx, int32_t status, const uint8_t* const* paths, const size_t* lens, size_t count) {
  std::unique_ptr<PickDoneBox> box(static_cast<PickDoneBox*>(ctx));
  if (!box || !box->cb) return;
  std::vector<std::string> out;
  out.reserve(count);
  for (size_t i = 0u; i < count; ++i) {
    if (paths[i] != nullptr && lens[i] > 0u) {
      out.emplace_back(reinterpret_cast<const char*>(paths[i]), lens[i]);
    }
  }
  box->cb(status, std::move(out));
}

void on_save_done(
    void* ctx, int32_t status, const uint8_t* path, size_t len, uint8_t has_path) {
  std::unique_ptr<SaveDoneBox> box(static_cast<SaveDoneBox*>(ctx));
  if (!box || !box->cb) return;
  std::optional<std::string> out;
  if (has_path != 0u && path != nullptr && len > 0u) {
    out.emplace(reinterpret_cast<const char*>(path), len);
  }
  box->cb(status, std::move(out));
}

}  // namespace

AppleFilesystemHost::AppleFilesystemHost() = default;

AppleFilesystemHost::~AppleFilesystemHost() {
  if (NvFsAppleHost* core = core_.exchange(nullptr, std::memory_order_acq_rel); core != nullptr) {
    nv_fs_apple_host_destroy(core);
  }
}

NvFsAppleHost* AppleFilesystemHost::ensure_core() noexcept {
  if (NvFsAppleHost* existing = core_.load(std::memory_order_acquire); existing != nullptr) {
    return existing;
  }
  std::lock_guard<std::mutex> lock(core_mu_);
  if (NvFsAppleHost* existing = core_.load(std::memory_order_relaxed); existing != nullptr) {
    return existing;
  }
  NvFsAppleHost* created = nv_fs_apple_host_create();
  core_.store(created, std::memory_order_release);
  return created;
}

nv::hybrid::FilesystemCapabilities AppleFilesystemHost::capabilities(NvSurfaceToken /*surface*/) {
  NvFsAppleCapabilities raw{};
  nv_fs_apple_capabilities(&raw);
  nv::hybrid::FilesystemCapabilities out{};
  out.supportsAppStorage = raw.supports_app_storage != 0u;
  out.supportsUserDirs = raw.supports_user_dirs != 0u;
  out.supportsPickFiles = raw.supports_pick_files != 0u;
  out.supportsPickDirectories = raw.supports_pick_directories != 0u;
  out.supportsSaveInPlace = raw.supports_save_in_place != 0u;
  out.supportsFileIo = raw.supports_file_io != 0u;
  out.supportsPersistableGrants = raw.supports_persistable_grants != 0u;
  out.supportsRawPaths = raw.supports_raw_paths != 0u;
  return out;
}

std::string AppleFilesystemHost::standardPath(
    NvSurfaceToken /*surface*/, nv::hybrid::StandardPathKind kind) {
  std::string out;
  const int32_t st = nv_fs_apple_standard_path(
      static_cast<uint8_t>(kind), &nv::filesystem_cxx::collect_utf8_string, &out);
  if (st != NV_FS_APPLE_OK || out.empty()) {
    throw nv::host::DirectError(
        st != NV_FS_APPLE_OK ? st : NV_MOD_IO_ERROR, "Apple standardPath failed");
  }
  return out;
}

void AppleFilesystemHost::pickFiles(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    const nv::hybrid::FilePickerOptions& opts,
    std::function<void(int32_t, std::vector<std::string>)> on_done) {
  nv::filesystem_cxx::PackedCFilters<NvFsAppleFilter> pf(opts.filters);
  const NvFsApplePickOpts c_opts{
      .title = opts.title ? opts.title->data() : nullptr,
      .title_len = opts.title ? opts.title->size() : 0u,
      .initial_dir = opts.initialDir ? opts.initialDir->data() : nullptr,
      .initial_dir_len = opts.initialDir ? opts.initialDir->size() : 0u,
      .filters = pf.filters.empty() ? nullptr : pf.filters.data(),
      .filter_count = pf.filters.size(),
      .allow_multiple = static_cast<uint8_t>(opts.allowMultiple ? 1u : 0u),
      .pick_directories = static_cast<uint8_t>(opts.pickDirectories ? 1u : 0u),
      .parent_handle = parent_handle_.load(std::memory_order_acquire),
  };
  auto* box = new PickDoneBox{std::move(on_done)};
  nv_fs_apple_pick_files_async(ensure_core(), request_id, &c_opts, &on_pick_done, box);
}

void AppleFilesystemHost::saveFile(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    const nv::hybrid::SaveFileOptions& opts,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  nv::filesystem_cxx::PackedCFilters<NvFsAppleFilter> pf(opts.filters);
  const NvFsAppleSaveOpts c_opts{
      .title = opts.title ? opts.title->data() : nullptr,
      .title_len = opts.title ? opts.title->size() : 0u,
      .default_name = opts.defaultName ? opts.defaultName->data() : nullptr,
      .default_name_len = opts.defaultName ? opts.defaultName->size() : 0u,
      .initial_dir = opts.initialDir ? opts.initialDir->data() : nullptr,
      .initial_dir_len = opts.initialDir ? opts.initialDir->size() : 0u,
      .filters = pf.filters.empty() ? nullptr : pf.filters.data(),
      .filter_count = pf.filters.size(),
      .parent_handle = parent_handle_.load(std::memory_order_acquire),
  };
  auto* box = new SaveDoneBox{std::move(on_done)};
  nv_fs_apple_save_file_async(ensure_core(), request_id, &c_opts, &on_save_done, box);
}

void AppleFilesystemHost::readFile(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    std::function<void(int32_t, std::vector<uint8_t>)> on_done) {
  std::vector<uint8_t> out;
  auto collect = [](void* ctx, const uint8_t* ptr, size_t len) {
    if (ptr != nullptr && len > 0u) {
      static_cast<std::vector<uint8_t>*>(ctx)->assign(ptr, ptr + len);
    }
  };
  const int32_t st = nv_fs_apple_read_file(uri.data(), uri.size(), collect, &out);
  on_done(st, std::move(out));
}

void AppleFilesystemHost::writeFile(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    std::span<const uint8_t> data,
    std::function<void(int32_t)> on_done) {
  const int32_t st = nv_fs_apple_write_file(uri.data(), uri.size(), data.data(), data.size());
  on_done(st);
}

void AppleFilesystemHost::deleteFile(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    std::function<void(int32_t)> on_done) {
  const int32_t st = nv_fs_apple_delete_file(uri.data(), uri.size());
  on_done(st);
}

void AppleFilesystemHost::persistGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    nv::hybrid::AccessMode mode,
    std::function<void(int32_t, std::string)> on_done) {
  std::string token;
  const int32_t st = nv_fs_apple_persist_grant(
      ensure_core(),
      uri.data(),
      uri.size(),
      static_cast<uint8_t>(mode),
      &nv::filesystem_cxx::collect_utf8_string,
      &token);
  on_done(st, std::move(token));
}

void AppleFilesystemHost::resolveGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view token,
    std::function<void(int32_t, std::string)> on_done) {
  std::string resolved;
  const int32_t st = nv_fs_apple_resolve_grant(
      ensure_core(),
      token.data(),
      token.size(),
      &nv::filesystem_cxx::collect_utf8_string,
      &resolved);
  on_done(st, std::move(resolved));
}

void AppleFilesystemHost::checkGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    nv::hybrid::AccessMode mode,
    std::function<void(int32_t, nv::hybrid::GrantState)> on_done) {
  uint8_t state = NV_FS_APPLE_GRANT_DENIED;
  const int32_t st =
      nv_fs_apple_check_grant(uri.data(), uri.size(), static_cast<uint8_t>(mode), &state);
  on_done(st, static_cast<nv::hybrid::GrantState>(state));
}

void AppleFilesystemHost::requestGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    nv::hybrid::AccessMode mode,
    std::function<void(int32_t, nv::hybrid::GrantState)> on_done) {
  uint8_t state = NV_FS_APPLE_GRANT_DENIED;
  const int32_t st =
      nv_fs_apple_request_grant(uri.data(), uri.size(), static_cast<uint8_t>(mode), &state);
  on_done(st, static_cast<nv::hybrid::GrantState>(state));
}

void AppleFilesystemHost::releaseGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view token,
    std::function<void(int32_t)> on_done) {
  const int32_t st = nv_fs_apple_release_grant(ensure_core(), token.data(), token.size());
  on_done(st);
}

void AppleFilesystemHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  if (NvFsAppleHost* core = core_.load(std::memory_order_acquire); core != nullptr) {
    nv_fs_apple_cancel(core, request_id);
  }
}

namespace {
struct FilesystemAppleAutoRegister {
  FilesystemAppleAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::FilesystemProvider>(
        nv::hybrid::FilesystemClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::FilesystemProvider> {
          return std::make_shared<AppleFilesystemHost>();
        });
  }
};
const FilesystemAppleAutoRegister g_filesystem_apple_autoregister{};
}  // namespace

}  // namespace nv::filesystem::apple

extern "C" void nv_filesystem_apple_autoregister_anchor() noexcept {}
