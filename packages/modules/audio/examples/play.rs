// region: play
use nativeview_audio::{AudioFormat, DirectAudioClient, encode_wav_pcm16};

fn play_chime(client: &DirectAudioClient) {
    let wav = encode_wav_pcm16(&[0, 12_000, -12_000, 0], 16_000, 1);
    if let Ok(clip) = client.load_clip(wav, AudioFormat::Wav) {
        let _ = client.play(clip, 0.85, 1.5, false);
    }
}
// endregion: play

fn main() {
    if let Some(client) = DirectAudioClient::new() {
        play_chime(&client);
    }
}
