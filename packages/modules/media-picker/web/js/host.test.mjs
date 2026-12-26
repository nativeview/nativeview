// Behaviour of `media-picker/web/js/host.js` on Node with a stubbed `document` (run by
// `nativeview-codegen`'s `web_host_js_typecheck`).
import assert from 'node:assert/strict';
import { afterEach, beforeEach, test } from 'node:test';

import {
  createMediaPickerHost,
  EmbeddedCloseReason,
  MediaCameraFacing,
  MediaCaptureMode,
  MediaFilter,
  MediaKind,
  MEDIA_PICKER_BIND_EVENT,
  MEDIA_PICKER_ID_ATTR,
  MEDIA_PICKER_INTERACTIVE_ATTR,
  MEDIA_PICKER_RADIUS_ATTR,
} from './host.js';
import { NvMediaPickerPolicy } from './nv_media_picker_policy.generated.js';
import { ownedSession } from '../../../../core/host-ts/src/runtime/direct_hybrid.ts';

const S = Object.freeze({ Ok: 0, Unsupported: -2, PermissionDenied: -3, InvalidArg: -4, NotFound: -5, Cancelled: -6 });
const rt = Object.freeze({
  ...S,
  fail: (code, message) => Object.assign(new Error(message), { code }),
  fromDomError: (_err, fallback) => Object.assign(new Error('dom'), { code: fallback }),
  utf8ByteLen: (s) => Buffer.byteLength(s),
  ownedSession,
});
const A = 1n;
const B = 2n;

class FakeElement extends EventTarget {
  constructor(tag, attrs = {}) {
    super();
    this.tag = tag;
    this.attrs = new Map(Object.entries(attrs));
    this.style = {};
    this.listening = 0;
    this.files = [];
    this.control = null;
    this.around = null;
  }
  setAttribute(k, v) {
    this.attrs.set(k, String(v));
  }
  getAttribute(k) {
    return this.attrs.get(k) ?? null;
  }
  addEventListener(...args) {
    this.listening += 1;
    super.addEventListener(...args);
  }
  removeEventListener(...args) {
    this.listening -= 1;
    super.removeEventListener(...args);
  }
  closest() {
    return this.control ?? this.around;
  }
  contains(el) {
    return el === this.control;
  }
  remove() {
    dialogs.delete(this);
  }
  click() {
    clicked = this;
  }
  // Pictures are 40 x 30, videos 64 x 36 and 1.5 s long; a file called "broken" cannot be decoded.
  set src(uri) {
    queueMicrotask(() => {
      if (uri.includes('broken')) return this.onerror();
      Object.assign(this, { naturalWidth: 40, naturalHeight: 30, videoWidth: 64, videoHeight: 36, duration: 1.5 });
      (this.onload ?? this.onloadedmetadata)();
    });
  }
}

/** The file fields now in the page, and the one whose dialog is open. */
let dialogs, clicked, urls, log, host;
const saved = {};

beforeEach(() => {
  dialogs = new Set();
  clicked = null;
  urls = new Set();
  log = [];
  for (const name of ['document', 'navigator']) saved[name] = Object.getOwnPropertyDescriptor(globalThis, name);
  saved.create = URL.createObjectURL;
  saved.revoke = URL.revokeObjectURL;
  const doc = new FakeElement('document');
  doc.createElement = (tag) => new FakeElement(tag);
  doc.body = { appendChild: (el) => dialogs.add(el) };
  Object.defineProperty(globalThis, 'document', { value: doc, configurable: true });
  Object.defineProperty(globalThis, 'navigator', { value: {}, configurable: true, writable: true });
  URL.createObjectURL = (file) => (urls.add(`blob:${file.name}`), `blob:${file.name}`);
  URL.revokeObjectURL = (url) => assert.ok(urls.delete(url), `${url} is revoked once`);
  host = createMediaPickerHost(
    {
      selectionChanged: (s, id, items) => (log.push(['selected', s, id, items.map((i) => i.uriOrPath.slice(5))]), S.Ok),
      embeddedClosed: (s, id, reason) => (log.push(['closed', s, id, reason]), S.Ok),
      error: (s, id, code) => (log.push(['error', s, id, code]), S.Ok),
    },
    rt,
  );
});

afterEach(() => {
  for (const name of ['document', 'navigator']) {
    if (saved[name]) Object.defineProperty(globalThis, name, saved[name]);
    else delete globalThis[name];
  }
  URL.createObjectURL = saved.create;
  URL.revokeObjectURL = saved.revoke;
});

