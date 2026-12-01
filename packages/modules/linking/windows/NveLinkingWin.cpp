#include "NveLinkingWin.hpp"
#include "nve_linking_win_core.h"

#include <string>

namespace nve::linking_win {

void WinLinkingHost::openUrl(NveSurfaceToken /*surface*/, std::string_view url) {
  intptr_t shell_rc = 0;
  const int32_t st = nve_linking_win_open_url(
      owner_hwnd_.load(std::memory_order_acquire),
      reinterpret_cast<const uint8_t*>(url.data()),
      url.size(),
      &shell_rc);
  if (st != NVE_LINKING_WIN_OK) {
    if (st == NVE_LINKING_WIN_IO_ERROR && shell_rc != 0) {
      throw nve::host::DirectError(
          st, "Win32 ShellExecuteW failed (" + std::to_string(shell_rc) + ")");
    }
    throw nve::host::DirectError(st, "Win32 linking openUrl failed");
  }
}

bool WinLinkingHost::canOpenUrl(NveSurfaceToken /*surface*/, std::string_view url) {
  uint8_t can = 0u;
  const int32_t st = nve_linking_win_can_open_url(
      reinterpret_cast<const uint8_t*>(url.data()), url.size(), &can);
  if (st != NVE_LINKING_WIN_OK) {
    throw nve::host::DirectError(st, "Win32 linking canOpenUrl failed");
  }
  return can != 0u;
}

}  // namespace nve::linking_win
