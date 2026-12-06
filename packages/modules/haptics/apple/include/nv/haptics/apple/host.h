#pragma once

#include <nv/haptics/HapticsHybridSpec.generated.hpp>

namespace nv::haptics::apple {

/// Apple (macOS `NSHapticFeedbackManager` & iOS `UIImpactFeedbackGenerator`/
/// `UINotificationFeedbackGenerator`/`UISelectionFeedbackGenerator`) Direct-FFI Haptics host leaf.
class AppleHapticsHost final : public nv::hybrid::HybridHapticsHost {
 public:
  AppleHapticsHost() = default;
  ~AppleHapticsHost() override = default;

  void impact(NvSurfaceToken surface, nv::hybrid::ImpactStyle style) override;
  void notification(NvSurfaceToken surface, nv::hybrid::NotificationHaptic kind) override;
  void selection(NvSurfaceToken surface) override;
  void interaction(NvSurfaceToken surface, nv::hybrid::InteractionHaptic kind) override;
  void prepare(NvSurfaceToken surface, nv::hybrid::HapticStyle style) override;
};

}  // namespace nv::haptics::apple
