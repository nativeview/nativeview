#import "NveRuntimeAnchor.h"

extern const void *_Nullable nve_runtime_get_interface(uint32_t abi_version);

const void *_Nullable nve_nitro_ui_kit_runtime_anchor(void) {
  return (const void *)&nve_runtime_get_interface;
}
