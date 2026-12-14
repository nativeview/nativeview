// `validate.js` against the rules of `nativeview_notifications::validate` (`src/validate.rs`):
// identifiers, the shared URI policy, attachments, actions, data, triggers, push config, and the
// sanitizers applied to untrusted Service Worker payloads (run by `web_host_js_typecheck` and
// `node --test`).
import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';

import { action, cleanup, hasCode, installStubNotification, makeHost, rt, sampleReq, setGlobal } from './fixtures.mjs';
import { NvNotificationsPolicy as P } from './nv_notifications_policy.generated.js';
import { base64UrlToBytes, decodeVapidKey } from './push.js';
import {
  bodyText,
  boundedData,
  hasVisibleContent,
  isIdentifier,
  isValidAttachment,
  isValidTrigger,
  isValidUri,
  pushConfigError,
  replyTextOf,
  requestError,
  singleLine,
} from './validate.js';

afterEach(cleanup);

const att = (uri, mimeType = null, kind = 0) => ({ uri, kind, mimeType });
const trigger = (kind, overrides = {}) => ({ kind, valueI64: 60n, hour: 9, minute: 30, weekday: 1, repeats: false, exact: false, ...overrides });

test('identifiers reject whitespace, controls, Bidi, zero-width characters, and over-long values', () => {
  for (const ok of ['a', 'order-42', '日本', 'emoji-😀', 'x'.repeat(P.maxNotificationIdBytes)]) {
    assert.equal(isIdentifier(ok, P.maxNotificationIdBytes), true, ok);
  }
  for (const bad of ['', ' a', 'a b', 'a\tb', 'a\u0000', 'a\u007F', 'a\u0085', 'a\u00A0b', 'a\u200Bb', 'a\u200Eb', 'a\u202Eb', 'a\u2066', 'a\u2028', 'a\uFEFF', 'a\u3000', 'é'.repeat(P.maxNotificationIdBytes / 2 + 1), 42, null]) {
    assert.equal(isIdentifier(bad, P.maxNotificationIdBytes), false, JSON.stringify(bad));
  }
});

test('the URI policy rejects forbidden schemes (any case), edge whitespace, and invisible characters', () => {
  for (const ok of ['/orders/42', 'https://example.test/x?y#z', 'myapp://orders/7', 'mailto:a@b.test', 'relative/path']) {
    assert.equal(isValidUri(ok, P.maxNotificationUrlBytes), true, ok);
  }
  for (const bad of [
    '',
    'javascript:alert(1)',
    'JavaScript:alert(1)',
    'vbscript:x',
    'DATA:text/html,x',
    ' javascript:alert(1)',
    '\u00A0vbscript:x',
    '/path ',
    '/a\u0000b',
    '/a\u200Bb',
    '/a\u202Eb',
    '\u200B',
    'h'.repeat(P.maxNotificationUrlBytes + 1),
  ]) {
    assert.equal(isValidUri(bad, P.maxNotificationUrlBytes), false, JSON.stringify(bad));
  }
});

test('attachments need an allowed scheme with a real target and a bounded, visible MIME type', () => {
  for (const ok of [att('https://cdn.test/a.png'), att('file:///tmp/a.png', 'image/png'), att('asset://images/a.png'), att('https://cdn.test', 'image/webp')]) {
    assert.equal(isValidAttachment(ok), true, ok.uri);
  }
  for (const bad of [
    att('http://cdn.test/a.png'),
    att('data:image/png;base64,AAAA'),
    att('blob:https://app.test/uuid'),
    att('img/a.png'),
    att('https:///a.png'),
    att('https://?q'),
    att('file:///'),
    att('asset://'),
    att('https://cdn.test/a.png', ''),
    att('https://cdn.test/a.png', ' '),
    att('https://cdn.test/a.png', 'image/\u200Bpng'),
    att('https://cdn.test/a.png', 'm'.repeat(P.maxNotificationMimeTypeBytes + 1)),
  ]) {
    assert.equal(isValidAttachment(bad), false, JSON.stringify(bad));
  }
});

test('triggers require integer, in-range clock fields and Rust delay rules', () => {
  assert.equal(isValidTrigger(trigger(3)), true);
  assert.equal(isValidTrigger(trigger(4, { weekday: 7, hour: 23, minute: 59 })), true);
  for (const bad of [
    trigger(3, { hour: 9.5 }),
    trigger(3, { hour: -1 }),
    trigger(3, { minute: Number.NaN }),
    trigger(4, { weekday: 1.5 }),
    trigger(4, { weekday: -1 }),
    trigger(1, { valueI64: 5 }),
    trigger(1, { valueI64: 0n }),
    trigger(1, { valueI64: 59n, repeats: true }),
    trigger(2, { valueI64: 1n, repeats: true }),
    trigger(7),
  ]) {
    assert.equal(isValidTrigger(bad), false, JSON.stringify(bad, (_, v) => (typeof v === 'bigint' ? `${v}n` : v)));
  }
});

