/**
 * Web host conformance runner ([INV:host-conformance-single-source]): runs every case from the
 * single-sourced generated spec against a live `StoreWireReplica<WebBackend>` inside real
 * headless Chrome via CDP (real DOM rects, `elementFromPoint`, `Input.dispatchMouseEvent`,
 * `Input.dispatchKeyEvent`, Chrome `Accessibility.getPartialAXTree`, and `Page.captureScreenshot`).
 */

import zlib from "node:zlib";
import { HostConformance } from "../../../packages/core/host-ts/test/host_conformance.generated.mjs";
import { PackConformance } from "../../../packages/core/host-ts/test/pack_conformance.generated.mjs";

const MOUNT_ID = "nv-conformance-root";

/** Decodes a 1x1 (or small) 8-bit RGB/RGBA PNG buffer to `0xRRGGBBAA` at pixel `(0, 0)`. */
function decodeFirstPixelRgba(pngBuf) {
  if (pngBuf.length < 33 || pngBuf.readUInt32BE(0) !== 0x89504e47) {
    throw new Error("conformance: invalid PNG screenshot header");
  }
  let colorType = -1;
  let bitDepth = -1;
  const idatParts = [];
  let offset = 8;
  while (offset + 8 <= pngBuf.length) {
    const len = pngBuf.readUInt32BE(offset);
    const type = pngBuf.toString("ascii", offset + 4, offset + 8);
    const dataStart = offset + 8;
    const dataEnd = dataStart + len;
    if (type === "IHDR") {
      bitDepth = pngBuf[dataStart + 8];
      colorType = pngBuf[dataStart + 9];
    } else if (type === "IDAT") {
      idatParts.push(pngBuf.subarray(dataStart, dataEnd));
    } else if (type === "IEND") {
      break;
    }
    offset = dataEnd + 4;
  }
  if (bitDepth !== 8 || (colorType !== 2 && colorType !== 6)) {
    throw new Error(`conformance: unsupported PNG format (bitDepth=${bitDepth}, colorType=${colorType})`);
  }
  const raw = zlib.inflateSync(Buffer.concat(idatParts));
  const r = raw[1];
  const g = raw[2];
  const b = raw[3];
  const a = colorType === 6 ? raw[4] : 255;
  return (((r << 24) | (g << 16) | (b << 8) | a) >>> 0);
}

/** Maps a W3C key name used by conformance checks to CDP `Input.dispatchKeyEvent` parameters. */
function cdpKeyParams(key) {
  const named = {
    ArrowDown: { code: "ArrowDown", vk: 40 },
    ArrowUp: { code: "ArrowUp", vk: 38 },
    ArrowLeft: { code: "ArrowLeft", vk: 37 },
    ArrowRight: { code: "ArrowRight", vk: 39 },
    Enter: { code: "Enter", vk: 13, text: "\r" },
    Escape: { code: "Escape", vk: 27 },
    Tab: { code: "Tab", vk: 9 },
    Backspace: { code: "Backspace", vk: 8 },
    " ": { code: "Space", vk: 32, text: " " },
  };
  if (named[key]) {
    return { key, ...named[key] };
  }
  if (key.length === 1) {
    const upper = key.toUpperCase();
    const ch = upper.charCodeAt(0);
    const code = ch >= 65 && ch <= 90 ? `Key${upper}` : ch >= 48 && ch <= 57 ? `Digit${upper}` : "";
    return { key, code, vk: ch, text: key };
  }
  return { key, code: key, vk: 0 };
}

async function waitPaint(cdp, evalJs) {
  await evalJs(
    cdp,
    `new Promise((resolve) => {
      document.getElementById(${JSON.stringify(MOUNT_ID)})?.getBoundingClientRect();
      setTimeout(resolve, 0);
    })`
  );
}

