/**
 * Zero-dependency Node PNG decoder + cross-host perceptual RGBA diff helper shared by
 * `canvas_parity.mjs` and `charts_parity.mjs` (reads blessed `nativeview-golden` PNGs).
 */

import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";

const PNG_SIG = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);

function paeth(a, b, c) {
  const p = a + b - c;
  const pa = Math.abs(p - a);
  const pb = Math.abs(p - b);
  const pc = Math.abs(p - c);
  if (pa <= pb && pa <= pc) return a;
  return pb <= pc ? b : c;
}

/** Decodes an 8-bit non-interlaced RGB/RGBA/Grayscale/Grayscale+Alpha PNG buffer into tight RGBA8. */
export function decodePngBuffer(buf, label = "buffer") {
  if (buf.length < 33 || !buf.subarray(0, 8).equals(PNG_SIG)) {
    throw new Error(`Invalid PNG signature in ${label}`);
  }
  const filePath = label;
  let width = 0;
  let height = 0;
  let bitDepth = 0;
  let colorType = 0;
  const idatChunks = [];
  let off = 8;
  while (off + 8 <= buf.length) {
    const len = buf.readUInt32BE(off);
    if (off + 12 + len > buf.length) {
      throw new Error(`Truncated PNG chunk at offset ${off} (len=${len}, size=${buf.length}) in ${filePath}`);
    }
    const type = buf.subarray(off + 4, off + 8).toString("ascii");
    const data = buf.subarray(off + 8, off + 8 + len);
    off += 12 + len;
    if (type === "IHDR") {
      if (len < 13) {
        throw new Error(`Truncated PNG IHDR chunk (len=${len}) in ${filePath}`);
      }
      width = data.readUInt32BE(0);
      height = data.readUInt32BE(4);
      bitDepth = data[8];
      colorType = data[9];
      if (bitDepth !== 8 || data[12] !== 0) {
        throw new Error(`Unsupported PNG format (depth=${bitDepth}, interlace=${data[12]}) in ${filePath}`);
      }
    } else if (type === "IDAT") {
      idatChunks.push(data);
    } else if (type === "IEND") {
      break;
    }
  }
  if (!(width > 0 && height > 0)) {
    throw new Error(`Missing or invalid PNG IHDR dimensions (${width}x${height}) in ${filePath}`);
  }
  const bpp = colorType === 6 ? 4 : colorType === 2 ? 3 : colorType === 4 ? 2 : colorType === 0 ? 1 : 0;
  if (!bpp) {
    throw new Error(`Unsupported PNG colorType=${colorType} in ${filePath}`);
  }
  const raw = zlib.inflateSync(Buffer.concat(idatChunks));
  const stride = width * bpp;
  const expectedRaw = height * (stride + 1);
  if (raw.length < expectedRaw) {
    throw new Error(`Truncated PNG image data (got ${raw.length} bytes, need ${expectedRaw}) in ${filePath}`);
  }
  const recon = Buffer.alloc(height * stride);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (stride + 1)];
    const srcRow = y * (stride + 1) + 1;
    const dstRow = y * stride;
    for (let x = 0; x < stride; x++) {
      const xByte = raw[srcRow + x];
      const a = x >= bpp ? recon[dstRow + x - bpp] : 0;
      const b = y > 0 ? recon[dstRow - stride + x] : 0;
      const c = x >= bpp && y > 0 ? recon[dstRow - stride + x - bpp] : 0;
      let val = xByte;
      if (filter === 1) val = (xByte + a) & 0xff;
      else if (filter === 2) val = (xByte + b) & 0xff;
      else if (filter === 3) val = (xByte + ((a + b) >> 1)) & 0xff;
      else if (filter === 4) val = (xByte + paeth(a, b, c)) & 0xff;
      else if (filter !== 0) throw new Error(`Unsupported PNG filter ${filter}`);
      recon[dstRow + x] = val;
    }
  }
  const rgba = new Uint8Array(width * height * 4);
  for (let i = 0; i < width * height; i++) {
    const s = i * bpp;
    const d = i * 4;
    if (colorType === 6) {
      rgba[d] = recon[s]; rgba[d + 1] = recon[s + 1]; rgba[d + 2] = recon[s + 2]; rgba[d + 3] = recon[s + 3];
    } else if (colorType === 2) {
      rgba[d] = recon[s]; rgba[d + 1] = recon[s + 1]; rgba[d + 2] = recon[s + 2]; rgba[d + 3] = 255;
    } else if (colorType === 4) {
      rgba[d] = recon[s]; rgba[d + 1] = recon[s]; rgba[d + 2] = recon[s]; rgba[d + 3] = recon[s + 1];
    } else {
      rgba[d] = recon[s]; rgba[d + 1] = recon[s]; rgba[d + 2] = recon[s]; rgba[d + 3] = 255;
    }
  }
  return { width, height, rgba };
}

