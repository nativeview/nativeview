#include "NveLinkingLinux.hpp"
#include "nve_linking_linux_core.h"

namespace nve::linking_linux {

void LinuxLinkingHost::openUrl(NveSurfaceToken /*surface*/, std::string_view url) {
  const int32_t st = nve_linking_linux_open_url(
      reinterpret_cast<const uint8_t*>(url.data()), url.size());
  if (st != NVE_LINKING_LINUX_OK) {
    throw nve::host::DirectError(st, "Linux linking openUrl failed");
  }
}

bool LinuxLinkingHost::canOpenUrl(NveSurfaceToken /*surface*/, std::string_view url) {
  uint8_t can = 0u;
  const int32_t st = nve_linking_linux_can_open_url(
      reinterpret_cast<const uint8_t*>(url.data()), url.size(), &can);
  if (st != NVE_LINKING_LINUX_OK) {
    throw nve::host::DirectError(st, "Linux linking canOpenUrl failed");
  }
  return can != 0u;
}

}  // namespace nve::linking_linux