async function createWebProbe({ cdp, evalJs, c, pack }) {
  const w = Math.ceil(c.width);
  const h = Math.ceil(c.height);
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: w,
    height: h,
    deviceScaleFactor: 1,
    mobile: false,
  });
  const ctorExpr = pack
    ? `window.__nvWasmMod.NvWebConformanceProbe.new_pack(${JSON.stringify(MOUNT_ID)}, ${c.width}, ${c.height})`
    : `new window.__nvWasmMod.NvWebConformanceProbe(${JSON.stringify(MOUNT_ID)}, ${c.width}, ${c.height})`;
  await evalJs(
    cdp,
    `(() => {
      if (window.__nvConfProbe) {
        try { window.__nvConfProbe.destroy(); window.__nvConfProbe.free(); } catch {}
        window.__nvConfProbe = null;
      }
      document.getElementById(${JSON.stringify(MOUNT_ID)})?.remove();
      const el = document.createElement('div');
      el.id = ${JSON.stringify(MOUNT_ID)};
      el.style.cssText = 'position:fixed;left:0;top:0;width:${w}px;height:${h}px;margin:0;padding:0;box-sizing:border-box;overflow:hidden;z-index:2147483647;background:#ffffff;';
      document.body.appendChild(el);
      try {
        window.__nvConfProbe = ${ctorExpr};
      } catch (err) {
        el.remove();
        throw err;
      }
    })()`
  );

  return {
    async deliver(frameBytes) {
      const arr = Array.from(frameBytes);
      await evalJs(
        cdp,
        `(() => {
          window.__nvConfProbe.deliver(new Uint8Array(${JSON.stringify(arr)}));
          const root = document.querySelector('#${MOUNT_ID} > [data-nv-id="1"]');
          if (root) {
            root.style.width = '100%';
            root.style.height = '100%';
          }
        })()`
      );
      await waitPaint(cdp, evalJs);
    },

    async frame(node) {
      return evalJs(
        cdp,
        `(() => {
          const el = document.querySelector('#${MOUNT_ID} [data-nv-id="${node >>> 0}"]');
          if (!el || el.getClientRects().length === 0) return null;
          // Layout box: \`nv.transform\` moves paint, not the box, so the transforms of the node
          // and its ancestors are lifted while measuring.
          const lifted = [];
          for (let a = el; a && a.id !== '${MOUNT_ID}'; a = a.parentElement) {
            const s = a.style;
            lifted.push([s, s.transform, s.translate, s.scale, s.rotate]);
            s.transform = 'none'; s.translate = 'none'; s.scale = 'none'; s.rotate = 'none';
          }
          const r = el.getBoundingClientRect();
          for (const [s, t, tr, sc, ro] of lifted) { s.transform = t; s.translate = tr; s.scale = sc; s.rotate = ro; }
          return [r.left, r.top, r.width, r.height];
        })()`
      );
    },

    async hit(x, y) {
      return evalJs(
        cdp,
        `(() => {
          const el = document.elementFromPoint(${x}, ${y});
          const found = el?.closest('#${MOUNT_ID} [data-nv-id]');
          return found ? (Number(found.getAttribute('data-nv-id')) >>> 0) : 0;
        })()`
      );
    },

    async click(x, y) {
      await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
      await cdp.send("Input.dispatchMouseEvent", {
        type: "mousePressed",
        x,
        y,
        button: "left",
        buttons: 1,
        clickCount: 1,
      });
      await cdp.send("Input.dispatchMouseEvent", {
        type: "mouseReleased",
        x,
        y,
        button: "left",
        buttons: 0,
        clickCount: 1,
      });
      await waitPaint(cdp, evalJs);
    },

    async key(node, keyName) {
      const focused = await evalJs(
        cdp,
        `(() => {
          const el = document.querySelector('#${MOUNT_ID} [data-nv-id="${node >>> 0}"]');
          if (!el) return false;
          el.focus({ preventScroll: true });
          return document.activeElement === el;
        })()`
      );
      if (!focused) {
        throw new Error(`conformance key: failed to focus node 0x${(node >>> 0).toString(16)}`);
      }
      const kp = cdpKeyParams(keyName);
      await cdp.send("Input.dispatchKeyEvent", {
        type: kp.text ? "keyDown" : "rawKeyDown",
        key: kp.key,
        code: kp.code,
        windowsVirtualKeyCode: kp.vk,
        nativeVirtualKeyCode: kp.vk,
        ...(kp.text ? { text: kp.text, unmodifiedText: kp.text } : {}),
      });
      await cdp.send("Input.dispatchKeyEvent", {
        type: "keyUp",
        key: kp.key,
        code: kp.code,
        windowsVirtualKeyCode: kp.vk,
        nativeVirtualKeyCode: kp.vk,
      });
      await waitPaint(cdp, evalJs);
    },

    async takeEvents() {
      return evalJs(cdp, `Array.from(window.__nvConfProbe.take_events())`);
    },

    async a11y(node) {
      const evalRes = await cdp.send("Runtime.evaluate", {
        expression: `document.querySelector('#${MOUNT_ID} [data-nv-id="${node >>> 0}"]')`,
        returnByValue: false,
      });
      const objectId = evalRes?.result?.objectId;
      if (!objectId) return null;
      try {
        const ax = await cdp.send("Accessibility.getPartialAXTree", {
          objectId,
          fetchRelatives: false,
        });
        const axNode = ax?.nodes?.find((n) => !n.ignored && n.role?.value) || ax?.nodes?.[0];
        if (!axNode?.role?.value) return null;
        const roleStr = String(axNode.role.value);
        const label = axNode.name?.value != null ? String(axNode.name.value) : "";
        const role = await evalJs(
          cdp,
          `window.__nvWasmMod.nv_conformance_parse_aria_role(${JSON.stringify(roleStr)})`
        );
        if (role < 0) return null;
        const props = Array.isArray(axNode.properties) ? axNode.properties : [];
        let checked = -1;
        const chkProp = props.find((p) => p.name === "checked")?.value?.value;
        if (chkProp === "true" || chkProp === true) checked = 1;
        else if (chkProp === "mixed") checked = 2;
        else if (chkProp === "false" || chkProp === false) checked = 0;
        let valueNow = null;
        const valProp = props.find((p) => p.name === "valuenow")?.value?.value ?? axNode.value?.value;
        if (valProp != null && valProp !== "") {
          const parsed = Number(valProp);
          if (Number.isFinite(parsed)) valueNow = parsed;
        }
        return { role, label, checked, valueNow };
      } finally {
        await cdp.send("Runtime.releaseObject", { objectId }).catch(() => {});
      }
    },

    async pixel(x, y) {
      await waitPaint(cdp, evalJs);
      const { data } = await cdp.send("Page.captureScreenshot", {
        format: "png",
        clip: { x: Math.floor(x), y: Math.floor(y), width: 1, height: 1, scale: 1 },
      });
      return decodeFirstPixelRgba(Buffer.from(data, "base64"));
    },

    async focus(node) {
      const ok = await evalJs(
        cdp,
        `(() => {
          const el = document.querySelector('#${MOUNT_ID} [data-nv-id="${node >>> 0}"]');
          if (!el) return false;
          el.focus({ preventScroll: true });
          return document.activeElement === el;
        })()`
      );
      if (!ok) {
        throw new Error(`conformance focus: failed to focus node 0x${(node >>> 0).toString(16)}`);
      }
    },

    async focused() {
      return evalJs(
        cdp,
        `(() => {
          const found = document.activeElement?.closest('#${MOUNT_ID} [data-nv-id]');
          return found ? (Number(found.getAttribute('data-nv-id')) >>> 0) : 0;
        })()`
      );
    },

    async takeCloseEvents() {
      // Chromium dispatches `<dialog>` `close` / `[popover]` `toggle` on the next animation frame.
      await cdp.send("Page.bringToFront");
      await evalJs(
        cdp,
        `new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)))`
      );
      return evalJs(cdp, `Array.from(window.__nvConfProbe.take_close_events())`);
    },

    async scroll(node, dx, dy) {
      await evalJs(
        cdp,
        `(() => {
          const el = document.querySelector('#${MOUNT_ID} [data-nv-id="${node >>> 0}"]');
          if (el) el.scrollBy(${dx}, ${dy});
        })()`
      );
      await waitPaint(cdp, evalJs);
    },

    async scrollOffset(node) {
      return evalJs(
        cdp,
        `(() => {
          const el = document.querySelector('#${MOUNT_ID} [data-nv-id="${node >>> 0}"]');
          if (!el) return null;
          return [el.scrollLeft, el.scrollTop];
        })()`
      );
    },

    async close() {
      await evalJs(
        cdp,
        `(() => {
          if (window.__nvConfProbe) {
            try { window.__nvConfProbe.destroy(); window.__nvConfProbe.free(); } catch {}
            window.__nvConfProbe = null;
          }
          document.getElementById(${JSON.stringify(MOUNT_ID)})?.remove();
        })()`
      );
    },
  };
}

