import {
  ModStatus,
  NvLocalEventHub,
  NvServiceRegistry,
  WireWriter,
  createHybridHostRuntime,
} from '@nativeview/host';
import {
  VideoClient,
  VideoEvents,
  type VideoProvider,
} from '../web/ts/video_hybrid.generated.ts';
import { createVideoHost } from '../web/js/host.js';

export * from '../web/ts/video_hybrid.generated.ts';
export * from './component.ts';
export * from './react.ts';
export {
  createVideoHost,
  validateMediaUri,
  VIDEO_BIND_EVENT,
  VIDEO_INITIAL_SRC_ATTR,
  VIDEO_PIP_ATTR,
  VIDEO_PIP_GEN_ATTR,
  VIDEO_SESSION_ATTR,
} from '../web/js/host.js';

type DefaultVideo = { host: VideoProvider; hub: NvLocalEventHub };
let _defaultVideo: DefaultVideo | null = null;

function ensureDefaultVideo(): DefaultVideo {
  if (!_defaultVideo) {
    const hub = new NvLocalEventHub();
    const host = createVideoHost(
      {
        ready(_surface, sessionId, durationMs, width, height) {
          const w = new WireWriter();
          w.putU32(sessionId);
          w.putU64(durationMs);
          w.putU32(width);
          w.putU32(height);
          hub.emit(VideoClient.SERVICE_ID, VideoEvents.ready, 0, w.toBytes());
          return ModStatus.Ok;
        },
        stateChanged(_surface, sessionId, state) {
          const w = new WireWriter();
          w.putU32(sessionId);
          w.putU8(state);
          hub.emit(VideoClient.SERVICE_ID, VideoEvents.stateChanged, 0, w.toBytes());
          return ModStatus.Ok;
        },
        progress(_surface, sessionId, positionMs, durationMs, bufferedMs) {
          const w = new WireWriter();
          w.putU32(sessionId);
          w.putU64(positionMs);
          w.putU64(durationMs);
          w.putU64(bufferedMs);
          hub.emit(VideoClient.SERVICE_ID, VideoEvents.progress, 0, w.toBytes());
          return ModStatus.Ok;
        },
        ended(_surface, sessionId) {
          const w = new WireWriter();
          w.putU32(sessionId);
          hub.emit(VideoClient.SERVICE_ID, VideoEvents.ended, 0, w.toBytes());
          return ModStatus.Ok;
        },
        error(_surface, sessionId, code, message) {
          const w = new WireWriter();
          w.putU32(sessionId);
          w.putI32(code);
          w.putStr(message);
          hub.emit(VideoClient.SERVICE_ID, VideoEvents.error, 0, w.toBytes());
          return ModStatus.Ok;
        },
        pipChanged(_surface, sessionId, active, rejected, requestGen) {
          const w = new WireWriter();
          w.putU32(sessionId);
          w.putBool(active);
          w.putBool(rejected);
          w.putU32(requestGen);
          hub.emit(VideoClient.SERVICE_ID, VideoEvents.pipChanged, 0, w.toBytes());
          return ModStatus.Ok;
        },
      },
      createHybridHostRuntime(),
    );
    _defaultVideo = { host, hub };
  }
  return _defaultVideo;
}

NvServiceRegistry.registerDefaultProviderFactory(
  VideoClient.SERVICE_ID,
  () => ensureDefaultVideo().host,
);
NvServiceRegistry.registerDefaultEventTransportFactory(
  VideoClient.SERVICE_ID,
  () => ensureDefaultVideo().hub,
);
