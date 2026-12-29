/** Rendered sRGB pixel probes shared by conformance and keyboard/forced-color checks. */
import fs from "node:fs";
import { decodePngBuffer } from "./golden_png.mjs";

export async function capturePixels(cdp, clip, savePath) {
  const { data } = await cdp.send("Page.captureScreenshot", { format: "png", clip });
  const buf = Buffer.from(data, "base64");
  if (savePath) fs.writeFileSync(savePath, buf);
  return decodePngBuffer(buf, savePath ?? "CDP screenshot");
}

function relLuminance(r, g, b) {
  const lin = (c) => {
    const s = c / 255;
    return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  };
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

export function contrastRatio(a, b) {
  const l1 = relLuminance(a[0], a[1], a[2]);
  const l2 = relLuminance(b[0], b[1], b[2]);
  return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
}

export function pixelAt(img, x, y) {
  const ix = Math.max(0, Math.min(img.width - 1, Math.round(x)));
  const iy = Math.max(0, Math.min(img.height - 1, Math.round(y)));
  const off = (iy * img.width + ix) * 4;
  return [img.rgba[off], img.rgba[off + 1], img.rgba[off + 2]];
}