const file = (name, type = 'image/jpeg', size = 100) => ({ name, type, size });
const settle = () => new Promise((resolve) => setTimeout(resolve, 5));
const pickOptions = (over = {}) => ({
  filter: MediaFilter.Images,
  maxSelection: 0,
  orderedSelection: false,
  includeThumbnails: true,
  preselectedAssetIds: [],
  ...over,
});
/** Answers the open file dialog. */
const answer = (files) => {
  const input = clicked;
  input.files = files;
  input.dispatchEvent(new Event(files.length ? 'change' : 'cancel'));
};
/** An element that names `id`, announced as `MediaPickerWebSystem` does. */
const announce = (el, id) => {
  el.setAttribute(MEDIA_PICKER_ID_ATTR, id);
  const event = new Event(MEDIA_PICKER_BIND_EVENT);
  Object.defineProperty(event, 'target', { value: el });
  document.dispatchEvent(event);
  return el;
};
const drop = (el, files) => {
  const event = new Event('drop', { cancelable: true });
  event.dataTransfer = { files };
  el.dispatchEvent(event);
  return event;
};

test('a picked file has its size, kind, and address', async () => {
  const picking = host.pickMedia(A, pickOptions({ filter: MediaFilter.ImagesAndVideos }), 1);
  assert.equal(clicked.accept, 'image/*,video/*');
  assert.equal(clicked.multiple, true);
  answer([file('a.jpg'), file('b.mp4', 'video/mp4', 8192), file('broken.heic', 'image/heic')]);
  const [photo, video, broken] = await picking;
  assert.deepEqual([photo.kind, photo.width, photo.height, photo.durationMs], [MediaKind.Image, 40, 30, 0n]);
  assert.deepEqual([photo.uriOrPath, photo.thumbnailUri, photo.fileSizeBytes], ['blob:a.jpg', 'blob:a.jpg', 100n]);
  assert.deepEqual([video.kind, video.width, video.height, video.durationMs], [MediaKind.Video, 64, 36, 1500n]);
  assert.equal(video.thumbnailUri, null);
  assert.deepEqual([broken.width, broken.height], [0, 0], 'still picked, without a size');
  assert.equal(new Set([photo, video, broken].map((m) => m.assetId)).size, 3);
  assert.equal(dialogs.size, 0, 'the file field is gone');
});

test('one photo at most, none when the dialog closes', async () => {
  const one = host.pickMedia(A, pickOptions({ maxSelection: 1 }), 1);
  assert.equal(clicked.multiple, false);
  answer([file('a.jpg'), file('b.jpg')]);
  assert.equal((await one).length, 1);
  const none = host.pickMedia(A, pickOptions(), 2);
  answer([]);
  assert.deepEqual(await none, []);
});

test('a request can be cancelled, and needs a click', async () => {
  const picking = host.pickMedia(A, pickOptions(), 7);
  host.cancel(8);
  host.cancel(7);
  await assert.rejects(picking, { code: S.Cancelled });
  assert.equal(dialogs.size, 0);
  navigator.userActivation = { isActive: false };
  await assert.rejects(host.pickMedia(A, pickOptions(), 9), { code: S.PermissionDenied });
  await assert.rejects(
    host.pickMedia(A, pickOptions({ maxSelection: NvMediaPickerPolicy.mediaPickerMaxSelection + 1 }), 10),
    { code: S.InvalidArg },
  );
});

test('the camera opens on the side that was asked for', async () => {
  const front = host.captureMedia(A, { mode: MediaCaptureMode.Photo, facing: MediaCameraFacing.Front, maxVideoDurationSecs: 0 }, 1);
  assert.deepEqual([clicked.accept, clicked.getAttribute('capture')], ['image/*', 'user']);
  answer([file('snap.jpg')]);
  assert.equal((await front).uriOrPath, 'blob:snap.jpg');
  const back = host.captureMedia(A, { mode: MediaCaptureMode.Video, facing: MediaCameraFacing.Back, maxVideoDurationSecs: 0 }, 2);
  assert.deepEqual([clicked.accept, clicked.getAttribute('capture')], ['video/*', 'environment']);
  answer([]);
  assert.equal(await back, null);
});

test('an embedded picker takes clicks and dropped files up to its limit', async () => {
  const id = host.openEmbedded(A, pickOptions({ maxSelection: 3 }));
  const area = announce(new FakeElement('div', { [MEDIA_PICKER_RADIUS_ATTR]: '20.0' }), id);
  assert.equal(area.style.borderRadius, '20.0px');

  area.dispatchEvent(new Event('click'));
  assert.equal(clicked.accept, 'image/*');
  answer([file('1.jpg')]);
  await settle();
  assert.deepEqual(log.pop(), ['selected', A, id, ['1.jpg']]);

  assert.equal(drop(area, [file('movie.mp4', 'video/mp4'), file('2.jpg'), file('3.jpg'), file('4.jpg')]).defaultPrevented, true);
  await settle();
  assert.deepEqual(log.pop(), ['selected', A, id, ['1.jpg', '2.jpg', '3.jpg']], 'only pictures, three at most');
  drop(area, [file('5.jpg')]);
  await settle();
  assert.equal(log.length, 0, 'a full picker takes nothing');

  host.closeEmbedded(A, id);
  assert.deepEqual(log.pop(), ['closed', A, id, EmbeddedCloseReason.Programmatic]);
  assert.equal(urls.size, 0, 'every address is released');
  assert.equal(area.listening, 0);
});