test('requestError mirrors validate_notification_request field by field', () => {
  assert.equal(requestError(sampleReq('ok', { url: '/x', attachments: [att('https://cdn.test/a.png')] })), null);
  const cases = {
    id: { id: 'has space' },
    title: { title: ' \u200B ' },
    titleNul: { title: 'a\u0000' },
    body: { body: 'b'.repeat(P.maxNotificationBodyBytes + 1) },
    subtitle: { subtitle: 'a\u0000' },
    tag: { tag: 'a\u202Eb' },
    channel: { channelId: 'ch 1' },
    url: { url: ' javascript:alert(1)' },
    trigger: { trigger: trigger(3, { hour: 24 }) },
    buttonPlaceholder: { actions: [action('a', 'A', { inputPlaceholder: 'Say' })] },
    buttonSubmit: { actions: [action('a', 'A', { submitLabel: 'Send' })] },
    textInputNul: { actions: [action('a', 'A', { kind: 1, inputPlaceholder: 'x\u0000' })] },
    labelInvisible: { actions: [action('a', '\u200B')] },
    actionId: { actions: [action('a b', 'A')] },
    duplicate: { actions: [action('a', 'A'), action('a', 'B')] },
    tooManyAttachments: { attachments: Array.from({ length: P.maxNotificationAttachments + 1 }, () => att('https://cdn.test/a.png')) },
    attachment: { attachments: [att('javascript:alert(1)')] },
    dataKey: { data: [{ key: 'k k', value: 'v' }] },
    dataValue: { data: [{ key: 'k', value: 'v\u0000' }] },
    dataCount: { data: Array.from({ length: P.maxNotificationDataEntries + 1 }, (_, i) => ({ key: `k${i}`, value: '' })) },
  };
  for (const [name, overrides] of Object.entries(cases)) {
    assert.notEqual(requestError(sampleReq('id', overrides)), null, name);
  }
  // Text inputs may carry placeholder / submit labels.
  assert.equal(requestError(sampleReq('id', { actions: [action('r', 'Reply', { kind: 1, inputPlaceholder: 'Say', submitLabel: 'Send' })] })), null);

  // Live notification validation.
  const validLive = {
    phase: 0,
    rev: 1n,
    compactLabel: '65%',
    progress: { value: 0.65, accentRgba: null, segments: [], milestones: [{ position: 0.5, colorRgba: null }], fillByProgress: null, icons: null },
    timer: null,
    staleAfterEpochS: null,
    dismissAfterEpochS: null,
    kind: 'download',
    stateBytes: new Uint8Array(0),
  };
  assert.equal(requestError(sampleReq('live-ok', { live: validLive })), null);
  assert.notEqual(requestError(sampleReq('live-bad-phase', { live: { ...validLive, phase: 9 } })), null);
  assert.notEqual(requestError(sampleReq('live-bad-val', { live: { ...validLive, progress: { ...validLive.progress, value: 1.5 } } })), null);
  assert.notEqual(requestError(sampleReq('live-bad-label', { live: { ...validLive, compactLabel: 'x'.repeat(P.maxNotificationLiveCompactLabelBytes + 1) } })), null);
  assert.notEqual(requestError(sampleReq('live-bad-state', { live: { ...validLive, stateBytes: new Uint8Array(P.maxNotificationLiveStateBytes + 1) } })), null);
});

test('the host rejects invalid requests (trigger included) before checking permission', () => {
  installStubNotification('denied');
  const host = makeHost(undefined);
  assert.throws(() => host.scheduleOrShow(sampleReq('t', { trigger: trigger(3, { hour: 1.5 }) })), hasCode(rt.InvalidArg));
  assert.throws(() => host.scheduleOrShow(sampleReq('u', { url: 'javascript:alert(1)' })), hasCode(rt.InvalidArg));
  assert.throws(() => host.scheduleOrShow(sampleReq('valid')), hasCode(rt.PermissionDenied));
  assert.throws(() => host.cancelNotification('a b'), hasCode(rt.InvalidArg));
  assert.throws(() => host.cancelNotification('a\u200B'), hasCode(rt.InvalidArg));
});

