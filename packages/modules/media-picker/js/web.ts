import {
  NvLocalEventHub,
  NvServiceRegistry,
  WireWriter,
} from '@nativeview/host';
import {
  MediaPickerClient,
  MediaPickerEvents,
  encodePickedMediaWire,
  type MediaPickerProvider,
  type PickedMedia,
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
    const host = createMediaPickerHost({
      onSelectionChanged(_surface: bigint, pickerId: number, items: PickedMedia[]) {
        const w = new WireWriter();
        w.putU32(pickerId);
        w.putU32(items.length);
        for (const item of items) encodePickedMediaWire(w, item);
        hub.emit(MediaPickerClient.SERVICE_ID, MediaPickerEvents.selectionChanged, 0, w.toBytes());
      },
      onEmbeddedClosed(_surface: bigint, pickerId: number, reason: number) {
        const w = new WireWriter();
        w.putU32(pickerId);
        w.putU8(reason);
        hub.emit(MediaPickerClient.SERVICE_ID, MediaPickerEvents.embeddedClosed, 0, w.toBytes());
      },
    }) as unknown as MediaPickerProvider;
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