test('two drops at once stay within the limit', async () => {
  const id = host.openEmbedded(A, pickOptions({ maxSelection: 2 }));
  const area = announce(new FakeElement('div'), id);
  drop(area, [file('1.jpg'), file('2.jpg')]);
  drop(area, [file('3.jpg'), file('4.jpg')]);
  await settle();
  assert.deepEqual(log, [['selected', A, id, ['1.jpg', '2.jpg']]]);
  assert.deepEqual([...urls], ['blob:1.jpg', 'blob:2.jpg']);
});

test('files that arrive after the picker closed are released', async () => {
  const id = host.openEmbedded(A, pickOptions());
  drop(announce(new FakeElement('div'), id), [file('1.jpg')]);
  host.closeEmbedded(A, id);
  await settle();
  assert.deepEqual(log, [['closed', A, id, EmbeddedCloseReason.Programmatic]]);
  assert.equal(urls.size, 0);
});

test('an area that is switched off, and a control inside it, open nothing', () => {
  const id = host.openEmbedded(A, pickOptions());
  const area = announce(new FakeElement('div', { [MEDIA_PICKER_INTERACTIVE_ATTR]: 'false' }), id);
  area.dispatchEvent(new Event('click'));
  assert.equal(drop(area, [file('1.jpg')]).defaultPrevented, false);
  area.setAttribute(MEDIA_PICKER_INTERACTIVE_ATTR, 'true');
  area.control = new FakeElement('button');
  area.dispatchEvent(new Event('click'));
  assert.equal(clicked, null);
  area.control = area;
  area.dispatchEvent(new Event('click'));
  assert.ok(clicked, 'the area itself may be a button');
  clicked = area.control = null;
  area.around = new FakeElement('a');
  area.dispatchEvent(new Event('click'));
  assert.ok(clicked, 'and may be inside a control');
});

test('an element moves from one picker to the next', async () => {
  const [first, second] = [host.openEmbedded(A, pickOptions()), host.openEmbedded(A, pickOptions())];
  const area = announce(new FakeElement('div'), first);
  announce(area, first);
  assert.equal(area.listening, 3, 'announced twice, bound once');
  announce(area, second);
  assert.equal(area.listening, 3);
  drop(area, [file('1.jpg')]);
  await settle();
  assert.deepEqual(log, [['selected', A, second, ['1.jpg']]]);
  announce(area, 0);
  assert.equal(area.listening, 0, 'bound to no picker');
});

test('photos are taken out again, by their own window only', async () => {
  const id = host.openEmbedded(A, pickOptions());
  const area = announce(new FakeElement('div'), id);
  drop(area, [file('1.jpg'), file('2.jpg')]);
  await settle();
  log.length = 0;
  assert.throws(() => host.deselectItems(B, id, ['web-1']), { code: S.NotFound });
  assert.throws(() => host.closeEmbedded(B, id), { code: S.NotFound });
  assert.throws(() => host.updateEmbedded(A, id + 1, pickOptions()), { code: S.NotFound });
  host.deselectItems(A, id, ['web-1', 'unknown']);
  assert.deepEqual(log, [['selected', A, id, ['2.jpg']]]);
  host.deselectItems(A, id, ['web-1']);
  assert.equal(log.length, 1, 'nothing changed, nothing said');
  assert.deepEqual([...urls], ['blob:2.jpg']);
});

test('a window that closes takes its pickers with it, and so does the host', () => {
  const [a, b] = [host.openEmbedded(A, pickOptions()), host.openEmbedded(B, pickOptions())];
  host.onSurfaceTeardown(A);
  assert.deepEqual(log, [['closed', A, a, EmbeddedCloseReason.HostDetached]]);
  host.dispose();
  assert.deepEqual(log[1], ['closed', B, b, EmbeddedCloseReason.HostDetached]);
  assert.equal(document.listening, 0);
});

test('without a document there is nothing to pick from', async () => {
  delete globalThis.document;
  const server = createMediaPickerHost({}, rt);
  assert.equal(server.capabilities().supportsPhotoPicker, false);
  await assert.rejects(server.pickMedia(A, pickOptions(), 1), { code: S.Unsupported });
});
