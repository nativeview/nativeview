import fs from "node:fs";
import path from "node:path";

export const findByTestId = (tid) => `document.querySelector('#app [data-testid="${tid}"]')`;

// A dialog enters the top layer before the sheet has animated into the viewport.
export function bottomSheetDocked() {
  const panel = document.querySelector('[data-testid="ks-bottom-sheet"]:modal');
  return Boolean(panel && Math.abs(panel.getBoundingClientRect().bottom - innerHeight) <= 1);
}

export async function setViewport(cdp, width, height, mobile = false) {
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width,
    height,
    deviceScaleFactor: mobile ? 2 : 1,
    mobile,
  });
  await new Promise((r) => setTimeout(r, 120));
}

export async function capturePng(cdp, qaDir, name) {
  if (!qaDir) return;
  fs.mkdirSync(qaDir, { recursive: true });
  await new Promise((r) => setTimeout(r, 120));
  const { data } = await cdp.send("Page.captureScreenshot", { format: "png" });
  fs.writeFileSync(path.join(qaDir, `${name}.png`), Buffer.from(data, "base64"));
}

export async function getRect(evalJs, cdp, tid) {
  return evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="${tid}"]');
      if (!el) return null;
      el.scrollIntoView({ block: 'center', inline: 'nearest' });
      const r = el.getBoundingClientRect();
      return { left: r.left, top: r.top, right: r.right, bottom: r.bottom, width: r.width, height: r.height, cx: r.left + r.width / 2, cy: r.top + r.height / 2 };
    })()`
  );
}

export async function getRawRect(evalJs, cdp, tid) {
  return evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="${tid}"]');
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { left: r.left, top: r.top, right: r.right, bottom: r.bottom, width: r.width, height: r.height, cx: r.left + r.width / 2, cy: r.top + r.height / 2 };
    })()`
  );
}
