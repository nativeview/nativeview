package io.github.nativeview.audio.example

import io.github.nativeview.hybrid.*

fun playClip(wav: ByteArray) {
    // #region play
    val audio = AudioClient()
    val clip = audio.loadClip(wav, AudioFormat.Wav)
    audio.play(clip, 0.85f, 1.5f, false)
    // #endregion play
}
