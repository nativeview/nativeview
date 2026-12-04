#include <stdint.h>
extern const void *nv_runtime_get_interface(uint32_t abi_version);
const void *nv_nitro_ui_kit_runtime_anchor(void) { return (const void *)&nv_runtime_get_interface; }
