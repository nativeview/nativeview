#import "NativeViewLinkingApple.h"
#include "nv_linking_apple_core.h"

namespace nv::linking::apple {

void AppleLinkingHost::openUrl(NvSurfaceToken /*surface*/, std::string_view url) {
  const int32_t st = nv_linking_apple_open_url(
      reinterpret_cast<const uint8_t*>(url.data()), url.size());
  if (st != NV_LINKING_APPLE_OK) {
    throw nv::host::DirectError(st, "Apple linking openUrl failed");
  }
}

bool AppleLinkingHost::canOpenUrl(NvSurfaceToken /*surface*/, std::string_view url) {
  uint8_t can = 0u;
  const int32_t st = nv_linking_apple_can_open_url(
      reinterpret_cast<const uint8_t*>(url.data()), url.size(), &can);
  if (st != NV_LINKING_APPLE_OK) {
    throw nv::host::DirectError(st, "Apple linking canOpenUrl failed");
  }
  return can != 0u;
}

}  // namespace nv::linking::apple
