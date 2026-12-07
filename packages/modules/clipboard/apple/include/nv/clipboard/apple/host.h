#pragma once

#include <nv/clipboard/ClipboardHybridSpec.generated.hpp>
#include <nv/clipboard/host_helpers.hpp>

#include <cstdint>
#include <optional>
#include <string>

namespace nv::clipboard::apple {

/// Apple (macOS `NSPasteboard` / iOS & visionOS `UIPasteboard`) Direct-FFI Clipboard host leaf,
/// delegating all pasteboard operations to the canonical `nv_clipboard_apple_core` C/ObjC core.
class AppleClipboardHost final : public nv::hybrid::HybridClipboardHost {
 public:
  /// When `pasteboard_name` is set, uses a named pasteboard (for isolated tests) instead of the
  /// system general pasteboard; on macOS, releases the named pasteboard globally on destruction.
  explicit AppleClipboardHost(std::optional<std::string> pasteboard_name = std::nullopt);
  ~AppleClipboardHost() override;

  AppleClipboardHost(const AppleClipboardHost&) = delete;
  AppleClipboardHost& operator=(const AppleClipboardHost&) = delete;

  std::optional<std::string> readText(NvSurfaceToken surface) override;
  void writeText(NvSurfaceToken surface, std::string_view text) override;
  bool hasText(NvSurfaceToken surface) override;
  void clear(NvSurfaceToken surface) override;
  void readTextAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::function<void(int32_t, std::optional<std::string>)> on_done) override;
  void writeTextAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::string_view text,
      std::function<void(int32_t)> on_done) override;
  std::optional<nv::hybrid::RichClipboardPayload> readRich(NvSurfaceToken surface) override;
  void writeRich(NvSurfaceToken surface, const nv::hybrid::RichClipboardPayload& payload) override;
  bool hasFormat(NvSurfaceToken surface, nv::hybrid::ClipboardFormat format) override;
  void readRichAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::function<void(int32_t, std::optional<nv::hybrid::RichClipboardPayload>)> on_done) override;
  void writeRichAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      const nv::hybrid::RichClipboardPayload& payload,
      std::function<void(int32_t)> on_done) override;
  std::optional<std::vector<uint8_t>> readImagePng(NvSurfaceToken surface) override;
  void writeImagePng(NvSurfaceToken surface, std::span<const uint8_t> png) override;
  void readImagePngAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::function<void(int32_t, std::optional<std::vector<uint8_t>>)> on_done) override;
  void writeImagePngAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::span<const uint8_t> png,
      std::function<void(int32_t)> on_done) override;
  std::optional<std::vector<std::string>> readFiles(NvSurfaceToken surface) override;
  void writeFiles(NvSurfaceToken surface, const std::vector<std::string>& paths) override;
  void readFilesAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::function<void(int32_t, std::optional<std::vector<std::string>>)> on_done) override;
  void writeFilesAsync(
      NvSurfaceToken surface,
      uint64_t request_id,
      const std::vector<std::string>& paths,
      std::function<void(int32_t)> on_done) override;
  void cancel(NvSurfaceToken surface, uint64_t request_id) override;

 private:
  std::optional<std::string> pasteboard_name_;
  nv::clipboard_detail::CancelTombstones tombstones_;
};

}  // namespace nv::clipboard::apple