test('push config: VAPID keys and Service Worker paths follow validate_push_register_config', async () => {
  const cfg = (vapidPublicKey, serviceWorkerPath = null) => ({ vapidPublicKey, serviceWorkerPath, requestProvisional: false });
  assert.equal(pushConfigError(cfg('BAAA')), null);
  assert.equal(pushConfigError(cfg('BAAA', '/sw.js')), null);
  for (const bad of [cfg(''), cfg(' '), cfg('a\u0000'), cfg('k'.repeat(P.maxNotificationPushTokenBytes + 1)), cfg('BAAA', ''), cfg('BAAA', ' '), cfg('BAAA', ' /sw.js'), cfg('BAAA', 'javascript:x'), cfg('BAAA', '/sw\u202E.js')]) {
    assert.notEqual(pushConfigError(bad), null, JSON.stringify(bad));
  }
  setGlobalPushStack();
  const host = makeHost(undefined);
  await assert.rejects(() => host.registerPush(cfg('BAAA', ' /sw.js')), hasCode(rt.InvalidArg));
  // Keys are never trimmed: surrounding whitespace is malformed, not tolerated.
  const key = 'B'.padEnd(87, 'A');
  assert.equal(decodeVapidKey(` ${key}`), null);
  assert.equal(decodeVapidKey(`${key}\n`), null);
});

test('base64url padding must complete the final quantum', () => {
  assert.deepEqual([...base64UrlToBytes('AQ==')], [1]);
  assert.deepEqual([...base64UrlToBytes('AQI=')], [1, 2]);
  assert.deepEqual([...base64UrlToBytes('AQ')], [1]);
  for (const bad of ['AQ=', 'AQ===', 'AQID=', 'AQIDBA=', '=', 'A=QI']) assert.equal(base64UrlToBytes(bad), null, bad);
});

test('untrusted text sanitizers strip controls / Bidi but keep emoji joiners', () => {
  assert.equal(singleLine('a\u0007b\u202Ec\u0085d\u2028e', 100), 'abcde');
  assert.equal(singleLine('line\nbreak', 100), 'linebreak');
  assert.equal(bodyText('line\nbreak\tx\u0000', 100), 'line\nbreak\tx');
  assert.equal(singleLine('\u200B\u200E', 100), null);
  assert.equal(singleLine('👨\u200D👩\u200D👧', 100), '👨\u200D👩\u200D👧');
  assert.equal(singleLine('€€€', 7), '€€');
  assert.equal(hasVisibleContent('\u00A0\u3000\uFEFF'), false);
});

test('boundedData skips invalid keys and survives BigInt / cyclic values', () => {
  const cyclic = {};
  cyclic.self = cyclic;
  assert.deepEqual(boundedData({ ok: 'v', 'bad key': 'x', big: 10n, loop: cyclic, num: 3, obj: { a: 1 }, nul: null }), [
    { key: 'ok', value: 'v' },
    { key: 'big', value: '' },
    { key: 'loop', value: '' },
    { key: 'num', value: '3' },
    { key: 'obj', value: '{"a":1}' },
    { key: 'nul', value: '' },
  ]);
  assert.deepEqual(boundedData([{ key: 'k', value: 'a\u0000b' }, 'junk', null]), [{ key: 'k', value: 'ab' }]);
  assert.deepEqual(boundedData('nope'), []);
});

function setGlobalPushStack() {
  installStubNotification('granted');
  // registerPush validates before touching the Service Worker; a bare stand-in suffices.
  setGlobal('PushManager', function PushManager() {});
  const container = { addEventListener() {}, removeEventListener() {}, startMessages() {}, getRegistration: async () => undefined, ready: new Promise(() => {}) };
  setGlobal('navigator', { serviceWorker: container });
}

test('truncation cuts on a code point boundary, keeps real U+FFFD and U+FEFF, and normalizes lone surrogates', () => {
  const max = P.maxNotificationReplyBytes;
  const utf8 = (s) => new TextEncoder().encode(s).length;
  // A U+FFFD the user typed survives both below the cap and right at a cut.
  assert.equal(replyTextOf('ok �'), 'ok �');
  assert.equal(replyTextOf(`${'a'.repeat(max - 3)}�é`), `${'a'.repeat(max - 3)}�`);
  // A cut inside a 2-byte / 4-byte sequence backs up to the lead byte.
  assert.equal(replyTextOf(`${'a'.repeat(max - 1)}é`), 'a'.repeat(max - 1));
  assert.equal(replyTextOf(`${'a'.repeat(max - 2)}\u{1F600}`), 'a'.repeat(max - 2));
  assert.ok(utf8(replyTextOf('\u{1F600}'.repeat(max))) <= max);
  // Lone surrogates (invalid in a Rust `String`) become U+FFFD below the cap too.
  assert.equal(replyTextOf('a\uD800b'), 'a�b');
  assert.equal(replyTextOf('\uDC00'), '�');
  assert.equal(singleLine('x\uD83D', 16), 'x�');
  // A leading U+FEFF is text, not a byte order mark.
  assert.equal(replyTextOf('﻿hi'), '﻿hi');
  const body = P.maxNotificationBodyBytes;
  assert.equal(bodyText(`﻿${'b'.repeat(body)}`, body), `﻿${'b'.repeat(body - 3)}`);
});
