import NativeViewAudioApple

func playClip(_ wav: [UInt8]) throws {
    // #region play
    let audio = AudioClient()
    let clip = try audio.loadClip(data: wav, format: .wav)
    try audio.play(clipId: clip, volume: 0.85, rate: 1.5, looping: false)
    // #endregion play
}
