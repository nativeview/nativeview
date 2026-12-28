#include <nv/audio/AudioHybridSpec.generated.hpp>
#include <vector>

void playClip(const std::vector<uint8_t>& wav) {
  // #region play
  nv::hybrid::AudioClient audio;
  const auto clip = audio.load_clip(wav, nv::hybrid::AudioFormat::Wav);
  audio.play(clip, 0.85f, 1.5f, false);
  // #endregion play
}
