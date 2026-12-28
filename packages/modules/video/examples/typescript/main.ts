import * as _nv from '@nativeview/host';
import {
  createVideoHost,
  VideoClient,
  type HybridVideoEvents,
} from '../../js/index.ts';

const noopEvents: HybridVideoEvents = {
  ready: () => _nv.ModStatus.Ok,
  stateChanged: () => _nv.ModStatus.Ok,
  progress: () => _nv.ModStatus.Ok,
  ended: () => _nv.ModStatus.Ok,
  error: () => _nv.ModStatus.Ok,
  pipChanged: () => _nv.ModStatus.Ok,
};

function main(): void {
  const host = createVideoHost(noopEvents, {
    ..._nv.ModStatus,
    fail: (code, msg) => Object.assign(new Error(msg), { code }),
    fromDomError: (err, fallback) => Object.assign(new Error(String(err)), { code: fallback }),
    utf8ByteLen: _nv.utf8ByteLen,
    ownedSession: _nv.ownedSession,
  });
  _nv.NvServiceRegistry.registerProvider(VideoClient.SERVICE_ID, host);

  // #region quickstart
  const video = new VideoClient();
  const sid = video.createSession({
    sourceUri: 'https://example.com/clip.mp4',
    autoplay: false,
    muted: true,
    looping: false,
    allowBackgroundAudio: false,
    volume: 0.8,
    playbackRate: 1.0,
    progressIntervalMs: 250,
  });
  const snap = video.playbackState(sid);
  video.closeSession(sid);
  // #endregion quickstart

  host.dispose?.();
  if (!snap.muted) throw new Error('expected muted playback snapshot');
  console.log(`TypeScript VideoClient example passed: rate=${snap.playbackRate}`);
}

main();
