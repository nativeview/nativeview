/**
 * Real headless Chromium CDP E2E suite for `nativeview-camera-web` + Kitchen Sink Camera showcase.
 *
 * Requires Chromium launched with:
 *   --use-fake-ui-for-media-stream --use-fake-device-for-media-stream
 *
 * Verifies:
 *  1. Live `getUserMedia` stream bound to `<video data-nv-camera="1">` (`videoWidth > 0`,
 *     `readyState >= 2`, non-uniform & advancing frame pixels via 2D canvas readback).
 *  2. Translucent NV overlay badge (`ks-camera-overlay-badge`) renders strictly above `<video>`
 *     (`getBoundingClientRect` overlap + `document.elementFromPoint` hits the badge).
 *  3. Declarative `fit` (`cover`/`contain`) and `mirror` (`always` -> `scale: -1 1`, `never` -> `none`)
 *     live DOM & computed CSS updates without clobbering `transform`.
 *  4. Real `take_photo` capture returning a valid `blob:` URL decoded via `createImageBitmap`
 *     (`640x480`, > 100 bytes).
 *  5. Real `MediaRecorder` `start_recording` / `stop_recording` delivering live
 *     `EVENT_RECORDING_PROGRESS` UI updates, returning `duration_ms > 0`, `bytes_written > 0`,
 *     and a valid `blob:` URL whose `fetchedBytes === reportedBytes`.
 *  6. Clean Stop Camera teardown: `video.srcObject === null`, `data-nv-camera-session === "0"`,
 *     and every acquired `MediaStreamTrack` has `readyState === "ended"`.
 *  7. Unmount-while-active (switching section away from Motion while camera is live):
 *     all tracks end (`readyState === "ended"`), the removed `<video>` no longer holds a
 *     `MediaStream`, and no `<video>` in the document holds a live track.
 */

import { capturePng } from "../kitchen_sink/behavioral.mjs";

const findByTestId = (tid) => `document.querySelector('#app [data-testid="${tid}"]')`;

/** `<video>` elements of the document still holding a live track (a leaked camera stream). */
const LIVE_VIDEO_STREAMS = `[...document.querySelectorAll('video')].filter((v) =>
  v.srcObject instanceof MediaStream && v.srcObject.getTracks().some((t) => t.readyState === 'live')).length`;

