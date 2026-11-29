#pragma once

#include <nve/haptics/HapticsHybridSpec.generated.hpp>

namespace nve::haptics::apple {

/// Apple (macOS `NSHapticFeedbackManager` & iOS `UIImpactFeedbackGenerator`/
/// `UINotificationFeedbackGenerator`/`UISelectionFeedbackGenerator`) Direct-FFI Haptics host leaf.
class AppleHapticsHost final : public nve::hybrid::HybridHapticsHost {
 public:
  AppleHapticsHost() = default;
  ~AppleHapticsHost() override = default;

  void impact(NveSurfaceToken surface, nve::hybrid::ImpactStyle style) override;
  void notification(NveSurfaceToken surface, nve::hybrid::NotificationHaptic kind) override;
  void selection(NveSurfaceToken surface) override;
};

}  // namespace nve::haptics::apple
