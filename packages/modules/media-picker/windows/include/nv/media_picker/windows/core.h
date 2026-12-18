/* Canonical Windows Win32 COM IFileOpenDialog C11 media-picker core. */

#ifndef NV_MEDIA_PICKER_WINDOWS_CORE_H
#define NV_MEDIA_PICKER_WINDOWS_CORE_H

#include <nv/media_picker/desktop_core.h>

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

NvMediaPickerCoreCapabilities nv_media_picker_win_capabilities(void);

/* Presents a Win32 IFileOpenDialog filtered to media types (zero permissions).
 * Returns 0 on success (including user cancel with count==0), or an NvModStatus code. */
int32_t nv_media_picker_win_pick_media(
    uint8_t filter,
    uint32_t max_selection,
    NvMediaPickerCoreResult* out_result);

#ifdef __cplusplus
}
#endif

#endif /* NV_MEDIA_PICKER_WINDOWS_CORE_H */
