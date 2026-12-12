// Public C++20 wrapper over canonical Win32 `WM_COPYDATA` single-instance deep-link IPC
// implemented in `packages/modules/linking/windows/core.{h,c}`.
#pragma once

#include <cstddef>
#include <cstdint>
#include <functional>
#include <memory>
#include <optional>
#include <span>
#include <string>
#include <string_view>

namespace nv::linking_win {

/// `COPYDATASTRUCT.dwData` tag (`'NVLK'`) identifying NV deep-link IPC messages.
inline constexpr uintptr_t kCopyDataMagic = 0x4E564C4Bu;

/// Validates an inbound `WM_COPYDATA` payload (`dw_data` magic + UTF-8 URL contract; portable).
/// Strips an optional trailing NUL byte and returns the trimmed UTF-8 slice into `data`.
[[nodiscard]] std::optional<std::string_view> validate_copydata_payload(
    uintptr_t dw_data, std::span<const uint8_t> data) noexcept;

/// Forwards `url` via `WM_COPYDATA` to an already-running instance listening on `channel_name`
/// (or `%NV_LINKING_WIN_CHANNEL%` / default when empty). Returns `true` if delivered.
[[nodiscard]] bool forward_url_to_instance(
    std::string_view channel_name, std::string_view url) noexcept;

/// RAII Win32 `HWND_MESSAGE` `WM_COPYDATA` single-instance listener backed by
/// `nv_linking_win_install_inbound_hook`. Inactive (`valid() == false`) on non-Windows or when
/// another instance already owns the channel.
class InboundUrlListener {
 public:
  using Callback = std::function<void(std::string_view)>;

  InboundUrlListener() noexcept = default;
  ~InboundUrlListener() noexcept;
  InboundUrlListener(const InboundUrlListener&) = delete;
  InboundUrlListener& operator=(const InboundUrlListener&) = delete;
  InboundUrlListener(InboundUrlListener&& other) noexcept;
  InboundUrlListener& operator=(InboundUrlListener&& other) noexcept;

  /// Installs the single-instance listener on `channel_name` (empty = default channel).
  [[nodiscard]] static InboundUrlListener install(std::string_view channel_name, Callback on_url);

  [[nodiscard]] bool valid() const noexcept;
  void reset() noexcept;

 private:
  struct Impl;
  std::unique_ptr<Impl> impl_;
};

}  // namespace nv::linking_win
