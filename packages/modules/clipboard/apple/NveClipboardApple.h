#pragma once

#include <nve/clipboard/ClipboardHybridSpec.generated.hpp>
#include <nve/clipboard/clipboard_host_helpers.hpp>

#include <cstdint>
#include <optional>
#include <string>

namespace nve::clipboard::apple {

/// Apple (macOS `NSPasteboard` / iOS & visionOS `UIPasteboard`) Direct-FFI Clipboard host leaf,
/// delegating all pasteboard operations to the canonical `nve_clipboard_apple_core` C/ObjC core.
class AppleClipboardHost final : public nve::hybrid::HybridClipboardHost {
 public:
  /// When `pasteboard_name` is set, uses a named pasteboard (for isolated tests) instead of the
  /// system general pasteboard; on macOS, releases the named pasteboard globally on destruction.
  explicit AppleClipboardHost(std::optional<std::string> pasteboard_name = std::nullopt);
  ~AppleClipboardHost() override;

  AppleClipboardHost(const AppleClipboardHost&) = delete;
  AppleClipboardHost& operator=(const AppleClipboardHost&) = delete;

  std::optional<std::string> readText(NveSurfaceToken surface) override;
  void writeText(NveSurfaceToken surface, std::string_view text) override;
  bool hasText(NveSurfaceToken surface) override;
  void clear(NveSurfaceToken surface) override;
  void readTextAsync(
      NveSurfaceToken surface,
      uint64_t request_id,
      std::function<void(int32_t, std::optional<std::string>)> on_done) override;
  void writeTextAsync(
      NveSurfaceToken surface,
      uint64_t request_id,
      std::string_view text,
      std::function<void(int32_t)> on_done) override;
  void cancel(NveSurfaceToken surface, uint64_t request_id) override;

 private:
  std::optional<std::string> pasteboard_name_;
  nve::clipboard_detail::CancelTombstones tombstones_;
};

}  // namespace nve::clipboard::apple
