import { AudioClient, AudioFormat } from '../../web/ts/audio_hybrid.generated.js';

export function playClip(wav: Uint8Array): void {
  // #region play
  const audio = new AudioClient();
  const clip = audio.loadClip(wav, AudioFormat.Wav);
  audio.play(clip, 0.85, 1.5, false);
  // #endregion play
}