/** Decodes an 8-bit PNG file from disk into tight RGBA8. */
export function decodePngRgba(filePath) {
  return decodePngBuffer(fs.readFileSync(filePath), filePath);
}

/**
 * Compares tight RGBA8 `actual` against a blessed golden PNG at `goldenPath`.
 * Returns `{ diffPixels, diffRatio, majorOutliers, meanAbs, total }`.
 */
export function compareRgbaToGoldenPng(actual, width, height, goldenPath, limits = {}) {
  const {
    channelTol = 2,
    majorDelta = 32,
    maxDiffRatio = 0.04,
    maxMajorOutliers = 96,
    maxMeanAbs = 2.0,
  } = limits;
  const ref = decodePngRgba(goldenPath);
  if (ref.width !== width || ref.height !== height) {
    throw new Error(`Golden size mismatch: actual ${width}x${height} vs ${ref.width}x${ref.height} (${goldenPath})`);
  }
  const total = width * height;
  if (actual.length !== total * 4) {
    throw new Error(`Expected ${total * 4} RGBA bytes, got ${actual.length}`);
  }
  let diffPixels = 0;
  let majorOutliers = 0;
  let sumAbs = 0;
  const samples = [];
  for (let i = 0; i < actual.length; i += 4) {
    const dr = Math.abs(actual[i] - ref.rgba[i]);
    const dg = Math.abs(actual[i + 1] - ref.rgba[i + 1]);
    const db = Math.abs(actual[i + 2] - ref.rgba[i + 2]);
    const da = Math.abs(actual[i + 3] - ref.rgba[i + 3]);
    const maxCh = Math.max(dr, dg, db, da);
    if (maxCh > channelTol) {
      diffPixels++;
      if (samples.length < 8) {
        const px = i >> 2;
        const x = px % width;
        const y = Math.floor(px / width);
        samples.push(
          `(${x},${y}) got=[${actual[i]},${actual[i + 1]},${actual[i + 2]},${actual[i + 3]}] ref=[${ref.rgba[i]},${ref.rgba[i + 1]},${ref.rgba[i + 2]},${ref.rgba[i + 3]}]`
        );
      }
    }
    if (maxCh > majorDelta) majorOutliers++;
    sumAbs += dr + dg + db + da;
  }
  const diffRatio = diffPixels / total;
  const meanAbs = sumAbs / (total * 4);
  if (diffRatio > maxDiffRatio || majorOutliers > maxMajorOutliers || meanAbs > maxMeanAbs) {
    throw new Error(
      `Golden parity mismatch (${path.basename(goldenPath)}): diffRatio=${diffRatio.toFixed(4)} (${diffPixels}/${total}, max=${maxDiffRatio}), majorOutliers=${majorOutliers} (max=${maxMajorOutliers}), meanAbs=${meanAbs.toFixed(3)} (max=${maxMeanAbs}); samples: ${samples.join("; ")}`
    );
  }
  return { diffPixels, diffRatio, majorOutliers, meanAbs, total };
}
