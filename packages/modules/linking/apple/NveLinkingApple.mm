#import "NveLinkingApple.h"
#include "nve_linking_apple_core.h"

namespace nve::linking::apple {

void AppleLinkingHost::openUrl(NveSurfaceToken /*surface*/, std::string_view url) {
  const int32_t st = nve_linking_apple_open_url(
      reinterpret_cast<const uint8_t*>(url.data()), url.size());
  if (st != NVE_LINKING_APPLE_OK) {
    throw nve::host::DirectError(st, "Apple linking openUrl failed");
  }
}

bool AppleLinkingHost::canOpenUrl(NveSurfaceToken /*surface*/, std::string_view url) {
  uint8_t can = 0u;
  const int32_t st = nve_linking_apple_can_open_url(
      reinterpret_cast<const uint8_t*>(url.data()), url.size(), &can);
  if (st != NVE_LINKING_APPLE_OK) {
    throw nve::host::DirectError(st, "Apple linking canOpenUrl failed");
  }
  return can != 0u;
}

}  // namespace nve::linking::apple
