#import "NativeViewFilesystemApple.h"
#include "nv_filesystem_apple_core.h"

#include <nv/filesystem/filesystem_helpers.hpp>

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

AppleFilesystemHost::AppleFilesystemHost() : core_(nv_fs_apple_host_create()) {}

AppleFilesystemHost::~AppleFilesystemHost() {
  nv_fs_apple_host_destroy(core_);
  core_ = nullptr;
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
  nv_fs_apple_pick_files_async(core_, request_id, &c_opts, &on_pick_done, box);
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
  nv_fs_apple_save_file_async(core_, request_id, &c_opts, &on_save_done, box);
}

void AppleFilesystemHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  nv_fs_apple_cancel(core_, request_id);
}

}  // namespace nv::filesystem::apple
