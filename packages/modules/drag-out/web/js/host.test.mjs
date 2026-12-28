import test from 'node:test';
import assert from 'node:assert/strict';
import { createDragOutHost, setActiveDragStartEvent } from './host.js';

function makeMockDataTransfer() {
  const data = new Map();
  const addedFiles = [];
  let dragImage = null;
  return {
    effectAllowed: 'uninitialized',
    dropEffect: 'none',
    setData(type, val) { data.set(type, val); },
    getData(type) { return data.get(type) ?? ''; },
    items: { add(file) { addedFiles.push(file); } },
    setDragImage(el, x, y) { dragImage = { el, x, y }; },
    _data: data,
    _files: addedFiles,
    _dragImage: () => dragImage,
  };
}

test('populates DataTransfer, validates URI/filename, cleans up on preview error, and resolves on dragend', async () => {
  const appended = [];
  let removed = false;
  globalThis.document = {
    body: { appendChild(el) { appended.push(el); } },
    createElement(tag) {
      return { tagName: tag.toUpperCase(), style: {}, textContent: '', remove() { removed = true; } };
    },
  };
  globalThis.window = new EventTarget();

  const sessionEvents = [];
  const host = createDragOutHost({ sessionChanged: (ev) => { sessionEvents.push(ev); return 0; } }, {});
  assert.equal(host.capabilities().supportsDragOut, true);
  assert.equal(host.capabilities().supportsCustomPreview, true);

  const target = new EventTarget();
  const dt = makeMockDataTransfer();
  setActiveDragStartEvent({ dataTransfer: dt, target });

  const pending = host.startDrag({
    items: [
      { kind: 1, mimeType: 'text/plain', text: 'Dragged text', filename: null, bytes: new Uint8Array(0) },
      { kind: 2, mimeType: 'text/uri-list', text: 'https://nativeview.org', filename: null, bytes: new Uint8Array(0) },
      { kind: 4, mimeType: 'image/png', text: null, filename: 'shot.png', bytes: new Uint8Array([137, 80, 78, 71]) },
    ],
    allowedOperations: 3,
    originX: 10,
    originY: 20,
    preview: {
      kind: 3, label: 'shot.png', mimeType: null, bytes: new Uint8Array(0),
      width: 0, height: 0, scaleFactor: 1, hotspotX: 12, hotspotY: 14, badgeCount: 3,
    },
  }, 1);

  assert.equal(dt.effectAllowed, 'copyMove');
  assert.equal(dt.getData('text/plain'), 'Dragged text');
  assert.equal(dt.getData('text/uri-list'), 'https://nativeview.org');
  assert.equal(dt._files.length, 1);
  assert.equal(dt._files[0].name, 'shot.png');
  assert.equal(dt._dragImage().x, 12);
  assert.equal(appended[0].textContent, 'shot.png (3)');

  target.dispatchEvent(Object.assign(new Event('dragend'), {
    dataTransfer: { dropEffect: 'copy' }, screenX: 120, screenY: 240,
  }));
  const result = await pending;
  assert.equal(result.accepted, true);
  assert.equal(result.operation, 1);
  assert.equal(removed, true);

  // Rejects bad filename with colon & disallowed URI scheme cleanly without hanging
  setActiveDragStartEvent({ dataTransfer: makeMockDataTransfer(), target });
  await assert.rejects(() => host.startDrag({
    items: [{ kind: 4, mimeType: 'image/png', text: null, filename: 'bad:name.png', bytes: new Uint8Array([1]) }],
    allowedOperations: 1, originX: 0, originY: 0, preview: null,
  }, 2));

  setActiveDragStartEvent({ dataTransfer: makeMockDataTransfer(), target });
  await assert.rejects(() => host.startDrag({
    items: [{ kind: 2, mimeType: 'text/uri-list', text: 'file:///etc/passwd', filename: null, bytes: new Uint8Array(0) }],
    allowedOperations: 1, originX: 0, originY: 0, preview: null,
  }, 3));

  setActiveDragStartEvent({ dataTransfer: makeMockDataTransfer(), target });
  await assert.rejects(() => host.startDrag({
    items: [{ kind: 3, mimeType: 'application/pdf', text: '/tmp/report.pdf', filename: 'report.pdf', bytes: new Uint8Array(0) }],
    allowedOperations: 1, originX: 0, originY: 0, preview: null,
  }, 5));

  const encodedDt = makeMockDataTransfer();
  setActiveDragStartEvent({ dataTransfer: encodedDt, target });
  const pendingEncoded = host.startDrag({
    items: [{ kind: 1, mimeType: 'text/plain', text: 'preview', filename: null, bytes: new Uint8Array(0) }],
    allowedOperations: 1, originX: 0, originY: 0,
    preview: { kind: 2, label: null, mimeType: 'image/png', bytes: new Uint8Array([137, 80, 78, 71]), width: 8, height: 8, scaleFactor: 1, hotspotX: 1, hotspotY: 1, badgeCount: 0 },
  }, 6);
  assert.equal(encodedDt._dragImage(), null);
  target.dispatchEvent(Object.assign(new Event('dragend'), { dataTransfer: { dropEffect: 'none' } }));
  await pendingEncoded;

  // Programmatic cancellation works cleanly
  setActiveDragStartEvent({ dataTransfer: makeMockDataTransfer(), target });
  const pending2 = host.startDrag({
    items: [{ kind: 1, mimeType: 'text/plain', text: 'Cancel me', filename: null, bytes: new Uint8Array(0) }],
    allowedOperations: 1, originX: 0, originY: 0, preview: null,
  }, 4);
  assert.equal(host.cancelDrag(), true);
  const res2 = await pending2;
  assert.equal(res2.cancelled, true);
  host.dispose?.();
});
