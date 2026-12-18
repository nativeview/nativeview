/* Canonical Linux xdg-desktop-portal / zenity C11 media-picker core. */

#ifndef NV_MEDIA_PICKER_LINUX_CORE_H
#define NV_MEDIA_PICKER_LINUX_CORE_H

#include <nv/media_picker/desktop_core.h>

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

NvMediaPickerCoreCapabilities nv_media_picker_linux_capabilities(void);

int32_t nv_media_picker_linux_pick_media(
    uint8_t filter,
    uint32_t max_selection,
    NvMediaPickerCoreResult* out_result);

#ifdef __cplusplus
}
#endif

#endif /* NV_MEDIA_PICKER_LINUX_CORE_H */
