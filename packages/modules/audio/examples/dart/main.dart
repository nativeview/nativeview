import 'dart:typed_data';
import 'package:nativeview_audio_dart/web.dart';

void playClip(Uint8List wav) {
  // #region play
  final audio = AudioClient();
  final clip = audio.loadClip(wav, AudioFormat.wav);
  audio.play(clip, 0.85, 1.5, false);
  // #endregion play
}
