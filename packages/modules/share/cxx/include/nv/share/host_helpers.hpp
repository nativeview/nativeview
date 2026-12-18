#pragma once

#include <nv/host/cancel_tracker.hpp>
#include <nv/share/ShareHybridSpec.generated.hpp>
#include <nv/share/nv_share_policy.generated.h>
#include <nv/share/validation.h>

#include <array>
#include <atomic>
#include <cstddef>
#include <cstdint>
#include <deque>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <unordered_map>
#include <unordered_set>
#include <utility>
#include <vector>

namespace nv::share_detail {

/// Zero-allocation stack-backed view of `SharePayload::filePaths`.
struct FileSlicePack {
  std::array<const uint8_t*, NV_MAX_SHARE_FILE_PATHS> ptrs{};
  std::array<size_t, NV_MAX_SHARE_FILE_PATHS> lens{};
  size_t count = 0u;

  static FileSlicePack pack(const std::vector<std::string>& paths) {
    if (paths.size() > NV_MAX_SHARE_FILE_PATHS) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "too many share file paths");
    }
    FileSlicePack out{};
    out.count = paths.size();
    for (size_t i = 0u; i < out.count; ++i) {
      if (!nv_share_validate_file_path(host::bytes_or_null(paths[i]), paths[i].size())) {
        throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid share file path");
      }
      out.ptrs[i] = host::bytes_or_null(paths[i]);
      out.lens[i] = paths[i].size();
    }
    return out;
  }
};

/// Validates a C++ `nv::hybrid::SharePayload` and returns its stack-backed file slice pack.
[[nodiscard]] inline FileSlicePack validate_payload_or_throw(
    const nv::hybrid::SharePayload& payload) {
  auto files = FileSlicePack::pack(payload.filePaths);
  const std::string_view title_sv =
      payload.title.has_value() ? std::string_view(*payload.title) : std::string_view{};
  const std::string_view text_sv =
      payload.text.has_value() ? std::string_view(*payload.text) : std::string_view{};
  const std::string_view url_sv =
      payload.url.has_value() ? std::string_view(*payload.url) : std::string_view{};
  const std::string_view subject_sv =
      payload.subject.has_value() ? std::string_view(*payload.subject) : std::string_view{};

  const int ok = nv_share_validate_raw_payload(
      host::bytes_or_null(title_sv), title_sv.size(),
      host::bytes_or_null(text_sv), text_sv.size(),
      host::bytes_or_null(url_sv), url_sv.size(), payload.url.has_value() ? 1 : 0,
      host::bytes_or_null(subject_sv), subject_sv.size(),
      files.count > 0u ? files.ptrs.data() : nullptr,
      files.count > 0u ? files.lens.data() : nullptr,
      files.count);
  if (!ok) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid share payload");
  }
  return files;
}

}  // namespace nv::share_detail
