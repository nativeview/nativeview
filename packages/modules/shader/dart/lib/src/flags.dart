/// Bitflags carried by `ShaderTable.shaderFlags` (matching `packages/modules/shader/src/lib.rs`).
library;

/// Packed flag bits and helpers for `nv.shader`.
abstract final class NvShaderFlags {
  /// Requests continuous `iTime` animation when not paused.
  static const int animate = 1 << 0;

  /// Clips shader output to the node's bounds and `Visual.borderRadius`.
  static const int clipToBounds = 1 << 1;

  /// Freezes `iTime` animation while preserving the last rendered timestamp.
  static const int paused = 1 << 2;

  /// Default `Shader.shaderFlags` value: clipped to bounds, static.
  static const int defaultFlags = clipToBounds;

  /// Returns `true` when [flags] enables animation.
  static bool isAnimate(int flags) => (flags & animate) != 0;

  /// Returns `true` when [flags] clips shader output to bounds.
  static bool isClipToBounds(int flags) => (flags & clipToBounds) != 0;

  /// Returns `true` when [flags] pauses animation.
  static bool isPaused(int flags) => (flags & paused) != 0;

  /// Returns `true` when animation is enabled and not paused.
  static bool isRunning(int flags) => isAnimate(flags) && !isPaused(flags);
}
