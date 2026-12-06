#include <nv/linking/linux/host.hpp>
#include <nv/linking/linux/core.h>

namespace nv::linking_linux {

void LinuxLinkingHost::openUrl(NvSurfaceToken /*surface*/, std::string_view url) {
  const int32_t st = nv_linking_linux_open_url(
      reinterpret_cast<const uint8_t*>(url.data()), url.size());
  if (st != NV_LINKING_LINUX_OK) {
    throw nv::host::DirectError(st, "Linux linking openUrl failed");
  }
}

bool LinuxLinkingHost::canOpenUrl(NvSurfaceToken /*surface*/, std::string_view url) {
  uint8_t can = 0u;
  const int32_t st = nv_linking_linux_can_open_url(
      reinterpret_cast<const uint8_t*>(url.data()), url.size(), &can);
  if (st != NV_LINKING_LINUX_OK) {
    throw nv::host::DirectError(st, "Linux linking canOpenUrl failed");
  }
  return can != 0u;
}

}  // namespace nv::linking_linux