function finishConformanceSuite({ report, label, failureTitle }) {
  if (!report.print(label) || !report.complete()) {
    throw new Error(`${failureTitle}:\n${report.failures.join("\n")}`);
  }
}

async function resetDefaultViewport(cdp) {
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: 1280,
    height: 840,
    deviceScaleFactor: 1,
    mobile: false,
  });
}

async function runSuiteWithViewportReset(cdp, runFn) {
  let hasPrimaryError = false;
  try {
    return await runFn();
  } catch (err) {
    hasPrimaryError = true;
    throw err;
  } finally {
    try {
      await resetDefaultViewport(cdp);
    } catch (resetErr) {
      if (hasPrimaryError) {
        console.warn("resetDefaultViewport failed during error unwind:", resetErr);
      } else {
        throw resetErr;
      }
    }
  }
}

/** Runs the full generated host conformance suite on real Chrome (`Host::Web`). */
export async function runHostConformanceWebSuite({ cdp, evalJs }) {
  console.log("==> Running Web Host Conformance Suite (HostConformance.run(\"web\"))...");
  await cdp.send("Accessibility.enable");
  const report = await runSuiteWithViewportReset(cdp, () =>
    HostConformance.run("web", (c) => createWebProbe({ cdp, evalJs, c, pack: false }))
  );
  finishConformanceSuite({ report, label: "web", failureTitle: "Web host conformance failed" });
}

/** Runs the opt-in pack-level module conformance suite (`nv.canvas`, `nv.svg`, `nv.shader`, `nv.gauge`, `nv.chart`) on Chrome. */
export async function runPackConformanceWebSuite({ cdp, evalJs }) {
  console.log("==> Running Web Pack Module Conformance Suite (PackConformance.run(\"web\"))...");
  await cdp.send("Accessibility.enable");
  const report = await runSuiteWithViewportReset(cdp, () =>
    PackConformance.run("web", (c) => createWebProbe({ cdp, evalJs, c, pack: true }))
  );
  finishConformanceSuite({ report, label: "web (pack)", failureTitle: "Web pack conformance failed" });
}
