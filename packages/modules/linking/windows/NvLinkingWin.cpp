#include "NvLinkingWin.hpp"
#include "nv_linking_win_core.h"

#include <string>

namespace nv::linking_win {

void WinLinkingHost::openUrl(NvSurfaceToken /*surface*/, std::string_view url) {
  intptr_t shell_rc = 0;
  const int32_t st = nv_linking_win_open_url(
      owner_hwnd_.load(std::memory_order_acquire),
      reinterpret_cast<const uint8_t*>(url.data()),
      url.size(),
      &shell_rc);
  if (st != NV_LINKING_WIN_OK) {
    if (st == NV_LINKING_WIN_IO_ERROR && shell_rc != 0) {
      throw nv::host::DirectError(
          st, "Win32 ShellExecuteW failed (" + std::to_string(shell_rc) + ")");
    }
    throw nv::host::DirectError(st, "Win32 linking openUrl failed");
  }
}

bool WinLinkingHost::canOpenUrl(NvSurfaceToken /*surface*/, std::string_view url) {
  uint8_t can = 0u;
  const int32_t st = nv_linking_win_can_open_url(
      reinterpret_cast<const uint8_t*>(url.data()), url.size(), &can);
  if (st != NV_LINKING_WIN_OK) {
    throw nv::host::DirectError(st, "Win32 linking canOpenUrl failed");
  }
  return can != 0u;
}

}  // namespace nv::linking_win
