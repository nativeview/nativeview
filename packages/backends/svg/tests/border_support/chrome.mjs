// Rasterize an NUL-separated batch of SVG exports in one headless Chrome session.
// Send just the alpha channel back to the same assertions used for resvg.
import { readFileSync } from "node:fs";
import { capturePng, connectFirstPage, evalJs, launchHeadlessChrome, setViewport } from "../../../../../scripts/e2e/chrome_cdp.mjs";

async function rasterize(svg) {
  const img = new Image();
  img.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg);
  await img.decode();
  const canvas = document.createElement("canvas");
  canvas.width = img.width;
  canvas.height = img.height;
  const ctx = canvas.getContext("2d");
  ctx.drawImage(img, 0, 0);
  document.body.append(canvas);
  const { data } = ctx.getImageData(0, 0, img.width, img.height);
  let alpha = "";
  for (let i = 3; i < data.length; i += 4) alpha += String.fromCharCode(data[i]);
  return btoa(alpha);
}

const batch = readFileSync(0, "utf8").split("\0");
const chrome = await launchHeadlessChrome();
try {
  const cdp = await connectFirstPage(chrome);
  try {
    for (const svg of batch) {
      const alpha = await evalJs(cdp, `(${rasterize})(${JSON.stringify(svg)})`);
      process.stdout.write(Buffer.from(alpha, "base64"));
    }
    if (process.env.NV_SVG_SCREENSHOT) {
      // Keep each export next to its independent reference at native size.
      await setViewport(cdp, 1240, 980);
      await evalJs(cdp, 'document.body.style.cssText="margin:0;display:flex;flex-wrap:wrap;background:#16191d"');
      await capturePng(cdp, process.env.NV_SVG_SCREENSHOT);
    }
  } finally {
    cdp.close();
  }
} finally {
  await chrome.stop();
}
