import test from 'node:test';
import assert from 'node:assert/strict';
import * as _nv from '@nativeview/host';
import {
  SvgClient,
  SvgMethods,
  encodeSvgPictureInfoWire,
  parseSvgPictureHeader,
  validateSvgPictureBytes,
  renderSvgPictureToCanvas,
  resolveSvgPaintRgba,
  compileSvgMarkupCached,
  clearSvgMarkupCache,
  parseSvgTintInput,
  applyNvSvgProps,
  createNvSvg,
  SVG_OP_MOVE_TO,
  SVG_OP_LINE_TO,
  SVG_OP_CLOSE,
  SVG_OP_PAINT_PATH,
  SVG_PAINT_FILL,
  SVG_PAINT_FILL_CURRENT_COLOR,
  type NvSvgElement,
  type ReactLike,
} from '../index.ts';

function buildSimplePicture(): Uint8Array {
  const words = 19;
  const buf = new ArrayBuffer(words * 4);
  const dv = new DataView(buf);
  dv.setUint32(0, 4, true); // op_count
  dv.setUint32(4, 0x12345678, true); // hash_lo
  dv.setUint32(8, 0x9abcdef0, true); // hash_hi
  dv.setFloat32(12, 0, true); // vx
  dv.setFloat32(16, 0, true); // vy
  dv.setFloat32(20, 24, true); // vw
  dv.setFloat32(24, 24, true); // vh
  // MoveTo(2, 2)
  dv.setUint32(28, SVG_OP_MOVE_TO, true);
  dv.setFloat32(32, 2, true);
  dv.setFloat32(36, 2, true);
  // LineTo(22, 22)
  dv.setUint32(40, SVG_OP_LINE_TO, true);
  dv.setFloat32(44, 22, true);
  dv.setFloat32(48, 22, true);
  // Close
  dv.setUint32(52, SVG_OP_CLOSE, true);
  // PaintPath(fill | currentColor, alpha=255, 0, 0)
  dv.setUint32(56, SVG_OP_PAINT_PATH, true);
  dv.setUint32(60, SVG_PAINT_FILL | SVG_PAINT_FILL_CURRENT_COLOR, true);
  dv.setUint32(64, 0xff000000, true);
  dv.setUint32(68, 0, true);
  dv.setFloat32(72, 0, true);
  return new Uint8Array(buf);
}

