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
  applyMorphologyRgba,
  applyBlurRgba,
  applyShadowSpreadRgba,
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
  SVG_OP_PUSH_LAYER,
  SVG_OP_POP_LAYER,
  SVG_OP_SET_LAYER_MORPHOLOGY,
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

function buildWordsPicture(opCount: number, body: number[]): Uint8Array {
  const words = [opCount, 0x1, 0x2, 0, 0, 0x41c00000, 0x41c00000, ...body];
  const buf = new ArrayBuffer(words.length * 4);
  const dv = new DataView(buf);
  for (let i = 0; i < words.length; i++) dv.setUint32(i * 4, words[i]! >>> 0, true);
  return new Uint8Array(buf);
}

function f32Bits(v: number): number {
  const b = new ArrayBuffer(4);
  const dv = new DataView(b);
  dv.setFloat32(0, v, true);
  return dv.getUint32(0, true);
}

test('@nativeview/svg: validates and renders SetLayerMorphology (erode, dilate, anisotropic, signed spread, 128px limit)', () => {
  const makeMorphStream = (op: number, rx: number, ry: number, spread: number, shadowColor: number) => {
    const hasSh = ((shadowColor >>> 24) & 0xff) !== 0;
    return buildWordsPicture(7, [
      SVG_OP_SET_LAYER_MORPHOLOGY, op, f32Bits(rx), f32Bits(ry), f32Bits(spread),
      SVG_OP_PUSH_LAYER, f32Bits(1), f32Bits(0), f32Bits(0), f32Bits(hasSh ? 2 : 0), f32Bits(hasSh ? 1 : 0), shadowColor,
      SVG_OP_MOVE_TO, f32Bits(2), f32Bits(2),
      SVG_OP_LINE_TO, f32Bits(20), f32Bits(20),
      SVG_OP_CLOSE,
      SVG_OP_PAINT_PATH, SVG_PAINT_FILL, 0xff0000ff, 0, f32Bits(0),
      SVG_OP_POP_LAYER,
    ]);
  };

  // Canonical 128px limit: 64, 65, 128 valid; 129 rejected.
  for (const r of [1.5, 64, 65, 128]) {
    assert.equal(validateSvgPictureBytes(makeMorphStream(1, r, r, 0, 0)), true, `dilate r=${r} valid`);
    assert.equal(validateSvgPictureBytes(makeMorphStream(0, r, r, 0, 0)), true, `erode r=${r} valid`);
  }
  assert.equal(validateSvgPictureBytes(makeMorphStream(0, 0, 0, 3, 0x80000000)), true);
  assert.equal(validateSvgPictureBytes(makeMorphStream(0, 0, 0, -2, 0x80000000)), true);
  assert.equal(validateSvgPictureBytes(makeMorphStream(1, 129, 1, 0, 0)), false, 'radius 129 rejected');
  assert.equal(validateSvgPictureBytes(makeMorphStream(0, 0, 0, 129, 0x80000000)), false, 'spread 129 rejected');
  assert.equal(validateSvgPictureBytes(makeMorphStream(2, 1, 1, 0, 0)), false);
  assert.equal(validateSvgPictureBytes(makeMorphStream(0, 0, 0, 0, 0)), false);
  assert.equal(validateSvgPictureBytes(makeMorphStream(0, 0, 0, 2, 0)), false);
  // Zero-alpha shadow color with nonzero RGB (`0x00ffffff`) must be rejected even with 0 offsets/sigma.
  assert.equal(validateSvgPictureBytes(makeMorphStream(1, 2, 2, 0, 0x00ffffff)), false, '0x00ffffff rejected');
  assert.equal(
    validateSvgPictureBytes(buildWordsPicture(1, [SVG_OP_SET_LAYER_MORPHOLOGY, 1, f32Bits(2), f32Bits(2), f32Bits(0)])),
    false,
  );

  // Real pixel assertions: erosion shrinks, dilation expands, anisotropic rx!=ry expands per-axis,
  // and positive/negative shadowSpread expands/shrinks shadow alpha footprint.
  const makeBox = (w: number, h: number, x0: number, y0: number, x1: number, y1: number) => {
    const buf = new Uint8ClampedArray(w * h * 4);
    for (let y = y0; y <= y1; y++) for (let x = x0; x <= x1; x++) {
      const o = (y * w + x) * 4; buf[o] = 255; buf[o + 3] = 255;
    }
    return buf;
  };
  const countOpaque = (buf: Uint8ClampedArray) => {
    let n = 0; for (let i = 3; i < buf.length; i += 4) if (buf[i]! > 0) n++; return n;
  };

  // Erosion: 7x7 square eroded by r=1 shrinks to 5x5 (25 pixels).
  const eroded = makeBox(20, 20, 6, 6, 12, 12);
  applyMorphologyRgba(eroded, 20, 20, false, 1, 1);
  assert.equal(countOpaque(eroded), 25, '7x7 eroded by 1 must be 5x5');
  assert.equal(eroded[(6 * 20 + 6) * 4 + 3], 0, 'outer border eroded away');
  assert.equal(eroded[(9 * 20 + 9) * 4 + 3], 255, 'center preserved');

  // Dilation: 3x3 square dilated by r=1 expands to 5x5 (25 pixels).
  const dilated = makeBox(20, 20, 8, 8, 10, 10);
  applyMorphologyRgba(dilated, 20, 20, true, 1, 1);
  assert.equal(countOpaque(dilated), 25, '3x3 dilated by 1 must be 5x5');
  assert.equal(dilated[(7 * 20 + 7) * 4 + 3], 255, 'dilated corner opaque');

  // Anisotropic dilation: 3x3 dilated by (rx=3, ry=1) => 9x5 = 45 pixels.
  const aniso = makeBox(20, 20, 8, 8, 10, 10);
  applyMorphologyRgba(aniso, 20, 20, true, 3, 1);
  assert.equal(countOpaque(aniso), 45, '3x3 dilated by (3,1) must be 9x5');
  assert.equal(aniso[(9 * 20 + 5) * 4 + 3], 255, 'x-axis expanded by 3');
  assert.equal(aniso[(6 * 20 + 9) * 4 + 3], 0, 'y-axis only expanded by 1');

  // Signed shadow spread: positive (+2) expands shadow footprint, negative (-1) shrinks it relative to 0.
  const shZero = makeBox(24, 24, 8, 8, 14, 14);
  const shPos = makeBox(24, 24, 8, 8, 14, 14);
  const shNeg = makeBox(24, 24, 8, 8, 14, 14);
  applyShadowSpreadRgba(shZero, 24, 24, 4, 0, 0, 0, 0x80000000);
  applyShadowSpreadRgba(shPos, 24, 24, 4, 0, 2, 0, 0x80000000);
  applyShadowSpreadRgba(shNeg, 24, 24, 4, 0, -1, 0, 0x80000000);
  assert.ok(countOpaque(shPos) > countOpaque(shZero), 'positive shadowSpread must expand shadow footprint');
  assert.ok(countOpaque(shNeg) < countOpaque(shZero), 'negative shadowSpread must shrink shadow footprint');
  assert.equal(shPos[(11 * 24 + 20) * 4 + 3]! > 0, true, 'positive spread reaches x=20');
  assert.equal(shNeg[(11 * 24 + 18) * 4 + 3], 0, 'negative spread shrinks shadow right edge');

  // Combined foreground blur + signed shadow spread (canonical order: fg blur BEFORE spread).
  const blurPos = makeBox(28, 28, 10, 10, 16, 16);
  const blurNeg = makeBox(28, 28, 10, 10, 16, 16);
  applyBlurRgba(blurPos, 28, 28, 1.0);
  applyBlurRgba(blurNeg, 28, 28, 1.0);
  applyShadowSpreadRgba(blurPos, 28, 28, 4, 0, 2, 1.0, 0x80000000);
  applyShadowSpreadRgba(blurNeg, 28, 28, 4, 0, -2, 1.0, 0x80000000);
  assert.ok(countOpaque(blurPos) > countOpaque(blurNeg), 'fg blur + positive spread exceeds fg blur + negative spread');

  // DPR-2 transformed end-to-end render: offscreen allocates 2x device pixels and restores caller CTM (not identity).
  const callerCtm = { a: 2, b: 0, c: 0, d: 2, e: 12, f: 8 } as DOMMatrix;
  let restoredCtm: DOMMatrix | null = null;
  let offDims: [number, number] = [0, 0];
  let drawArgs: number[] = [];
  const offData = makeBox(96, 96, 20, 20, 40, 40);
  const fakeOff = {
    width: 96,
    height: 96,
    getContext: () => ({
      save: () => {}, restore: () => {}, scale: () => {}, translate: () => {},
      beginPath: () => {}, moveTo: () => {}, lineTo: () => {}, closePath: () => {}, fill: () => {}, stroke: () => {}, setLineDash: () => {},
      getImageData: () => ({ data: offData }),
      putImageData: () => {},
    } as unknown as CanvasRenderingContext2D),
  };
  const rootCtx = {
    globalAlpha: 1, fillStyle: '', strokeStyle: '', lineWidth: 1, lineCap: 'round', lineJoin: 'round', lineDashOffset: 0,
    getTransform: () => callerCtm,
    setTransform: (m: DOMMatrix) => { restoredCtm = m; },
    save: () => {}, restore: () => {}, beginPath: () => {}, rect: () => {}, clip: () => {}, translate: () => {}, scale: () => {},
    drawImage: (_src: unknown, x: number, y: number, w: number, h: number) => { drawArgs = [x, y, w, h]; },
  } as unknown as CanvasRenderingContext2D;
  assert.equal(
    renderSvgPictureToCanvas(rootCtx, makeMorphStream(1, 2, 2, 0, 0), 48, 48, {
      createOffscreenCanvas: (w, h) => { offDims = [w, h]; return fakeOff; },
    }),
    true,
  );
  assert.deepEqual(offDims, [96, 96], 'DPR-2 must allocate 96x96 device-resolution offscreen canvas');
  assert.equal(restoredCtm, callerCtm, 'PopLayer must restore caller CTM (not identity)');
  assert.deepEqual(drawArgs, [0, 0, 48, 48], 'drawImage must composite device buffer into logical 48x48 box');

  // 2-level nested filtered layers with caller translation, DPR 2, and mirroring:
  // inner layer restores outer offscreen device-scale `(2,0,0,2,0,0)` (no root translation / double mirror);
  // outer layer restores root `callerCtm`.
  const nestedPic = buildWordsPicture(10, [
    SVG_OP_SET_LAYER_MORPHOLOGY, 1, f32Bits(1), f32Bits(1), f32Bits(0),
    SVG_OP_PUSH_LAYER, f32Bits(1), f32Bits(0), f32Bits(0), f32Bits(0), f32Bits(0), 0,
    SVG_OP_SET_LAYER_MORPHOLOGY, 0, f32Bits(1), f32Bits(1), f32Bits(0),
    SVG_OP_PUSH_LAYER, f32Bits(1), f32Bits(0), f32Bits(0), f32Bits(0), f32Bits(0), 0,
    SVG_OP_MOVE_TO, f32Bits(2), f32Bits(2),
    SVG_OP_LINE_TO, f32Bits(20), f32Bits(20),
    SVG_OP_CLOSE,
    SVG_OP_PAINT_PATH, SVG_PAINT_FILL, 0xff0000ff, 0, f32Bits(0),
    SVG_OP_POP_LAYER,
    SVG_OP_POP_LAYER,
  ]);
  const setTransforms: Array<unknown[]> = [];
  const offContexts: Array<{ setTransformArgs: unknown[][]; drawCalls: number[][] }> = [];
  const rootTransforms: unknown[][] = [];
  const nestedRoot = {
    globalAlpha: 1, fillStyle: '', strokeStyle: '', lineWidth: 1, lineCap: 'round', lineJoin: 'round', lineDashOffset: 0,
    getTransform: () => callerCtm,
    setTransform: (...args: unknown[]) => { rootTransforms.push(args); },
    save: () => {}, restore: () => {}, beginPath: () => {}, rect: () => {}, clip: () => {}, translate: () => {}, scale: () => {},
    drawImage: () => {},
  } as unknown as CanvasRenderingContext2D;
  assert.equal(
    renderSvgPictureToCanvas(nestedRoot, nestedPic, 48, 48, {
      mirrorHorizontal: true,
      createOffscreenCanvas: (w, h) => {
        const rec = { setTransformArgs: [] as unknown[][], drawCalls: [] as number[][] };
        offContexts.push(rec);
        const buf = new Uint8ClampedArray(w * h * 4);
        return {
          width: w, height: h,
          getContext: () => ({
            save: () => {}, restore: () => {}, scale: () => {}, translate: () => {},
            beginPath: () => {}, moveTo: () => {}, lineTo: () => {}, closePath: () => {}, fill: () => {}, stroke: () => {}, setLineDash: () => {},
            setTransform: (...args: unknown[]) => { rec.setTransformArgs.push(args); setTransforms.push(args); },
            drawImage: (_s: unknown, x: number, y: number, dw: number, dh: number) => { rec.drawCalls.push([x, y, dw, dh]); },
            getImageData: () => ({ data: buf }),
            putImageData: () => {},
          } as unknown as CanvasRenderingContext2D),
        };
      },
    }),
    true,
  );
  assert.equal(offContexts.length, 2, '2 nested offscreen canvases allocated');
  assert.deepEqual(offContexts[0]!.setTransformArgs, [[2, 0, 0, 2, 0, 0]], 'inner layer restores outer offscreen scale without root translation or double-mirror');
  assert.deepEqual(offContexts[0]!.drawCalls, [[0, 0, 48, 48]]);
  assert.equal(rootTransforms[0]![0], callerCtm, 'outer layer restores root callerCtm');

  // >4096px capped offscreen buffer (3000x1000 @ DPR 2 => 6000x2000 capped to 4096x2000):
  // actualSx = 4096/3000 = 1.3653, actualSy = 2.0; verify BOTH H and V pixel footprints scale proportionally
  // across morphology, foreground blur, and shadow spread/blur.
  const buildVbPic = (vw: number, vh: number, opCount: number, body: number[]) => {
    const words = [opCount, 1, 2, 0, 0, f32Bits(vw), f32Bits(vh), ...body];
    const buf = new ArrayBuffer(words.length * 4), dv = new DataView(buf);
    for (let i = 0; i < words.length; i++) dv.setUint32(i * 4, words[i]! >>> 0, true);
    return new Uint8Array(buf);
  };
  const spanOf = (buf: Uint8ClampedArray, w: number, h: number) => {
    let minX = w, maxX = -1, minY = h, maxY = -1;
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
      if (buf[(y * w + x) * 4 + 3]! > 0) {
        if (x < minX) minX = x; if (x > maxX) maxX = x;
        if (y < minY) minY = y; if (y > maxY) maxY = y;
      }
    }
    return { xSpan: maxX - minX + 1, ySpan: maxY - minY + 1 };
  };
  const runCappedPixel = (pic: Uint8Array) => {
    let dims: [number, number] = [0, 0], draw: number[] = [];
    const scales: Array<[number, number]> = [];
    const buf = makeBox(64, 64, 32, 32, 32, 32); // 1x1 center pixel
    const root = {
      globalAlpha: 1, fillStyle: '', strokeStyle: '', lineWidth: 1, lineCap: 'round', lineJoin: 'round', lineDashOffset: 0,
      getTransform: () => ({ a: 2, b: 0, c: 0, d: 2, e: 0, f: 0 } as DOMMatrix),
      setTransform: () => {},
      save: () => {}, restore: () => {}, beginPath: () => {}, rect: () => {}, clip: () => {}, translate: () => {}, scale: () => {},
      drawImage: (_s: unknown, x: number, y: number, w: number, h: number) => { draw = [x, y, w, h]; },
    } as unknown as CanvasRenderingContext2D;
    const ok = renderSvgPictureToCanvas(root, pic, 3000, 1000, {
      createOffscreenCanvas: (w, h) => {
        dims = [w, h];
        return {
          width: 64, height: 64,
          getContext: () => ({
            save: () => {}, restore: () => {}, translate: () => {},
            scale: (x: number, y: number) => { scales.push([x, y]); },
            beginPath: () => {}, moveTo: () => {}, lineTo: () => {}, closePath: () => {}, fill: () => {}, stroke: () => {}, setLineDash: () => {},
            getImageData: () => ({ data: buf }),
            putImageData: () => {},
          } as unknown as CanvasRenderingContext2D),
        };
      },
    });
    return { ok, dims, scales, draw, span: spanOf(buf, 64, 64) };
  };

  // (a) Capped morphology dilate r=(3,3) at effSx=1.3653 (rxPx=4 -> 9px), effSy=2.0 (ryPx=6 -> 13px).
  const capMorphPic = buildVbPic(3000, 1000, 7, [
    SVG_OP_SET_LAYER_MORPHOLOGY, 1, f32Bits(3), f32Bits(3), f32Bits(0),
    SVG_OP_PUSH_LAYER, f32Bits(1), f32Bits(0), f32Bits(0), f32Bits(0), f32Bits(0), 0,
    SVG_OP_MOVE_TO, f32Bits(10), f32Bits(10), SVG_OP_LINE_TO, f32Bits(20), f32Bits(20), SVG_OP_CLOSE,
    SVG_OP_PAINT_PATH, SVG_PAINT_FILL, 0xff0000ff, 0, f32Bits(0), SVG_OP_POP_LAYER,
  ]);
  const rMorph = runCappedPixel(capMorphPic);
  assert.equal(rMorph.ok, true);
  assert.deepEqual(rMorph.dims, [4096, 2000], 'offscreen width capped at 4096px');
  assert.ok(Math.abs(rMorph.scales[0]![0] - 4096 / 3000) < 1e-6 && Math.abs(rMorph.scales[0]![1] - 2) < 1e-6);
  assert.deepEqual(rMorph.draw, [0, 0, 3000, 1000]);
  assert.deepEqual(rMorph.span, { xSpan: 9, ySpan: 13 }, 'capped dilate must expand 4px H (9px) vs 6px V (13px)');

  // (b) Capped fg blur + shadow spread=3 + shadow blur=1 at effSx=1.3653 vs effSy=2.0: H span < V span.
  const capBlurSpreadPic = buildVbPic(3000, 1000, 7, [
    SVG_OP_SET_LAYER_MORPHOLOGY, 0, f32Bits(0), f32Bits(0), f32Bits(3),
    SVG_OP_PUSH_LAYER, f32Bits(1), f32Bits(1), f32Bits(0), f32Bits(0), f32Bits(1), 0xff000000,
    SVG_OP_MOVE_TO, f32Bits(10), f32Bits(10), SVG_OP_LINE_TO, f32Bits(20), f32Bits(20), SVG_OP_CLOSE,
    SVG_OP_PAINT_PATH, SVG_PAINT_FILL, 0xff0000ff, 0, f32Bits(0), SVG_OP_POP_LAYER,
  ]);
  const rSpread = runCappedPixel(capBlurSpreadPic);
  assert.equal(rSpread.ok, true);
  assert.ok(rSpread.span.xSpan > 9 && rSpread.span.ySpan > rSpread.span.xSpan,
    `capped blur+spread must preserve anisotropic H/V proportions: ${JSON.stringify(rSpread.span)}`);

  // (c) Isolated foreground-blur-only (no shadow/spread/morph) anisotropic H/V footprint.
  const capFgBlurOnly = buildVbPic(3000, 1000, 6, [
    SVG_OP_PUSH_LAYER, f32Bits(1), f32Bits(1), f32Bits(0), f32Bits(0), f32Bits(0), 0,
    SVG_OP_MOVE_TO, f32Bits(10), f32Bits(10), SVG_OP_LINE_TO, f32Bits(20), f32Bits(20), SVG_OP_CLOSE,
    SVG_OP_PAINT_PATH, SVG_PAINT_FILL, 0xff0000ff, 0, f32Bits(0), SVG_OP_POP_LAYER,
  ]);
  const rFgBlur = runCappedPixel(capFgBlurOnly);
  assert.equal(rFgBlur.ok, true);
  assert.ok(rFgBlur.span.xSpan > 1 && rFgBlur.span.ySpan > rFgBlur.span.xSpan,
    `isolated fg blur must scale per-axis: ${JSON.stringify(rFgBlur.span)}`);

  // (d) Isolated shadow-blur-only (no fg blur/spread/morph) anisotropic H/V footprint.
  const capShBlurOnly = buildVbPic(3000, 1000, 6, [
    SVG_OP_PUSH_LAYER, f32Bits(1), f32Bits(0), f32Bits(0), f32Bits(0), f32Bits(1), 0xff000000,
    SVG_OP_MOVE_TO, f32Bits(10), f32Bits(10), SVG_OP_LINE_TO, f32Bits(20), f32Bits(20), SVG_OP_CLOSE,
    SVG_OP_PAINT_PATH, SVG_PAINT_FILL, 0xff0000ff, 0, f32Bits(0), SVG_OP_POP_LAYER,
  ]);
  const rShBlur = runCappedPixel(capShBlurOnly);
  assert.equal(rShBlur.ok, true);
  assert.ok(rShBlur.span.xSpan > 1 && rShBlur.span.ySpan > rShBlur.span.xSpan,
    `isolated shadow blur must scale per-axis: ${JSON.stringify(rShBlur.span)}`);

  // (e) Square viewBox (1000x1000) + fit:'fill' into 3000x2100 @ DPR 2 (both dims cap at 4096x4096,
  //     so sx*actualSx == sy*actualSy while uncapped sx*curSx != sy*curSy): standalone blur MUST
  //     still route through the offscreen pipeline.
  const sqFillBlur = buildVbPic(1000, 1000, 6, [
    SVG_OP_PUSH_LAYER, f32Bits(1), f32Bits(1), f32Bits(0), f32Bits(0), f32Bits(0), 0,
    SVG_OP_MOVE_TO, f32Bits(10), f32Bits(10), SVG_OP_LINE_TO, f32Bits(20), f32Bits(20), SVG_OP_CLOSE,
    SVG_OP_PAINT_PATH, SVG_PAINT_FILL, 0xff0000ff, 0, f32Bits(0), SVG_OP_POP_LAYER,
  ]);
  let sqOffDims: [number, number] = [0, 0], sqDraw: number[] = [];
  const sqBuf = makeBox(64, 64, 32, 32, 32, 32);
  const sqRoot = {
    globalAlpha: 1, fillStyle: '', strokeStyle: '', lineWidth: 1, lineCap: 'round', lineJoin: 'round', lineDashOffset: 0,
    getTransform: () => ({ a: 2, b: 0, c: 0, d: 2, e: 0, f: 0 } as DOMMatrix),
    setTransform: () => {},
    save: () => {}, restore: () => {}, beginPath: () => {}, rect: () => {}, clip: () => {}, translate: () => {}, scale: () => {},
    drawImage: (_s: unknown, x: number, y: number, w: number, h: number) => { sqDraw = [x, y, w, h]; },
  } as unknown as CanvasRenderingContext2D;
  assert.equal(
    renderSvgPictureToCanvas(sqRoot, sqFillBlur, 3000, 2100, {
      fit: 'fill',
      createOffscreenCanvas: (w, h) => {
        sqOffDims = [w, h];
        return {
          width: 64, height: 64,
          getContext: () => ({
            save: () => {}, restore: () => {}, translate: () => {}, scale: () => {},
            beginPath: () => {}, moveTo: () => {}, lineTo: () => {}, closePath: () => {}, fill: () => {}, stroke: () => {}, setLineDash: () => {},
            getImageData: () => ({ data: sqBuf }),
            putImageData: () => {},
          } as unknown as CanvasRenderingContext2D),
        };
      },
    }),
    true,
  );
  assert.deepEqual(sqOffDims, [4096, 4096], 'square fill 3000x2100@DPR2 must take offscreen 4096x4096 path');
  assert.deepEqual(sqDraw, [0, 0, 3000, 2100]);

  // P0 #5: unbalanced clip/layer ops fail header validation; offscreen without getImageData restores caller ctx.
  assert.equal(parseSvgPictureHeader(buildVbPic(10, 10, 1, [SVG_OP_POP_LAYER])), null, 'unmatched POP_LAYER must fail');
  assert.equal(parseSvgPictureHeader(buildVbPic(10, 10, 1, [SVG_OP_PUSH_LAYER, f32Bits(1), 0, 0, 0, 0, 0])), null, 'unclosed PUSH_LAYER must fail');
  let rootSaves = 0, rootRestores = 0, rootDraws = 0;
  const noReadRoot = {
    globalAlpha: 1, fillStyle: '', strokeStyle: '', lineWidth: 1, lineCap: 'round', lineJoin: 'round', lineDashOffset: 0,
    save: () => { rootSaves++; }, restore: () => { rootRestores++; },
    beginPath: () => {}, rect: () => {}, clip: () => {}, translate: () => {}, scale: () => {},
    drawImage: () => { rootDraws++; },
  } as unknown as CanvasRenderingContext2D;
  assert.equal(
    renderSvgPictureToCanvas(noReadRoot, sqFillBlur, 3000, 2100, {
      fit: 'fill',
      createOffscreenCanvas: () => ({
        width: 16, height: 16,
        getContext: () => ({
          save: () => {}, restore: () => {}, translate: () => {}, scale: () => {},
          beginPath: () => {}, moveTo: () => {}, lineTo: () => {}, closePath: () => {}, fill: () => {}, stroke: () => {}, setLineDash: () => {},
        } as unknown as CanvasRenderingContext2D),
      }),
    }),
    true,
  );
  assert.equal(rootSaves, rootRestores, 'caller save/restore must stay balanced when getImageData is absent');
  assert.equal(rootDraws, 1, 'must switch ctx back to parent and draw offscreen canvas');
});
