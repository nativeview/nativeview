#include <stdint.h>
extern const void *nve_runtime_get_interface(uint32_t abi_version);
const void *nve_nitro_ui_kit_runtime_anchor(void) { return (const void *)&nve_runtime_get_interface; }
