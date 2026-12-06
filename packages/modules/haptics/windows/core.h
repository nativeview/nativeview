/* Canonical C11 Windows haptics core (`Windows.Devices.Haptics.SimpleHapticsController`).
 * Shared by both C++ (`WinHapticsHost`) and Rust (`NativeHaptics` on Windows) so zero Win32/WinRT
 * logic is duplicated ([INV:os-module-single-source]).
 *
 * Uses dynamic `combase.dll` WinRT ABI (`RoInitialize`, `RoGetActivationFactory`,
 * `WindowsCreateStringReference`) with zero C++/WinRT NuGet dependency. Compiles cleanly as
 * portable C11 on non-Windows hosts for cross-platform waveform-mapping parity tests. */
#ifndef NV_HAPTICS_WINDOWS_CORE_H
#define NV_HAPTICS_WINDOWS_CORE_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes matching `NvModStatus` in `nv_runtime_abi.generated.h`. */
#define NV_HAPTICS_WIN_OK              0
#define NV_HAPTICS_WIN_UNSUPPORTED    -2
#define NV_HAPTICS_WIN_INVALID_ARG    -4
#define NV_HAPTICS_WIN_IO_ERROR       -7

/* USB HID Haptic Usage Page 0x0E waveform IDs (`KnownSimpleHapticsControllerWaveforms`). */
#define NV_HAPTICS_WIN_WF_CLICK             0x1003u
#define NV_HAPTICS_WIN_WF_BUZZ_CONTINUOUS   0x1004u
#define NV_HAPTICS_WIN_WF_RUMBLE_CONTINUOUS 0x1005u
#define NV_HAPTICS_WIN_WF_PRESS             0x1006u
#define NV_HAPTICS_WIN_WF_RELEASE           0x1007u
#define NV_HAPTICS_WIN_WF_HOVER             0x1008u
#define NV_HAPTICS_WIN_WF_SUCCESS           0x1010u
#define NV_HAPTICS_WIN_WF_ERROR             0x1011u

/* Canonical `HapticStyle` byte values (`packages/modules/haptics/src/spec.rs`). */
#define NV_HAPTICS_WIN_STYLE_SELECTION     1u
#define NV_HAPTICS_WIN_STYLE_IMPACT_LIGHT  2u
#define NV_HAPTICS_WIN_STYLE_IMPACT_MEDIUM 3u
#define NV_HAPTICS_WIN_STYLE_IMPACT_HEAVY  4u
#define NV_HAPTICS_WIN_STYLE_IMPACT_SOFT   5u
#define NV_HAPTICS_WIN_STYLE_IMPACT_RIGID  6u
#define NV_HAPTICS_WIN_STYLE_NOTIF_SUCCESS 7u
#define NV_HAPTICS_WIN_STYLE_NOTIF_WARNING 8u
#define NV_HAPTICS_WIN_STYLE_NOTIF_ERROR   9u
#define NV_HAPTICS_WIN_STYLE_TOGGLE_ON     10u
#define NV_HAPTICS_WIN_STYLE_TOGGLE_OFF    11u
#define NV_HAPTICS_WIN_STYLE_LONG_PRESS    12u

/* Canonical `ImpactStyle`, `NotificationHaptic`, and `InteractionHaptic` byte values. */
#define NV_HAPTICS_WIN_IMPACT_LIGHT   1u
#define NV_HAPTICS_WIN_IMPACT_MEDIUM  2u
#define NV_HAPTICS_WIN_IMPACT_HEAVY   3u
#define NV_HAPTICS_WIN_IMPACT_SOFT    4u
#define NV_HAPTICS_WIN_IMPACT_RIGID   5u

#define NV_HAPTICS_WIN_NOTIF_SUCCESS  1u
#define NV_HAPTICS_WIN_NOTIF_WARNING  2u
#define NV_HAPTICS_WIN_NOTIF_ERROR    3u

#define NV_HAPTICS_WIN_INTER_TOGGLE_ON  1u
#define NV_HAPTICS_WIN_INTER_TOGGLE_OFF 2u
#define NV_HAPTICS_WIN_INTER_LONG_PRESS 3u

typedef struct NvHapticsWinWaveform {
  uint16_t primary_waveform;
  uint16_t fallback_waveform;
  double intensity; /* 0.0..=1.0 */
} NvHapticsWinWaveform;

/* Portable pure-C lookup mapping `HapticStyle` (1..=12) to its HID waveform + intensity.
 * Returns 1 on valid style, 0 on invalid style. */
int nv_haptics_win_waveform_for_style(uint8_t style, NvHapticsWinWaveform* out);

/* Optional: bind the active haptic pen `SimpleHapticsController` from a Win32 pointer ID
 * (`Windows.Devices.Input.PenDevice::GetFromPointerId`). Returns 0 on success or negative status. */
int32_t nv_haptics_win_bind_pen_pointer(uint32_t pointer_id);

int32_t nv_haptics_win_impact(uint8_t style);
int32_t nv_haptics_win_notification(uint8_t kind);
int32_t nv_haptics_win_selection(void);
int32_t nv_haptics_win_interaction(uint8_t kind);
int32_t nv_haptics_win_prepare(uint8_t style);

#ifdef __cplusplus
}
#endif

#endif /* NV_HAPTICS_WINDOWS_CORE_H */
