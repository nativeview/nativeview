#pragma once

#include <nve/clipboard/ClipboardHybridSpec.generated.hpp>

#include <optional>
#include <string>

namespace nve::clipboard::apple {

/// Apple (macOS `NSPasteboard` / iOS `UIPasteboard`) Direct-FFI Clipboard host leaf.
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

 private:
  std::optional<std::string> pasteboard_name_;
};

}  // namespace nve::clipboard::apple
