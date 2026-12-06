// Windows Direct-FFI Haptics host leaf (`Windows.Devices.Haptics.SimpleHapticsController`).
#pragma once

#include <nv/haptics/HapticsHybridSpec.generated.hpp>

#include <cstdint>
#include <optional>

namespace nv::haptics_win {

/// Portable HID Haptic Usage Page 0x0E waveform + intensity mapping for a `HapticStyle`.
struct WaveformSpec {
  uint16_t primary_waveform;
  uint16_t fallback_waveform;
  double intensity;
};

/// Returns the HID Haptic Usage Page 0x0E waveform + intensity for `style`, or `std::nullopt`.
[[nodiscard]] std::optional<WaveformSpec> waveform_for_style(nv::hybrid::HapticStyle style) noexcept;

/// Windows `HybridHapticsHost` backed by `Windows.Devices.Haptics.SimpleHapticsController`
/// (haptic touchpads and Windows Ink haptic pens). Gracefully raises `NV_MOD_UNSUPPORTED` when no
/// haptic controller is attached or on non-Windows portable test builds.
class WinHapticsHost final : public nv::hybrid::HybridHapticsHost {
 public:
  WinHapticsHost() = default;
  ~WinHapticsHost() override = default;

  /// Optional: binds the active haptic pen controller from a Win32 pointer ID.
  int32_t bind_pen_pointer(uint32_t pointer_id) noexcept;

  void impact(NvSurfaceToken surface, nv::hybrid::ImpactStyle style) override;
  void notification(NvSurfaceToken surface, nv::hybrid::NotificationHaptic kind) override;
  void selection(NvSurfaceToken surface) override;
  void interaction(NvSurfaceToken surface, nv::hybrid::InteractionHaptic kind) override;
  void prepare(NvSurfaceToken surface, nv::hybrid::HapticStyle style) override;
};

}  // namespace nv::haptics_win
