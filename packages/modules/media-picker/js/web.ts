import {
  ModStatus,
  NvLocalEventHub,
  NvServiceRegistry,
  WireWriter,
  createHybridHostRuntime,
} from '@nativeview/host';
import {
  MediaPickerClient,
  MediaPickerEvents,
  encodePickedMediaWire,
  type MediaPickerProvider,
} from '../web/ts/media_picker_hybrid.generated.ts';
import { createMediaPickerHost } from '../web/js/host.js';

export * from '../web/ts/media_picker_hybrid.generated.ts';
export {
  createMediaPickerHost,
  MEDIA_PICKER_BIND_EVENT,
  MEDIA_PICKER_ID_ATTR,
  MEDIA_PICKER_INTERACTIVE_ATTR,
  MEDIA_PICKER_RADIUS_ATTR,
} from '../web/js/host.js';

type DefaultMediaPicker = { host: MediaPickerProvider; hub: NvLocalEventHub };
let _defaultMediaPicker: DefaultMediaPicker | null = null;

function ensureDefaultMediaPicker(): DefaultMediaPicker {
  if (!_defaultMediaPicker) {
    const hub = new NvLocalEventHub();
    const host = createMediaPickerHost(
      {
        selectionChanged(_surface, pickerId, items) {
          const w = new WireWriter();
          w.putU32(pickerId);
          w.putU32(items.length);
          for (const item of items) encodePickedMediaWire(w, item);
          hub.emit(MediaPickerClient.SERVICE_ID, MediaPickerEvents.selectionChanged, 0, w.toBytes());
          return ModStatus.Ok;
        },
        embeddedClosed(_surface, pickerId, reason) {
          const w = new WireWriter();
          w.putU32(pickerId);
          w.putU8(reason);
          hub.emit(MediaPickerClient.SERVICE_ID, MediaPickerEvents.embeddedClosed, 0, w.toBytes());
          return ModStatus.Ok;
        },
        error(_surface, pickerId, code, message) {
          const w = new WireWriter();
          w.putU32(pickerId);
          w.putI32(code);
          w.putStr(message);
          hub.emit(MediaPickerClient.SERVICE_ID, MediaPickerEvents.error, 0, w.toBytes());
          return ModStatus.Ok;
        },
      },
      createHybridHostRuntime(),
    );
    _defaultMediaPicker = { host, hub };
  }
  return _defaultMediaPicker;
}

NvServiceRegistry.registerDefaultProviderFactory(
  MediaPickerClient.SERVICE_ID,
  () => ensureDefaultMediaPicker().host,
);
NvServiceRegistry.registerDefaultEventTransportFactory(
  MediaPickerClient.SERVICE_ID,
  () => ensureDefaultMediaPicker().hub,
);
