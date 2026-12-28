#pragma once

#include <nv/host/cancel_tracker.hpp>
#include <nv/share/ShareHybridSpec.generated.hpp>
#include <nv/share/attachment.h>
#include <nv/share/nv_share_policy.generated.h>

#include <array>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <string>
#include <string_view>
#include <vector>

namespace nv::share_detail {

struct StagedFile {
  std::string path;
  bool keep = false;
#if defined(__APPLE__) || defined(__linux__)
  char* raw = nullptr;
  ~StagedFile() { if (raw) { if (keep) free(raw); else nv_share_unstage(raw); } }
#endif
};

struct FileSlicePack {
  std::array<const uint8_t*, NV_MAX_SHARE_FILE_PATHS> ptrs{};
  std::array<size_t, NV_MAX_SHARE_FILE_PATHS> lens{};
  size_t count = 0u;
  std::shared_ptr<StagedFile> staged;

  static FileSlicePack pack(const std::vector<std::string>& paths) {
    if (paths.size() > NV_MAX_SHARE_FILE_PATHS) throw nv::host::DirectError(NV_MOD_INVALID_ARG, "too many share file paths");
    FileSlicePack out{};
    out.count = paths.size();
    for (size_t i = 0u; i < out.count; ++i) {
      if (!nv_share_validate_file_path(host::bytes_or_null(paths[i]), paths[i].size()))
        throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid share file path");
      out.ptrs[i] = host::bytes_or_null(paths[i]);
      out.lens[i] = paths[i].size();
    }
    return out;
  }
};

inline std::string_view opt_sv(const std::optional<std::string>& opt) noexcept {
  return opt.has_value() ? std::string_view(*opt) : std::string_view{};
}

/// Validates every field of `payload` before staging any attachment to disk.
[[nodiscard]] inline FileSlicePack validate_payload_or_throw(
    const nv::hybrid::SharePayload& payload, const char* stage_base = nullptr) {
  auto files = FileSlicePack::pack(payload.filePaths);
  if (payload.attachment) {
    const auto& file = *payload.attachment;
    if (files.count == NV_MAX_SHARE_FILE_PATHS ||
        !nv_share_valid_attachment(host::bytes_or_null(file.name), file.name.size(),
                                   host::bytes_or_null(file.mimeType), file.mimeType.size()))
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid share attachment");
    files.ptrs[files.count] = host::bytes_or_null(file.name);
    files.lens[files.count++] = file.name.size();
  }
  const auto title = opt_sv(payload.title), text = opt_sv(payload.text);
  const auto url = opt_sv(payload.url), subject = opt_sv(payload.subject);
  if (!nv_share_validate_raw_payload(
          host::bytes_or_null(title), title.size(), host::bytes_or_null(text), text.size(),
          host::bytes_or_null(url), url.size(), payload.url.has_value() ? 1 : 0,
          host::bytes_or_null(subject), subject.size(),
          files.count ? files.ptrs.data() : nullptr, files.count ? files.lens.data() : nullptr, files.count))
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid share payload");
#if defined(__APPLE__) || defined(__linux__)
  if (payload.attachment) {
    const auto& file = *payload.attachment;
    auto sf = std::make_shared<StagedFile>();
    sf->raw = stage_base
        ? nv_share_stage_in(stage_base, host::bytes_or_null(file.name), file.name.size(),
                            host::bytes_or_null(file.mimeType), file.mimeType.size(),
                            file.data.data(), file.data.size())
        : nv_share_stage(host::bytes_or_null(file.name), file.name.size(),
                         host::bytes_or_null(file.mimeType), file.mimeType.size(),
                         file.data.data(), file.data.size());
    if (!sf->raw) throw nv::host::DirectError(NV_MOD_IO_ERROR, "could not stage share attachment");
    sf->path = sf->raw;
    files.staged = std::move(sf);
    files.ptrs[files.count - 1u] = host::bytes_or_null(files.staged->path);
    files.lens[files.count - 1u] = files.staged->path.size();
  }
#else
  (void)stage_base;
#endif
  return files;
}

}  // namespace nv::share_detail
