import assert from 'node:assert/strict';
import { test } from 'node:test';
import * as _nv from '@nativeview/host';
import { statusCodeFromError } from '../convert.ts';
import { HttpStatus, httpStatusError } from '../../web/js/fetch.js';

test('statusCodeFromError preserves WireCodecError, DirectError, HttpStatusError, and falls back to IoError', () => {
  assert.equal(statusCodeFromError(new _nv.WireCodecError('truncated', 'eof')), _nv.ModStatus.Codec);
  assert.equal(statusCodeFromError(new _nv.WireCodecError('invalidEnum', 'bad scheme')), _nv.ModStatus.Codec);
  assert.equal(statusCodeFromError(new _nv.DirectError(_nv.ModStatus.NotFound, 'missing')), _nv.ModStatus.NotFound);
  assert.equal(statusCodeFromError(httpStatusError(HttpStatus.PermissionDenied, 'blocked')), HttpStatus.PermissionDenied);
  assert.equal(statusCodeFromError(httpStatusError(HttpStatus.Codec, 'bad location')), _nv.ModStatus.Codec);
  assert.equal(statusCodeFromError(new Error('network reset')), _nv.ModStatus.IoError);
  assert.equal(HttpStatus.Ok, _nv.ModStatus.Ok);
  assert.equal(HttpStatus.Unsupported, _nv.ModStatus.Unsupported);
  assert.equal(HttpStatus.PermissionDenied, _nv.ModStatus.PermissionDenied);
  assert.equal(HttpStatus.InvalidArg, _nv.ModStatus.InvalidArg);
  assert.equal(HttpStatus.NotFound, _nv.ModStatus.NotFound);
  assert.equal(HttpStatus.Cancelled, _nv.ModStatus.Cancelled);
  assert.equal(HttpStatus.IoError, _nv.ModStatus.IoError);
  assert.equal(HttpStatus.Codec, _nv.ModStatus.Codec);
});