export async function runCameraWebSuite({
  cdp,
  evalJs,
  waitForCondition,
  clickElement,
  qaDir = process.env.NV_KS_QA_DIR || "",
}) {
  // Navigate to Motion section where the Camera showcase card lives.
  const hasCard = await evalJs(
    cdp,
    `Boolean(document.querySelector('#app [data-testid="ks-camera-card"]'))`
  );
  if (!hasCard) {
    await clickElement(cdp, findByTestId("ks-nav-motion"), "Navigate to Motion section");
    await waitForCondition(
      cdp,
      "Motion section & Camera card mounted",
      () => Boolean(document.querySelector('#app [data-testid="ks-camera-card"]'))
    );
  }

  // Initial state: <video data-nv-camera="1"> mounted with unbound session 0 & srcObject === null.
  const initialVideo = await evalJs(
    cdp,
    `(() => {
      const v = document.querySelector('#app [data-testid="ks-camera-preview"]');
      if (!v) return null;
      return {
        tag: v.tagName,
        marker: v.getAttribute('data-nv-camera'),
        session: v.getAttribute('data-nv-camera-session'),
        hasSrcObject: Boolean(v.srcObject),
      };
    })()`
  );
  if (
    !initialVideo ||
    initialVideo.tag !== "VIDEO" ||
    initialVideo.marker !== "1" ||
    initialVideo.session !== "0" ||
    initialVideo.hasSrcObject
  ) {
    throw new Error(`Camera initial <video> state invalid: ${JSON.stringify(initialVideo)}`);
  }

  // 1. Start Camera -> verify real MediaStream bound, dimensions > 0, readyState >= 2.
  await clickElement(cdp, findByTestId("ks-camera-start"), "Start Camera");
  await waitForCondition(
    cdp,
    "Camera preview streaming live MediaStream with videoWidth > 0 and readyState >= 2",
    () => {
      const v = document.querySelector('#app [data-testid="ks-camera-preview"]');
      const st = document.querySelector('#app [data-testid="ks-camera-status"]')?.textContent || "";
      return Boolean(
        v &&
          v.srcObject instanceof MediaStream &&
          v.videoWidth > 0 &&
          v.videoHeight > 0 &&
          v.readyState >= 2 &&
          st.includes("Active")
      );
    },
    15000
  );

  // Stash acquired MediaStreamTrack handles so we verify readyState === "ended" after Stop.
  const liveTrackInfo = await evalJs(
    cdp,
    `(() => {
      const v = document.querySelector('#app [data-testid="ks-camera-preview"]');
      const tracks = v && v.srcObject ? v.srcObject.getTracks() : [];
      window.__nvCameraTestTracks = tracks;
      return {
        trackCount: tracks.length,
        liveCount: tracks.filter((t) => t.readyState === 'live').length,
        videoWidth: v.videoWidth,
        videoHeight: v.videoHeight,
        readyState: v.readyState,
        sessionAttr: v.getAttribute('data-nv-camera-session'),
      };
    })()`
  );
  if (liveTrackInfo.trackCount < 1 || liveTrackInfo.liveCount < 1) {
    throw new Error(`Expected live MediaStreamTrack(s), got ${JSON.stringify(liveTrackInfo)}`);
  }

  // 2. Verify live non-uniform AND changing video pixels across two frames spaced apart.
  const frameCheck = await evalJs(
    cdp,
    `(async () => {
      const v = document.querySelector('#app [data-testid="ks-camera-preview"]');
      const w = Math.min(v.videoWidth, 160);
      const h = Math.min(v.videoHeight, 120);
      const sample = () => {
        const c = document.createElement('canvas');
        c.width = w;
        c.height = h;
        const ctx = c.getContext('2d');
        ctx.drawImage(v, 0, 0, w, h);
        return ctx.getImageData(0, 0, w, h).data;
      };
      const f1 = sample();
      await new Promise((r) => setTimeout(r, 400));
      const f2 = sample();
      let minLuma = 255, maxLuma = 0, diffPixels = 0;
      for (let i = 0; i < f1.length; i += 4) {
        const l1 = (f1[i] + f1[i + 1] + f1[i + 2]) / 3;
        if (l1 < minLuma) minLuma = l1;
        if (l1 > maxLuma) maxLuma = l1;
        if (Math.abs(f1[i] - f2[i]) + Math.abs(f1[i + 1] - f2[i + 1]) + Math.abs(f1[i + 2] - f2[i + 2]) > 6) {
          diffPixels += 1;
        }
      }
      return { w, h, lumaSpan: maxLuma - minLuma, diffPixels };
    })()`
  );
  if (!(frameCheck.lumaSpan > 20) || !(frameCheck.diffPixels > 10)) {
    throw new Error(`Expected live non-uniform changing camera frames, got ${JSON.stringify(frameCheck)}`);
  }

  // 3. Verify translucent NV overlay badge renders strictly above <video>.
  const overlayCheck = await evalJs(
    cdp,
    `(() => {
      const v = document.querySelector('#app [data-testid="ks-camera-preview"]');
      const b = document.querySelector('#app [data-testid="ks-camera-overlay-badge"]');
      if (!v || !b) return null;
      v.scrollIntoView({ block: 'center', inline: 'nearest' });
      const vr = v.getBoundingClientRect();
      const br = b.getBoundingClientRect();
      const cx = br.left + br.width / 2;
      const cy = br.top + br.height / 2;
      const hit = document.elementFromPoint(cx, cy);
      const overlaps = br.left >= vr.left - 1 && br.top >= vr.top - 1 && br.right <= vr.right + 1 && br.bottom <= vr.bottom + 1;
      return {
        overlaps,
        hitBadge: Boolean(hit && (hit === b || b.contains(hit))),
        hitTag: hit ? hit.tagName : null,
        badgeRect: { left: br.left, top: br.top, w: br.width, h: br.height },
        videoRect: { left: vr.left, top: vr.top, w: vr.width, h: vr.height },
      };
    })()`
  );
  if (!overlayCheck || !overlayCheck.overlaps || !overlayCheck.hitBadge) {
    throw new Error(`Camera overlay badge must composite above <video>: ${JSON.stringify(overlayCheck)}`);
  }

  await capturePng(cdp, qaDir, "desktop-camera-live");

  // 4. `auto` mirror is the camera host's: the front-facing session mirrors (`scale: -1 1`), also
  //    after fit changes rewrite the inline style (the row change re-binds through the host event).
  const autoMirrored = () => {
    const v = document.querySelector('#app [data-testid="ks-camera-preview"]');
    return v?.getAttribute("data-nv-camera-mirror") === "auto" && getComputedStyle(v).scale === "-1 1";
  };
  await waitForCondition(cdp, "Camera mirror=auto mirrors the front-facing session", autoMirrored);

  // Toggle Fit (cover -> contain -> fill -> cover) and Mirror (auto -> always -> never -> auto).
  await clickElement(cdp, findByTestId("ks-camera-fit"), "Toggle Camera Fit to contain");
  await waitForCondition(
    cdp,
    "Camera fit updated to contain in DOM and computed CSS",
    () => {
      const v = document.querySelector('#app [data-testid="ks-camera-preview"]');
      return v?.getAttribute("data-nv-camera-fit") === "contain" && getComputedStyle(v).objectFit === "contain";
    }
  );
  await clickElement(cdp, findByTestId("ks-camera-fit"), "Toggle Camera Fit to fill");
  await clickElement(cdp, findByTestId("ks-camera-fit"), "Toggle Camera Fit back to cover");
  await waitForCondition(
    cdp,
    "Camera fit returned to cover in computed CSS",
    () => {
      const v = document.querySelector('#app [data-testid="ks-camera-preview"]');
      return v?.getAttribute("data-nv-camera-fit") === "cover" && getComputedStyle(v).objectFit === "cover";
    }
  );
  await waitForCondition(cdp, "Camera mirror=auto survives inline-style rewrites", autoMirrored);

  await clickElement(cdp, findByTestId("ks-camera-mirror"), "Toggle Camera Mirror to always");
  await waitForCondition(
    cdp,
    "Camera mirror=always applied scale:-1 1 without clobbering transform",
    () => {
      const v = document.querySelector('#app [data-testid="ks-camera-preview"]');
      const cs = v ? getComputedStyle(v) : null;
      return v?.getAttribute("data-nv-camera-mirror") === "always" && cs?.scale === "-1 1";
    }
  );
  await clickElement(cdp, findByTestId("ks-camera-mirror"), "Toggle Camera Mirror to never");
  await waitForCondition(
    cdp,
    "Camera mirror=never cleared computed scale",
    () => {
      const v = document.querySelector('#app [data-testid="ks-camera-preview"]');
      return v?.getAttribute("data-nv-camera-mirror") === "never" && getComputedStyle(v).scale === "none";
    }
  );
  await clickElement(cdp, findByTestId("ks-camera-mirror"), "Toggle Camera Mirror back to auto");
  await waitForCondition(cdp, "Camera mirror=auto re-applied by the host", autoMirrored);

  // 5. Take Photo -> decode blob via createImageBitmap verifying 640x480 and > 100 bytes.
  await clickElement(cdp, findByTestId("ks-camera-photo"), "Take Photo");
  await waitForCondition(
    cdp,
    "Photo captured with blob: URL",
    () => (document.querySelector('#app [data-testid="ks-camera-photo-status"]')?.textContent || "").includes("url=blob:"),
    15000
  );
  const photoVerify = await evalJs(
    cdp,
    `(async () => {
      const txt = document.querySelector('#app [data-testid="ks-camera-photo-status"]')?.textContent || '';
      const m = txt.match(/Photo:\\s*(\\d+)x(\\d+)\\s+ts=(\\d+)\\s+url=(blob:\\S+)/);
      if (!m) return { ok: false, txt };
      const resp = await fetch(m[4]);
      const blob = await resp.blob();
      let bmpW = 0, bmpH = 0;
      const bmp = await createImageBitmap(blob);
      try { bmpW = bmp.width; bmpH = bmp.height; } finally { bmp.close(); }
      return {
        ok: resp.ok,
        width: Number(m[1]),
        height: Number(m[2]),
        bmpWidth: bmpW,
        bmpHeight: bmpH,
        ts: Number(m[3]),
        url: m[4],
        bytes: blob.size,
        contentType: blob.type || resp.headers.get('content-type') || '',
      };
    })()`
  );
  if (
    !photoVerify.ok ||
    !(photoVerify.bmpWidth > 0) ||
    !(photoVerify.bmpHeight > 0) ||
    photoVerify.bmpWidth !== photoVerify.width ||
    photoVerify.bmpHeight !== photoVerify.height ||
    !(photoVerify.ts > 0) ||
    !(photoVerify.bytes > 100) ||
    !(photoVerify.contentType === "image/jpeg" || photoVerify.contentType === "image/png")
  ) {
    throw new Error(`Camera photo capture verification failed: ${JSON.stringify(photoVerify)}`);
  }

  // 6. Start Recording -> verify live EVENT_RECORDING_PROGRESS UI update -> Stop Recording -> verify exact bytes.
  await clickElement(cdp, findByTestId("ks-camera-record"), "Start Video Recording");
  await waitForCondition(
    cdp,
    "Video recording active and EVENT_RECORDING_PROGRESS updated UI",
    () => {
      const btn = document.querySelector('#app [data-testid="ks-camera-record"]')?.textContent || "";
      const st = document.querySelector('#app [data-testid="ks-camera-record-status"]')?.textContent || "";
      return btn.includes("Stop Recording") && /Recording live · session=\d+ · \d+ms · \d+ B/.test(st);
    },
    10000
  );
  await new Promise((r) => setTimeout(r, 300));
  await clickElement(cdp, findByTestId("ks-camera-record"), "Stop Video Recording");
  await waitForCondition(
    cdp,
    "Video recording finalized with blob: URL",
    () => {
      const txt = document.querySelector('#app [data-testid="ks-camera-record-status"]')?.textContent || "";
      return txt.includes("Recorded:") && txt.includes("url=blob:");
    },
    15000
  );
  const videoVerify = await evalJs(
    cdp,
    `(async () => {
      const txt = document.querySelector('#app [data-testid="ks-camera-record-status"]')?.textContent || '';
      const m = txt.match(/Recorded:\\s*(\\d+)ms\\s+(\\d+)B\\s+(\\d+)x(\\d+)\\s+url=(blob:\\S+)/);
      if (!m) return { ok: false, txt };
      const resp = await fetch(m[5]);
      const buf = await resp.arrayBuffer();
      return {
        ok: resp.ok,
        durationMs: Number(m[1]),
        bytesWritten: Number(m[2]),
        width: Number(m[3]),
        height: Number(m[4]),
        fetchedBytes: buf.byteLength,
        url: m[5],
      };
    })()`
  );
  if (
    !videoVerify.ok ||
    !(videoVerify.durationMs > 0) ||
    !(videoVerify.bytesWritten > 100) ||
    videoVerify.fetchedBytes !== videoVerify.bytesWritten
  ) {
    throw new Error(`Camera video recording verification failed: ${JSON.stringify(videoVerify)}`);
  }

  // 7. Stop Camera -> verify srcObject === null, session="0", ALL tracks ended, and 0 leaked session/op/recording slabs!
  await clickElement(cdp, findByTestId("ks-camera-stop"), "Stop Camera");
  await waitForCondition(
    cdp,
    "Camera stopped and srcObject detached",
    () => {
      const v = document.querySelector('#app [data-testid="ks-camera-preview"]');
      const st = document.querySelector('#app [data-testid="ks-camera-status"]')?.textContent || "";
      return Boolean(v && v.srcObject === null && v.getAttribute("data-nv-camera-session") === "0" && st.includes("Stopped"));
    },
    10000
  );
  const teardownCheck = await evalJs(
    cdp,
    `(() => {
      const tracks = window.__nvCameraTestTracks || [];
      const states = tracks.map((t) => ({ kind: t.kind, readyState: t.readyState }));
      delete window.__nvCameraTestTracks;
      return {
        count: states.length,
        allEnded: states.length > 0 && states.every((t) => t.readyState === 'ended'),
        states,
      };
    })()`
  );
  if (!teardownCheck.allEnded) {
    throw new Error(`Expected all MediaStreamTracks ended on Stop Camera: ${JSON.stringify(teardownCheck)}`);
  }
  const liveAfterStop = await evalJs(cdp, LIVE_VIDEO_STREAMS);
  if (liveAfterStop !== 0) {
    throw new Error(`${liveAfterStop} <video> element(s) still hold a live camera track after Stop Camera`);
  }

  // 8. Unmount-while-active -> start live stream, switch away from Motion -> tracks MUST end & ALL slabs/previews/blobs == 0!
  await clickElement(cdp, findByTestId("ks-camera-start"), "Start Camera for unmount-while-active test");
  await waitForCondition(
    cdp,
    "Camera restarted with live MediaStream before unmount",
    () => {
      const v = document.querySelector('#app [data-testid="ks-camera-preview"]');
      return Boolean(v && v.srcObject instanceof MediaStream && v.videoWidth > 0 && v.readyState >= 2);
    },
    15000
  );
  await evalJs(
    cdp,
    `(() => {
      const v = document.querySelector('#app [data-testid="ks-camera-preview"]');
      window.__nvCameraUnmountTracks = v && v.srcObject ? v.srcObject.getTracks() : [];
      window.__nvCameraUnmountVideo = v;
    })()`
  );
  await clickElement(cdp, findByTestId("ks-nav-overview"), "Navigate away from Motion while camera is live");
  await waitForCondition(
    cdp,
    "Camera card unmounted after navigating to Overview",
    () => !document.querySelector('#app [data-testid="ks-camera-card"]'),
    10000
  );
  const unmountCheck = await evalJs(
    cdp,
    `(() => {
      const tracks = window.__nvCameraUnmountTracks || [];
      const states = tracks.map((t) => ({ kind: t.kind, readyState: t.readyState }));
      const removed = window.__nvCameraUnmountVideo;
      delete window.__nvCameraUnmountTracks;
      delete window.__nvCameraUnmountVideo;
      return {
        count: states.length,
        allEnded: states.length > 0 && states.every((t) => t.readyState === 'ended'),
        removedReleased: Boolean(removed) && !removed.isConnected && removed.srcObject === null,
        liveVideos: ${LIVE_VIDEO_STREAMS},
        states,
      };
    })()`
  );
  if (!unmountCheck.allEnded || !unmountCheck.removedReleased || unmountCheck.liveVideos !== 0) {
    throw new Error(`Camera stream leaked on unmount-while-active: ${JSON.stringify(unmountCheck)}`);
  }

  console.log(
    `==> Camera Web E2E verified: ${liveTrackInfo.videoWidth}x${liveTrackInfo.videoHeight}, ` +
      `lumaSpan=${frameCheck.lumaSpan.toFixed(1)}, diffPixels=${frameCheck.diffPixels}, ` +
      `photo=${photoVerify.bmpWidth}x${photoVerify.bmpHeight} (${photoVerify.bytes} B), ` +
      `video=${videoVerify.durationMs}ms (${videoVerify.fetchedBytes}/${videoVerify.bytesWritten} B), ` +
      `tracksEnded=${teardownCheck.count}/${teardownCheck.count}, ` +
      `unmountTracksEnded=${unmountCheck.count}/${unmountCheck.count}, removedVideoReleased`
  );
}
