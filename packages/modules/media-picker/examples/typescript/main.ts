import * as _nv from '@nativeview/host';
import {
  MediaFilter,
  MediaKind,
  MediaPickerClient,
  type MediaPickerProvider,
  type PickedMedia,
} from '../../js/index.ts';

const provider: MediaPickerProvider = {
  capabilities: () => ({
    supportsPhotoPicker: true,
    supportsEmbeddedPicker: true,
    supportsSystemCamera: false,
    supportsVideo: true,
    supportsMultiSelect: true,
    supportsOrderedSelection: true,
    reserved0: 0,
    reserved1: 0,
  }),
  pickMedia: async () => [
    {
      assetId: 'photo-1',
      uriOrPath: 'blob:example/photo-1.jpg',
      mimeType: 'image/jpeg',
      kind: MediaKind.Image,
      width: 1600,
      height: 1200,
      durationMs: 0n,
      fileSizeBytes: 24576n,
      thumbnailUri: null,
    },
  ],
  captureMedia: async () => null,
  openEmbedded: () => 1,
  updateEmbedded: () => {},
  deselectItems: () => {},
  closeEmbedded: () => {},
};

async function main(): Promise<void> {
  _nv.NvServiceRegistry.registerProvider(MediaPickerClient.SERVICE_ID, provider);

  // #region quickstart
  const picker = new MediaPickerClient();
  const caps = picker.capabilities();

  let picked: PickedMedia[] = [];
  if (caps.supportsPhotoPicker) {
    picked = await picker.pickMedia({
      filter: MediaFilter.Images,
      maxSelection: 5,
      orderedSelection: true,
      includeThumbnails: false,
      preselectedAssetIds: [],
    });
  }
  // #endregion quickstart

  if (picked.length !== 1 || picked[0]?.assetId !== 'photo-1') {
    throw new Error(`unexpected picked items: ${JSON.stringify(picked)}`);
  }
  console.log(`TypeScript MediaPickerClient example passed: count=${picked.length}`);
}

await main();