function makeMockTransport(compiled: Uint8Array): {
  transport: _nv.NvServiceTransport;
  parseCalls: () => number;
} {
  let calls = 0;
  const transport: _nv.NvServiceTransport = {
    verifySchema(serviceId, schemaHash) {
      if (serviceId !== SvgClient.SERVICE_ID || !schemaHash.equals(SvgClient.SCHEMA_HASH)) {
        throw new _nv.DirectError(_nv.ModStatus.SchemaMismatch, 'schema mismatch');
      }
    },
    invokeSync(serviceId, methodId, request) {
      if (serviceId !== SvgClient.SERVICE_ID) {
        throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
      }
      if (methodId === SvgMethods.parseMarkup || methodId === SvgMethods.parseMarkupBytes) {
        calls++;
        const src = _nv.decodeUtf8Strict(request);
        if (!src.includes('<svg')) {
          throw new _nv.DirectError(_nv.ModStatus.InvalidArg, 'invalid svg');
        }
        return compiled;
      }
      if (methodId === SvgMethods.inspectPicture) {
        const hdr = parseSvgPictureHeader(request);
        if (!hdr) throw new _nv.DirectError(_nv.ModStatus.Codec, 'invalid picture');
        const w = new _nv.WireWriter();
        encodeSvgPictureInfoWire(w, {
          viewBoxX: hdr.viewBoxX,
          viewBoxY: hdr.viewBoxY,
          viewBoxW: hdr.viewBoxW,
          viewBoxH: hdr.viewBoxH,
          opCount: hdr.opCount,
          wordCount: request.byteLength >>> 2,
          hashLo: hdr.hashLo,
          hashHi: hdr.hashHi,
        });
        return w.toBytes();
      }
      if (methodId === SvgMethods.validatePicture) {
        const w = new _nv.WireWriter();
        w.putBool(validateSvgPictureBytes(request));
        return w.toBytes();
      }
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown method ${methodId}`);
    },
    invokeAsync(serviceId, methodId, request) {
      return Promise.resolve(transport.invokeSync(serviceId, methodId, request));
    },
    events() {
      return {
        async *[Symbol.asyncIterator]() {},
      };
    },
  };
  return { transport, parseCalls: () => calls };
}

test('@nativeview/svg: roundtrips SvgClient over transport and caches compiled markup', () => {
    clearSvgMarkupCache();
    const compiled = buildSimplePicture();
    const { transport, parseCalls } = makeMockTransport(compiled);
    const client = SvgClient.fromTransport(transport);

    const parsed = client.parseMarkup('<svg viewBox="0 0 24 24"></svg>');
    assert.deepEqual(parsed, compiled);
    assert.equal(client.validatePicture(compiled), true);
    assert.equal(client.validatePicture(new Uint8Array([1, 2, 3])), false);

    const info = client.inspectPicture(compiled);
    assert.equal(info.viewBoxW, 24);
    assert.equal(info.viewBoxH, 24);
    assert.equal(info.opCount, 4);
    assert.equal(info.wordCount, 19);

    const c1 = compileSvgMarkupCached('<svg viewBox="0 0 24 24"><path d="M0 0"/></svg>', client);
    const c2 = compileSvgMarkupCached('<svg viewBox="0 0 24 24"><path d="M0 0"/></svg>', client);
    assert.equal(c1, c2);
    assert.equal(parseCalls(), 2); // 1 direct + 1 cached
  });

test('@nativeview/svg: renders flat nv.res.svg_picture ops onto Canvas2D with tint, fit, and opacity', () => {
    const compiled = buildSimplePicture();
    const ops: string[] = [];
    const ctx = {
      globalAlpha: 1,
      fillStyle: '',
      strokeStyle: '',
      lineWidth: 1,
      lineCap: 'round',
      lineJoin: 'round',
      lineDashOffset: 0,
      save: () => ops.push('save'),
      restore: () => ops.push('restore'),
      beginPath: () => ops.push('beginPath'),
      rect: () => ops.push('rect'),
      clip: () => ops.push('clip'),
      translate: () => ops.push('translate'),
      scale: () => ops.push('scale'),
      moveTo: () => ops.push('moveTo'),
      lineTo: () => ops.push('lineTo'),
      quadraticCurveTo: () => ops.push('quadTo'),
      bezierCurveTo: () => ops.push('cubicTo'),
      closePath: () => ops.push('closePath'),
      fill: (rule: string) => ops.push(`fill:${rule}:${ctx.fillStyle}`),
      stroke: () => ops.push('stroke'),
      setLineDash: () => {},
    } as unknown as CanvasRenderingContext2D;

    const tint = parseSvgTintInput('#22c55e');
    assert.equal(tint, 0xff5ec522);
    assert.equal(resolveSvgPaintRgba(0xff000000, true, tint), 0xff5ec522);

    const ok = renderSvgPictureToCanvas(ctx, compiled, 48, 48, {
      fit: 'contain',
      tintRgba: tint,
      opacity: 0.8,
      mirrorHorizontal: true,
    });
    assert.equal(ok, true);
    assert.ok(ops.includes('moveTo'));
    assert.ok(ops.includes('lineTo'));
    assert.ok(ops.includes('closePath'));
    assert.ok(ops.some((o) => o.startsWith('fill:nonzero:rgba(34,197,94,1)')));
    assert.equal(renderSvgPictureToCanvas(ctx, new Uint8Array([1, 2, 3]), 48, 48), false);
  });

test('@nativeview/svg: applies props cleanly in createNvSvg React wrapper', () => {
    const compiled = buildSimplePicture();
    const fakeEl: Partial<NvSvgElement> = {};
    let effectFn: (() => void | (() => void)) | null = null;
    const react: ReactLike<{ type: string; props: Record<string, unknown> | null }> = {
      createElement: (type, props) => ({ type, props }),
      useEffect: (fn) => {
        effectFn = fn;
      },
      useRef: <T,>(initial: T) => ({ current: fakeEl as unknown as T ?? initial }),
    };

    const NvSvg = createNvSvg(react);
    const el = NvSvg({
      picture: compiled,
      fit: 'cover',
      tint: '#ff0000',
      opacity: 0.5,
      mirrorDirectional: true,
      ariaLabel: 'Logo',
    });
    assert.equal(el.type, 'nv-svg');
    assert.equal(el.props?.['aria-label'], 'Logo');
    assert.ok(effectFn !== null);
    (effectFn as () => void)();
    assert.equal(fakeEl.picture, compiled);
    assert.equal(fakeEl.fit, 'cover');
    assert.equal(fakeEl.tint, '#ff0000');
    assert.equal(fakeEl.opacity, 0.5);
    assert.equal(fakeEl.mirrorDirectional, true);

    applyNvSvgProps(fakeEl as NvSvgElement, { opacity: 1 });
    assert.equal(fakeEl.opacity, 1);
  });
