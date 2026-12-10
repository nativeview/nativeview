import test from 'node:test';
import assert from 'node:assert/strict';
import {
  createMediaPickerHost,
  EmbeddedCloseReason,
  MediaCameraFacing,
  MediaCaptureMode,
  MediaFilter,
  MediaKind,
  MEDIA_PICKER_ID_ATTR,
  MEDIA_PICKER_RADIUS_ATTR,
} from './host.js';

function makeMockDocument(nextFilesQueue) {
  const created = [];
  const doc = {
    body: {
      children: [],
      appendChild(el) {
        el.parentNode = this;
        this.children.push(el);
      },
      removeChild(el) {
        this.children = this.children.filter((c) => c !== el);
        el.parentNode = null;
      },
    },
    createElement(tag) {
      const attrs = new Map();
      const listeners = new Map();
      const el = {
        tagName: tag.toUpperCase(),
        type: '',
        accept: '',
        multiple: false,
        style: {},
        files: [],
        parentNode: null,
        setAttribute(k, v) {
          attrs.set(k, String(v));
        },
        getAttribute(k) {
          return attrs.get(k) ?? null;
        },
        addEventListener(name, fn) {
          listeners.set(name, fn);
        },
        click() {
          const next = nextFilesQueue.shift();
          if (next === null) {
            listeners.get('cancel')?.();
          } else {
            el.files = next ?? [];
            listeners.get('change')?.();
          }
        },
      };
      created.push(el);
      return el;
    },
  };
  return { doc, created };
}

test('Tier 1 pickMedia and captureMedia zero-permission browser flows', async () => {
  const queue = [
    [
      { name: 'a.jpg', type: 'image/jpeg', size: 1024 },
      { name: 'b.mp4', type: 'video/mp4', size: 8192 },
    ],
    [{ name: 'snap.jpg', type: 'image/jpeg', size: 2048 }],
    null, // cancelled capture
  ];
  const { doc, created } = makeMockDocument(queue);
  const urlApi = {
    createObjectURL: (f) => `blob:test/${f.name}`,
    revokeObjectURL: () => {},
  };
  const host = createMediaPickerHost({ doc, urlApi });

  const caps = host.capabilities(1n);
  assert.equal(caps.supports_photo_picker, true);
  assert.equal(caps.supports_embedded_picker, true);
  assert.equal(caps.supports_system_camera, true);

  const picked = await host.pickMedia(1n, {
    filter: MediaFilter.ImagesAndVideos,
    max_selection: 5,
    ordered_selection: false,
    include_thumbnails: true,
    preselected_asset_ids: [],
  });
  assert.equal(picked.length, 2);
  assert.equal(picked[0].kind, MediaKind.Image);
  assert.equal(picked[0].uri_or_path, 'blob:test/a.jpg');
  assert.equal(picked[1].kind, MediaKind.Video);
  assert.equal(created[0].accept, 'image/*,video/*');
  assert.equal(created[0].multiple, true);

  const captured = await host.captureMedia(1n, {
    mode: MediaCaptureMode.Photo,
    facing: MediaCameraFacing.Front,
    max_video_duration_secs: 0,
  });
  assert.ok(captured);
  assert.equal(captured.uri_or_path, 'blob:test/snap.jpg');
  assert.equal(created[1].getAttribute('capture'), 'user');

  const cancelled = await host.captureMedia(1n, {
    mode: MediaCaptureMode.Photo,
    facing: MediaCameraFacing.Back,
    max_video_duration_secs: 0,
  });
  assert.equal(cancelled, null);
  assert.equal(created[2].getAttribute('capture'), 'environment');
});

test('Tier 2 embedded lifecycle, continuous deselection, and multi-surface isolation', () => {
  const { doc } = makeMockDocument([]);
  const revoked = [];
  const events = [];
  const host = createMediaPickerHost({
    doc,
    urlApi: {
      createObjectURL: (f) => `blob:emb/${f.name}`,
      revokeObjectURL: (u) => revoked.push(u),
    },
    onSelectionChanged: (s, id, items) => events.push({ kind: 'sel', s, id, count: items.length }),
    onEmbeddedClosed: (s, id, reason) => events.push({ kind: 'close', s, id, reason }),
  });

  const pickerId = host.openEmbedded(10n, {
    filter: MediaFilter.Images,
    max_selection: 2,
    ordered_selection: true,
    continuous_selection: true,
    show_search_bar: false,
    show_albums: false,
    accent_color_rgba: 0,
    preselected_asset_ids: [],
  });

  const container = doc.createElement('div');
  container.setAttribute(MEDIA_PICKER_ID_ATTR, String(pickerId));
  container.setAttribute(MEDIA_PICKER_RADIUS_ATTR, '20');
  assert.equal(host.bindElement(container), true);
  assert.equal(container.style.borderRadius, '20px');

  // Cross-surface access must fail NotFound (5)
  assert.throws(
    () => host.closeEmbedded(99n, pickerId),
    (err) => err && err.code === 5
  );

  // Add 3 files with max_selection=2 -> capped at 2
  const sel = host.addFilesToEmbedded(10n, pickerId, [
    { name: '1.jpg', type: 'image/jpeg', size: 100 },
    { name: '2.jpg', type: 'image/jpeg', size: 200 },
    { name: '3.jpg', type: 'image/jpeg', size: 300 },
  ]);
  assert.equal(sel.length, 2);
  assert.equal(container.getAttribute('data-nv-media-picker-count'), '2');

  host.deselectItems(10n, pickerId, [sel[0].asset_id]);
  assert.equal(container.getAttribute('data-nv-media-picker-count'), '1');

  host.closeEmbedded(10n, pickerId);
  assert.deepEqual(revoked, ['blob:emb/1.jpg', 'blob:emb/2.jpg']);
  assert.deepEqual(events.at(-1), {
    kind: 'close',
    s: 10n,
    id: pickerId,
    reason: EmbeddedCloseReason.Programmatic,
  });
});
