// Reusable honest `NveModStatus::Unsupported` Haptics host for platforms without tactile hardware.
#pragma once

#include <nve/haptics/HapticsHybridSpec.generated.hpp>

namespace nve::haptics {

/// Honest `NVE_MOD_UNSUPPORTED` implementation of `HybridHapticsHost` for platforms without OS
/// haptics APIs (Linux GTK4/Qt, Windows Win32/Qt).
class UnsupportedHapticsHost final : public nve::hybrid::HybridHapticsHost {
 public:
  void impact(NveSurfaceToken /*surface*/, nve::hybrid::ImpactStyle /*style*/) override {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "haptics unsupported on this platform");
  }

  void notification(NveSurfaceToken /*surface*/, nve::hybrid::NotificationHaptic /*kind*/) override {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "haptics unsupported on this platform");
  }

  void selection(NveSurfaceToken /*surface*/) override {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "haptics unsupported on this platform");
  }
};

}  // namespace nve::haptics
