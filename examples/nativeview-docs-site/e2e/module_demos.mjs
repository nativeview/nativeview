#!/usr/bin/env node
// Opens module pages in Chrome (desktop dark, desktop light, phone), uses their live demo and saves screenshots.
//   node examples/nativeview-docs-site/e2e/module_demos.mjs <distDir> --shots-dir <dir> [--only glass,video] [--origin https://nativeview.org]

import fs from "node:fs";
import path from "node:path";
import {
  assert,
  CdpSession,
  createPageCdp,
  findChromeBinary,
  launchHeadlessChrome,
  parseArgs,
  startStaticServer,
} from "./suites/harness.mjs";
import { realClick } from "./pass2.mjs";

const byId = (id) => `document.querySelector('[data-testid="${id}"]')`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const click = (cdp, id) => realClick(cdp, `[data-testid="${id}"]`);
const waitText = (cdp, id, text) =>
  cdp.waitFor(`(${byId(id)}?.textContent || "").includes(${JSON.stringify(text)})`, 3000, `${id} shows "${text}"`);

/** Share of sampled canvas pixels that are not transparent. */
const painted = (cdp, id) =>
  cdp.eval(`(() => {
    const el = ${byId(id)};
    const c = el?.tagName === "CANVAS" ? el : el?.querySelector("canvas");
    if (!c || !c.width) return -1;
    const copy = Object.assign(document.createElement("canvas"), { width: 64, height: 64 });
    const ctx = copy.getContext("2d");
    ctx.drawImage(c, 0, 0, 64, 64);
    const px = ctx.getImageData(0, 0, 64, 64).data;
    let n = 0;
    for (let i = 3; i < px.length; i += 4) n += px[i] > 0;
    return n / 4096;
  })()`);
const fingerprint = (cdp, id) =>
  cdp.eval(`(() => { const el = ${byId(id)}; return (el.tagName === "CANVAS" ? el : el.querySelector("canvas")).toDataURL(); })()`);
const loaded = (cdp, id) =>
  cdp.waitFor(`(() => { const i = ${byId(id)}; return !!i && i.complete && i.naturalWidth > 0; })()`, 5000, `${id} loaded`);

/** What a reader does with each demo; `shot(name)` saves the state in between. */
const demos = {
  webview: async (cdp, shot) => {
    const frame = `${byId("pickup-page")}`;
    assert(await cdp.eval(`${frame}.tagName === "IFRAME" && !${frame}.sandbox.contains("allow-same-origin")`), "a sandboxed frame");
    const press = async (y) => {
      const box = await cdp.eval(`(() => { const r = ${frame}.getBoundingClientRect(); return { x: r.left + 100, y: r.top }; })()`);
      const at = { x: box.x, y: box.y + y };
      if (cdp.touch) {
        await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
        await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        return;
      }
      for (const [type, buttons] of [["mousePressed", 1], ["mouseReleased", 0]])
        await cdp.send("Input.dispatchMouseEvent", { type, ...at, button: "left", buttons, clickCount: 1 });
    };
    assert(await cdp.eval(`${byId("pickup-order")}.disabled`), "nothing chosen yet");
    await press(110);
    await waitText(cdp, "pickup-chosen", "Central station");
    await press(40);
    await waitText(cdp, "pickup-chosen", "Harbor kiosk");
    await shot("chosen");
    await click(cdp, "pickup-order");
    await waitText(cdp, "pickup-chosen", "Ordered to Harbor kiosk");
  },
  filesystem: async (cdp, shot) => {
    const note = `${byId("note-text")}`;
    const field = `(${note}.matches("textarea, input") ? ${note} : ${note}.querySelector("textarea, input"))`;
    const type = async (text) => {
      await cdp.eval(`(${field}.focus(), ${field}.select())`);
      await cdp.send("Input.insertText", { text });
      await waitText(cdp, "note-status", "Edited");
    };
    const holds = (text) => cdp.waitFor(`${field}.value === ${JSON.stringify(text)}`, 3000, `the note reads "${text}"`);

    // Chrome's own dialogs, answered with real files of the page's private folder.
    await cdp.eval(`(() => {
      const file = async (name, create) => (await navigator.storage.getDirectory()).getFileHandle(name, { create });
      window.showSaveFilePicker = () => file("Trip ✈.txt", true);
      window.showOpenFilePicker = async () => [await file("Trip ✈.txt", false)];
    })()`);
    await type("Zürich 8:15 ✈");
    await click(cdp, "note-save");
    await waitText(cdp, "note-status", "Saved");
    await type("something else");
    await click(cdp, "note-open");
    await holds("Zürich 8:15 ✈");
    await waitText(cdp, "note-status", "Opened");
    await waitText(cdp, "pg-mod-filesystem-root", "Trip ✈.txt");
    await shot("opened");

    await cdp.eval(`window.showOpenFilePicker = async () => { throw new DOMException("closed", "AbortError"); }`);
    await click(cdp, "note-open");
    await sleep(200);
    await holds("Zürich 8:15 ✈");

    // Safari and Firefox have no such dialogs: a file field and a download take their place.
    await cdp.send("Page.setInterceptFileChooserDialog", { enabled: true });
    await cdp.eval(`(() => {
      window.showSaveFilePicker = window.showOpenFilePicker = undefined;
      const create = URL.createObjectURL;
      URL.createObjectURL = (blob) => (blob.text().then((text) => (window.__saved = text)), create.call(URL, blob));
      HTMLAnchorElement.prototype.click = function () { window.__name = this.download; };
    })()`);
    await type("Lunch at 1");
    await click(cdp, "note-save");
    await cdp.waitFor(`window.__saved === "Lunch at 1" && window.__name === "Trip ✈.txt"`, 3000, "the note is downloaded");
    const choose = async (name, bytes) => {
      const file = path.join(shotsDir, name);
      fs.writeFileSync(file, bytes);
      await click(cdp, "note-open");
      await cdp.waitFor(`!!document.querySelector("body > input[type=file]")`, 3000, "a file field");
      const { root } = await cdp.send("DOM.getDocument");
      const { nodeId } = await cdp.send("DOM.querySelector", { nodeId: root.nodeId, selector: "body > input[type=file]" });
      await cdp.send("DOM.setFileInputFiles", { nodeId, files: [file] });
    };
    await choose("list.md", "- milk");
    await holds("- milk");
    await waitText(cdp, "pg-mod-filesystem-root", "list.md");
    await choose("photo.txt", Buffer.from([0xff, 0xd8, 0xff]));
    await waitText(cdp, "note-status", "This file is not text");
    await holds("- milk");
  },
  linking: async (cdp, shot) => {
    const rows = await cdp.eval(`[0, 1, 2, 3].map((i) => document.querySelector(\`[data-testid="contact-\${i}"]\`))
      .map((a) => ({ tag: a.tagName, scheme: a.protocol, target: a.target, rel: a.rel, line: getComputedStyle(a).textDecorationLine }))`);
    assert(rows.map((row) => row.scheme).join(" ") === "https: tel: mailto: https:", `schemes: ${JSON.stringify(rows)}`);
    for (const row of rows) {
      assert(row.tag === "A" && row.target === "_blank" && row.rel.includes("noopener"), `a real link: ${JSON.stringify(row)}`);
    }
    await cdp.eval(`${byId("contact-0")}.focus({ focusVisible: true })`);
    for (const type of ["rawKeyDown", "keyUp"]) {
      await cdp.send("Input.dispatchKeyEvent", { type, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
    }
    const focused = await cdp.eval(`(() => { const row = ${byId("contact-1")}; const { outlineStyle, outlineWidth } = getComputedStyle(row);
      return { active: document.activeElement === row, visible: row.matches(":focus-visible"), ring: outlineStyle !== "none" && parseFloat(outlineWidth) > 0 }; })()`);
    assert(focused.active && focused.visible && focused.ring, `Tab reaches the next row and shows a ring: ${JSON.stringify(focused)}`);
    await shot("focused");
  },
  "media-picker": async (cdp, shot) => {
    await cdp.send("Page.setInterceptFileChooserDialog", { enabled: true });
    const media = path.join(import.meta.dirname, "../assets/media");
    const dialog = async () => {
      await click(cdp, "photo-add");
      await cdp.waitFor(`!!document.querySelector("body > input[type=file]")`, 3000, "a file field");
      const { root } = await cdp.send("DOM.getDocument");
      return cdp.send("DOM.querySelector", { nodeId: root.nodeId, selector: "body > input[type=file]" });
    };
    const add = async (...names) => {
      const { nodeId } = await dialog();
      await cdp.send("DOM.setFileInputFiles", { nodeId, files: names.map((name) => path.join(media, name)) });
    };
    const shown = (place) => {
      const el = byId(`photo-web-${place}`);
      const img = `(${el}?.matches("img") ? ${el} : ${el}?.querySelector("img"))`;
      return cdp.waitFor(`${img}?.naturalWidth > 0 && ${img}.src.startsWith("blob:")`, 3000, `photo ${place} is shown`);
    };
    await waitText(cdp, "photo-count", "No photos yet");
    await dialog();
    await cdp.eval(`document.querySelector("body > input[type=file]").dispatchEvent(new Event("cancel"))`);
    await waitText(cdp, "photo-count", "No photos yet");
    await add("lake.jpg", "dunes.jpg");
    await waitText(cdp, "photo-count", "2 of 4 photos");
    await shown(1);
    await shown(2);
    await shot("added");
    await add("night.jpg", "lake.jpg", "dunes.jpg");
    await waitText(cdp, "photo-count", "4 of 4 photos");
    assert(await cdp.eval(`${byId("photo-add")}.disabled`), "no room for a fifth");
    await shown(4);
    await shot("full");
    await click(cdp, "photo-web-1-remove");
    await waitText(cdp, "photo-count", "3 of 4 photos");
    assert(!(await cdp.eval(`${byId("photo-add")}.disabled`)), "room again");
  },
  share: async (cdp, shot) => {
    const reload = async (script) => {
      await cdp.send("Page.addScriptToEvaluateOnNewDocument", { source: script });
      await cdp.send("Page.reload");
      await sleep(500);
      await cdp.waitFor(`!!window.__NV_DOCS__ && !!${byId("event-share")}`, 15000, "the demo is back");
      await cdp.eval(`${byId("event-share")}.scrollIntoView({ block: "center" })`);
    };
    await cdp.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    await reload(`Navigator.prototype.share = Navigator.prototype.canShare = undefined;
      navigator.clipboard.writeText = async (text) => { window.__copied = text; };`);
    await waitText(cdp, "event-share", "Copy link");
    await click(cdp, "event-share");
    await waitText(cdp, "event-status", "Link copied");
    await shot("copied");

    await reload(`Navigator.prototype.canShare = () => true;
      Navigator.prototype.share = async (data) => {
        window.__shared = data;
        if (window.__close) throw new DOMException("closed", "AbortError");
      };`);
    await waitText(cdp, "event-share", "Share");
    await cdp.eval(`window.__close = true`);
    await click(cdp, "event-share");
    await cdp.waitFor(`!!window.__shared`, 3000, "the sheet opens");
    await sleep(100);
    assert((await cdp.eval(`${byId("event-status")}.textContent`)) === "", "a closed sheet shared nothing");
    await cdp.eval(`window.__close = false`);
    await click(cdp, "event-share");
    await waitText(cdp, "event-status", "Shared");
    const shared = await cdp.eval(`window.__shared`);
    assert(shared.title === "Jazz in the Park" && shared.url.endsWith("/jazz-in-the-park"), `shared: ${JSON.stringify(shared)}`);
    await shot("shared");
  },
  haptics: async (cdp, shot) => {
    const last = () => cdp.eval(`JSON.stringify(window.__buzz.at(-1))`);
    await cdp.eval(`window.__buzz = []; Navigator.prototype.vibrate = (pattern) => !!window.__buzz.push(pattern)`);
    const buzzes = (count, why) => cdp.waitFor(`window.__buzz.length === ${count}`, 3000, why);
    const guests = (count) => waitText(cdp, "guests-count", count === 1 ? "1 guest" : `${count} guests`);
    let presses = 0;
    const press = async (button, expected) => {
      await click(cdp, button);
      await buzzes(++presses, `press ${presses} buzzes once`);
      await guests(expected);
      return last();
    };
    const tick = await press("guests-more", 3);
    for (let count = 4; count <= 8; count++) assert((await press("guests-more", count)) === tick, `a tick up to ${count}`);
    const stop = await press("guests-more", 8);
    assert(stop !== tick, `a hard stop feels different: ${stop}`);
    for (let count = 7; count >= 1; count--) assert((await press("guests-less", count)) === tick, `a tick down to ${count}`);
    assert((await press("guests-less", 1)) === stop, "the same hard stop at the other end");
    await click(cdp, "guests-book");
    await waitText(cdp, "guests-book", "Table booked");
    await buzzes(++presses, "the booking buzzes");
    assert(![tick, stop].includes(await last()), "a booking has its own pattern");
    // Tapping a limit button after booking plays the hard stop without un-booking the table.
    assert((await press("guests-less", 1)) === stop, "limit tap stays at 1 guest");
    await waitText(cdp, "guests-book", "Table booked");
    await shot("booked");
    // Desktop browsers without navigator.vibrate still update cleanly without throwing.
    await cdp.eval(`Navigator.prototype.vibrate = undefined`);
    await click(cdp, "guests-more");
    await guests(2);
    await waitText(cdp, "guests-book", "Book a table");
    // iOS Safari overlay path: dynamic label updates must preserve `<label data-nv-decoration data-nv-haptic>`.
    const { identifier } = await cdp.send("Page.addScriptToEvaluateOnNewDocument", {
      source: "window.__NV_FORCE_IOS_HAPTIC_OVERLAY = true;",
    });
    try {
      await cdp.navigate(`${cdp.origin}/docs/modules/haptics/`);
      await cdp.waitFor(`!!window.__NV_DOCS__ && !!${byId("guests-book")}`, 15000, "ios overlay reload");
      const hasOverlay = `!!${byId("guests-book")}.querySelector('label[data-nv-decoration][data-nv-haptic]')`;
      await cdp.waitFor(hasOverlay, 5000, "ios haptic overlay attached before booking");
      await click(cdp, "guests-book");
      await waitText(cdp, "guests-book", "Table booked");
      assert(await cdp.eval(hasOverlay), "ios haptic overlay must survive button label update");
    } finally {
      await cdp.send("Page.removeScriptToEvaluateOnNewDocument", { identifier });
    }
  },
  notifications: async (cdp, shot) => {
    const { origin } = new URL(await cdp.eval(`location.href`));
    const allow = (setting) => cdp.send("Browser.setPermission", { origin, permission: { name: "notifications" }, setting });
    const clearShown = () =>
      cdp.eval(`navigator.serviceWorker.getRegistration().then((reg) => reg ? reg.getNotifications().then((all) => all.forEach((n) => n.close())) : undefined)`);
    await cdp.waitFor(`navigator.serviceWorker.getRegistration().then((reg) => !!reg?.active)`, 10000, "the worker runs");
    await clearShown();
    try {
      await waitText(cdp, "tea-status", "Takes 5 seconds in this demo");
      // Dismissed prompt (`default` -> NotDetermined) offers retry instead of blaming settings.
      await cdp.eval(`window.__origPerm = Notification.requestPermission.bind(Notification); Notification.requestPermission = () => Promise.resolve("default");`);
      await click(cdp, "tea-remind");
      await waitText(cdp, "tea-status", "Allow notifications when asked to get the reminder");
      await cdp.eval(`Notification.requestPermission = window.__origPerm;`);
      await allow("denied");
      await click(cdp, "tea-remind");
      await waitText(cdp, "tea-status", "Allow notifications in the settings to get the reminder");
      await shot("denied");
      await allow("granted");
      await click(cdp, "tea-remind");
      await waitText(cdp, "tea-status", "Set. You can look at something else now.");
      await shot("set");
      // Re-clicking resets the timer with visible feedback; cancelling clears it cleanly.
      await click(cdp, "tea-remind");
      await waitText(cdp, "tea-status", "Reset for 5 seconds from now.");
      await click(cdp, "tea-cancel");
      await waitText(cdp, "tea-status", "Reminder cancelled.");
      // Schedule again and verify the delivered notification's title, body, and tag.
      await cdp.eval(`(() => {
        window.__nvNotifSettled = false;
        window.__nvOrigShowNotif = ServiceWorkerRegistration.prototype.showNotification;
        ServiceWorkerRegistration.prototype.showNotification = function (...args) {
          return window.__nvOrigShowNotif.apply(this, args).then((res) => {
            window.__nvNotifSettled = true;
            return res;
          });
        };
      })()`);
      await click(cdp, "tea-remind");
      await waitText(cdp, "tea-status", "Set. You can look at something else now.");
      const shown = `navigator.serviceWorker.getRegistration().then((reg) => reg.getNotifications()).then((all) => JSON.stringify(all.map((one) => ({ title: one.title, body: one.body, tag: one.tag }))))`;
      assert((await cdp.eval(shown)) === "[]", "nothing before the time is up");
      // Wait for showNotification() to resolve, then wait past Chromium's quiet window before
      // reading getNotifications() once (polling while in flight drops undisplayed records; see UPSTREAM.md).
      await cdp.waitFor(`window.__nvNotifSettled === true`, 8000, "showNotification settled");
      await sleep(1600);
      const list = JSON.parse(await cdp.eval(shown));
      assert(
        list.length === 1 &&
          list[0].title === "Your tea is ready" &&
          list[0].body === "Take the leaves out now." &&
          list[0].tag === "tea",
        `expected one delivered tea notification, got ${JSON.stringify(list)}`,
      );
    } finally {
      await cdp.eval(`if (window.__nvOrigShowNotif) { ServiceWorkerRegistration.prototype.showNotification = window.__nvOrigShowNotif; delete window.__nvOrigShowNotif; }`).catch(() => {});
      await clearShown().catch(() => {});
    }
  },
  accessibility: async (cdp, shot) => {
    const attr = (id, name) => cdp.eval(`${byId(id)}?.getAttribute(${JSON.stringify(name)})`);
    const pressKey = async (key, code, vk) => {
      const text = key === "Enter" ? "\r" : key === " " ? " " : undefined;
      await cdp.send("Input.dispatchKeyEvent", {
        type: text ? "keyDown" : "rawKeyDown",
        key,
        code,
        ...(text ? { text } : {}),
        windowsVirtualKeyCode: vk,
      });
      await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode: vk });
    };
    await cdp.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    assert((await attr("departures-table", "aria-rowcount")) === "5", "5 rows including header");
    assert((await attr("departures-table", "aria-colcount")) === "3", "3 columns");
    assert((await attr("departures-filters", "aria-orientation")) === "horizontal", "horizontal radio group");
    assert((await attr("departures-sort-minutes-cell", "aria-sort")) === "ascending", "starts sorted by leaves in");
    assert((await attr("departures-sort-minutes-cell", "aria-rowindex")) === "1", "header rowindex 1");
    assert((await attr("departures-sort-minutes-cell", "aria-colindex")) === "3", "minutes colindex 3");
    assert((await attr("departures-row-0", "aria-rowindex")) === "2", "first data rowindex 2");
    assert((await attr("departures-filter-all", "aria-posinset")) === "1" && (await attr("departures-filter-all", "aria-setsize")) === "3", "radio set position");
    assert((await attr("departures-filter-all", "tabindex")) === "0", "active radio has tabindex 0");
    assert((await attr("departures-filter-soon", "tabindex")) === "-1", "inactive radio has tabindex -1");
    // WAI-ARIA RadioGroup keyboard roving focus: ArrowRight, End, Home.
    await cdp.eval(`${byId("departures-filter-all")}.focus()`);
    await pressKey("ArrowRight", "ArrowRight", 39);
    await cdp.waitFor(`document.activeElement === ${byId("departures-filter-soon")}`, 3000, "ArrowRight moves focus to soon");
    assert((await attr("departures-filter-soon", "aria-checked")) === "true", "ArrowRight selects soon");
    assert((await attr("departures-table", "aria-rowcount")) === "4", "rowcount updates to 4");
    await pressKey("End", "End", 35);
    await cdp.waitFor(`document.activeElement === ${byId("departures-filter-low")}`, 3000, "End moves focus to low");
    assert((await attr("departures-filter-low", "aria-checked")) === "true", "End selects low platforms");
    assert((await attr("departures-table", "aria-rowcount")) === "3", "rowcount updates to 3");
    await pressKey("Home", "Home", 36);
    await cdp.waitFor(`document.activeElement === ${byId("departures-filter-all")}`, 3000, "Home moves focus back to all");
    assert((await attr("departures-table", "aria-rowcount")) === "5", "rowcount restored to 5");
    // Keyboard sort on column header button via Enter, then click to reverse.
    await cdp.eval(`${byId("departures-sort-destination")}.focus()`);
    await pressKey("Enter", "Enter", 13);
    await waitText(cdp, "departures-row-0", "Hamburg Hbf");
    assert((await attr("departures-sort-destination-cell", "aria-sort")) === "ascending", "destination ascending");
    assert((await attr("departures-sort-minutes-cell", "aria-sort")) === "none", "previous sort cleared");
    await click(cdp, "departures-sort-destination");
    await waitText(cdp, "departures-row-0", "Zurich HB");
    assert((await attr("departures-sort-destination-cell", "aria-sort")) === "descending", "destination descending");
    await click(cdp, "departures-filter-soon");
    await waitText(cdp, "departures-status", "3 trains");
    assert((await attr("departures-table", "aria-rowcount")) === "4", "rowcount tracks filter");
    assert((await attr("departures-filter-soon", "aria-checked")) === "true", "radio checked updates");
    await shot("sorted");
  },
  inspector: async (cdp, shot) => {
    const hasOverlay = `!!document.querySelector('[data-nv-inspector-host]')`;
    const pressEscape = async () => {
      for (const type of ["rawKeyDown", "keyUp"]) {
        await cdp.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      }
    };
    await cdp.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    assert(!(await cdp.eval(hasOverlay)), "inspector starts closed");
    await click(cdp, "inspector-add-seat");
    await waitText(cdp, "inspector-seats", "3 seats");
    await click(cdp, "inspector-padding");
    await waitText(cdp, "inspector-padding", "Compact padding");
    await click(cdp, "inspector-toggle");
    await cdp.waitFor(hasOverlay, 10000, "live inspector ShadowRoot overlay mounts");
    await waitText(cdp, "inspector-toggle", "Close inspector");
    // Pin the stacking-context badge to exit picker mode and verify live box-model geometry.
    await click(cdp, "inspector-badge");
    await cdp.waitFor(
      `(() => {
        const sr = document.querySelector('[data-nv-inspector-host]')?.shadowRoot;
        const nid = sr?.querySelector('[data-role="box-model"]')?.getAttribute("data-node-id");
        if (!nid) return false;
        const target = document.querySelector('[data-nv-id="' + nid + '"]');
        return !!target && ${byId("inspector-badge")}.contains(target);
      })()`,
      3000,
      "box-model pins a node inside inspector-badge",
    );
    // Enable SC badges from the ShadowRoot HUD -> confirms our z_index(2) badge renders `SC z=2`.
    await cdp.eval(`document.querySelector('[data-nv-inspector-host]')?.shadowRoot?.querySelector('[data-flag="sc"]')?.click()`);
    await cdp.waitFor(
      `[...(document.querySelector('[data-nv-inspector-host]')?.shadowRoot?.querySelectorAll('[data-role="sc-layer"] .sc[data-active="1"]') || [])].some((el) => (el.textContent || "").includes("z=2"))`,
      3000,
      "active stacking-context badge shows SC z=2",
    );
    await shot("inspecting");
    // First Escape unpins the box model; second Escape closes the inspector and syncs the button.
    await pressEscape();
    await cdp.waitFor(
      `!document.querySelector('[data-nv-inspector-host]')?.shadowRoot?.querySelector('[data-role="box-model"]')?.getAttribute("data-node-id")`,
      3000,
      "first Escape unpins box model",
    );
    assert(await cdp.eval(hasOverlay), "inspector stays open after unpinning");
    await pressEscape();
    await cdp.waitFor(`!(${hasOverlay})`, 5000, "second Escape closes inspector overlay");
    await waitText(cdp, "inspector-toggle", "Inspect this card");
    // Re-open and close via the ShadowRoot HUD × button -> demo toggle button stays synced.
    await click(cdp, "inspector-toggle");
    await cdp.waitFor(hasOverlay, 5000, "inspector re-opens cleanly");
    await waitText(cdp, "inspector-toggle", "Close inspector");
    await cdp.eval(`document.querySelector('[data-nv-inspector-host]')?.shadowRoot?.querySelector('[data-flag="close"]')?.click()`);
    await cdp.waitFor(`!(${hasOverlay})`, 5000, "HUD close button unmounts overlay");
    await waitText(cdp, "inspector-toggle", "Inspect this card");
  },
  island: async (cdp, shot) => {
    const attr = (id, name) => cdp.eval(`${byId(id)}?.getAttribute(${JSON.stringify(name)})`);
    assert((await attr("island-region", "data-nv-island")) === "demo-comments-1", "initial island id");
    assert((await attr("island-region", "data-nv-hydrate")) === "interaction", "interaction directive");
    assert((await attr("island-region", "data-nv-hydrated")) === null, "starts asleep");
    await waitText(cdp, "island-badge", "Sleeping");
    // Pausing while sleeping disarms the watcher and disables the action button.
    await click(cdp, "island-pause");
    await waitText(cdp, "island-badge", "Paused");
    assert(await cdp.eval(`${byId("island-helpful")}.disabled`), "helpful button disabled while paused");
    await click(cdp, "island-region");
    await sleep(150);
    assert((await attr("island-region", "data-nv-hydrated")) === null, "paused sleeping card must not hydrate on tap");
    await waitText(cdp, "island-badge", "Paused");
    await click(cdp, "island-pause");
    await waitText(cdp, "island-badge", "Sleeping");
    // Tapping once resumed wakes the island and handles the button click.
    await click(cdp, "island-helpful");
    await cdp.waitFor(`${byId("island-region")}?.getAttribute("data-nv-hydrated") === "true"`, 3000, "region hydrates on interaction");
    await waitText(cdp, "island-badge", "Awake");
    await waitText(cdp, "island-helpful", "Helpful (4)");
    await shot("awake");
    // Direct Reset while awake remounts a fresh sleeping region.
    await click(cdp, "island-reset");
    await cdp.waitFor(`${byId("island-region")}?.getAttribute("data-nv-island") === "demo-comments-2" && ${byId("island-region")}?.getAttribute("data-nv-hydrated") === null`, 3000, "direct reset remounts fresh sleeping region");
    await waitText(cdp, "island-badge", "Sleeping");
    await waitText(cdp, "island-helpful", "Helpful (3)");
    // Deferred Reset while paused queues remount until Resume.
    await click(cdp, "island-pause");
    await waitText(cdp, "island-badge", "Paused");
    await click(cdp, "island-reset");
    await waitText(cdp, "island-badge", "Paused (reset queued)");
    await click(cdp, "island-pause");
    await cdp.waitFor(`${byId("island-region")}?.getAttribute("data-nv-island") === "demo-comments-3" && ${byId("island-region")}?.getAttribute("data-nv-hydrated") === null`, 3000, "resume remounts fresh sleeping region");
    await waitText(cdp, "island-badge", "Sleeping");
    await waitText(cdp, "island-helpful", "Helpful (3)");
    // Both Idle and Load triggers hydrate automatically.
    await click(cdp, "pg-mod-island-wake-option-idle");
    await cdp.waitFor(`${byId("island-region")}?.getAttribute("data-nv-hydrate") === "idle" && ${byId("island-region")}?.getAttribute("data-nv-hydrated") === "true"`, 4000, "idle trigger hydrates automatically");
    await waitText(cdp, "island-badge", "Awake");
    await click(cdp, "pg-mod-island-wake-option-load");
    await cdp.waitFor(`${byId("island-region")}?.getAttribute("data-nv-hydrate") === "load" && ${byId("island-region")}?.getAttribute("data-nv-hydrated") === "true"`, 3000, "load trigger hydrates automatically");
    await waitText(cdp, "island-badge", "Awake");
  },
  "web-element": async (cdp, shot) => {
    const bar = byId("uptime-bar");
    await cdp.waitFor(
      `(() => { const el = ${bar}; return el && el.tagName.toLowerCase() === "nv-uptime-bar" && !!el.shadowRoot && el.classList.contains("upgraded"); })()`,
      5000,
      "custom element upgraded with Shadow DOM",
    );
    assert((await cdp.eval(`${bar}.getAttribute("role")`)) === "group", "uptime bar exposes group role for aria-label");
    assert((await cdp.eval(`${bar}.getAttribute("status")`)) === "operational", "starts operational");
    assert((await cdp.eval(`${byId("uptime-set-ok")}.getAttribute("aria-pressed")`)) === "true", "operational pressed");
    assert((await cdp.eval(`${bar}.getAttribute("incident")`)) === null, "no initial incident");
    await click(cdp, "uptime-set-warn");
    await cdp.waitFor(`${bar}.getAttribute("status") === "degraded" && ${bar}.getAttribute("incident") === "Elevated queue wait"`, 3000, "degraded attrs synced");
    assert((await cdp.eval(`${byId("uptime-set-warn")}.getAttribute("aria-pressed")`)) === "true", "degraded pressed");
    assert(await cdp.eval(`${bar}.classList.contains("is-warn") && ${bar}.classList.contains("upgraded")`), "upgraded class survives WebElement::classes update");
    await click(cdp, "pg-mod-web-element-region-option-tokyo");
    await cdp.waitFor(`${bar}.getAttribute("region") === "Tokyo" && (${bar}.shadowRoot.textContent || "").includes("Tokyo · Degraded")`, 3000, "shadow DOM reflects Tokyo degraded");
    await sleep(220); // allow 160ms bar color/height CSS transition to settle before screenshot
    await shot("degraded");
    await click(cdp, "uptime-set-down");
    await cdp.waitFor(`${bar}.getAttribute("status") === "outage" && ${bar}.getAttribute("latency") === "No response" && ${bar}.classList.contains("is-down")`, 3000, "outage state synced");
    await click(cdp, "uptime-density");
    await cdp.waitFor(`${byId("uptime-density")}.getAttribute("aria-pressed") === "true" && (${byId("uptime-density")}.textContent || "").trim() === "Roomy"`, 2000, "density toggle pressed with stable label");
    assert(await cdp.eval(`${bar}.classList.contains("upgraded")`), "upgraded class survives TypedStyle padding commit");
    await click(cdp, "uptime-set-ok");
    await cdp.waitFor(`${bar}.getAttribute("status") === "operational" && ${bar}.getAttribute("incident") === null`, 3000, "incident attr cleanly removed");
    await waitText(cdp, "uptime-summary", "Tokyo · Operational (42 ms)");
  },
  assets: async (cdp, shot) => {
    await loaded(cdp, "asset-preview-image");
    assert((await cdp.eval(`${byId("asset-pick-lake")}.getAttribute("aria-pressed")`)) === "true", "lake active");
    await waitText(cdp, "asset-resolved", "docs/media/lake.jpg");
    await click(cdp, "asset-pick-dunes");
    await cdp.waitFor(`(${byId("asset-preview-image")}?.getAttribute("src") || "").includes("dunes.jpg")`, 3000, "switches to dunes");
    await loaded(cdp, "asset-preview-image");
    await shot("dunes");
    await click(cdp, "asset-pick-night");
    await cdp.waitFor(`(${byId("asset-preview-image")}?.getAttribute("src") || "").includes("night.jpg")`, 3000, "switches to night");
    await loaded(cdp, "asset-preview-image");
    await click(cdp, "asset-pick-spaces");
    await waitText(cdp, "asset-preview-encoded", "lake%20view.jpg");
    await shot("encoded");
    await click(cdp, "asset-pick-escape");
    await waitText(cdp, "asset-preview-blocked", "PathTraversal");
    await shot("blocked");
  },
  tv: async (cdp, shot) => {
    const pressKey = async (key, code, vk, modifiers = 0) => {
      const text = key === "Enter" ? "\r" : undefined;
      await cdp.send("Input.dispatchKeyEvent", {
        type: text ? "keyDown" : "rawKeyDown",
        key,
        code,
        modifiers,
        ...(text ? { text } : {}),
        windowsVirtualKeyCode: vk,
      });
      await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, modifiers, windowsVirtualKeyCode: vk });
    };
    await cdp.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    assert((await cdp.eval(`${byId("tv-card-1")}?.getAttribute("aria-selected")`)) === "true", "card 1 selected initially");
    assert(
      await cdp.eval(`(() => { const s = ${byId("tv-screen")}; const c = ${byId("tv-card-1")}; return s?.getAttribute("aria-activedescendant") === "tv-card-1" && document.getElementById("tv-card-1") === c; })()`),
      "activedescendant resolves to card 1 DOM element",
    );
    await cdp.eval(`${byId("tv-screen")}.focus()`);
    // Modifier shortcuts (Ctrl+ArrowRight) pass through without moving focus.
    await pressKey("ArrowRight", "ArrowRight", 39, 2);
    await sleep(60);
    assert((await cdp.eval(`${byId("tv-card-1")}?.getAttribute("aria-selected")`)) === "true", "Ctrl+ArrowRight ignored");
    await pressKey("ArrowRight", "ArrowRight", 39);
    await pressKey("ArrowRight", "ArrowRight", 39);
    await cdp.waitFor(`(() => { const s = ${byId("tv-screen")}; const c = ${byId("tv-card-3")}; return c?.getAttribute("aria-selected") === "true" && s?.getAttribute("aria-activedescendant") === "tv-card-3" && document.getElementById("tv-card-3") === c; })()`, 3000, "ArrowRight reaches card 3 and resolves activedescendant");
    await pressKey("ArrowDown", "ArrowDown", 40);
    await pressKey("ArrowLeft", "ArrowLeft", 37);
    await cdp.waitFor(`${byId("tv-card-5")}?.getAttribute("aria-selected") === "true"`, 3000, "moves to row 2 card 5");
    await pressKey("ArrowUp", "ArrowUp", 38);
    await cdp.waitFor(`${byId("tv-card-3")}?.getAttribute("aria-selected") === "true"`, 3000, "row 1 LRU memory restores card 3");
    await pressKey("Enter", "Enter", 13);
    await waitText(cdp, "tv-status", "Playing Glass City");
    // Moving while playing cleanly returns to browse state instead of leaving status desynced.
    await pressKey("ArrowLeft", "ArrowLeft", 37);
    await waitText(cdp, "tv-status", "Focused: Night Harbor");
    // Direct card click focuses and plays that card; Escape exits playback.
    await click(cdp, "tv-card-4");
    await waitText(cdp, "tv-status", "Playing Deep Current");
    await pressKey("Escape", "Escape", 27);
    await waitText(cdp, "tv-status", "Focused: Deep Current");
    await click(cdp, "pg-mod-tv-overscan-option-on");
    await cdp.waitFor(`getComputedStyle(${byId("tv-overscan-frame")}).borderTopWidth !== "0px"`, 3000, "title-safe frame visible");
    // Verify true 5% overscan inset (~17px x ~9.6px) and clearance outside cards.
    const geom = await cdp.eval(`(() => {
      const s = ${byId("tv-screen")}.getBoundingClientRect();
      const f = ${byId("tv-overscan-frame")}.getBoundingClientRect();
      const c1 = ${byId("tv-card-1")}.getBoundingClientRect();
      return { ix: f.left - s.left, iy: f.top - s.top, clearLeft: c1.left - f.left, clearTop: c1.top - f.top };
    })()`);
    assert(geom.ix >= 14 && geom.ix <= 22 && geom.iy >= 7 && geom.iy <= 14, `5% overscan insets: ${JSON.stringify(geom)}`);
    assert(geom.clearLeft >= 4 && geom.clearTop >= 12, `cards clear safe-frame border: ${JSON.stringify(geom)}`);
    await shot("overscan");
    await click(cdp, "tv-dpad-up");
    await cdp.waitFor(`${byId("tv-card-2")}?.getAttribute("aria-selected") === "true"`, 3000, "D-Pad button restores row 1 memory");
  },
  "scroll-physics": async (cdp, shot) => {
    const cardW = () => cdp.eval(`${byId("scroll-viewport")}.getBoundingClientRect().width`);
    const offset = () =>
      cdp.eval(`${byId("scroll-track")}.getBoundingClientRect().left - ${byId("scroll-viewport")}.getBoundingClientRect().left`);
    const rests = (x) =>
      cdp.waitFor(
        `Math.abs(${byId("scroll-track")}.getBoundingClientRect().left - ${byId("scroll-viewport")}.getBoundingClientRect().left - (${x})) < 2`,
        3000,
        `scroll track rests at ${x}`,
      );
    const w = await cardW();
    await waitText(cdp, "scroll-status", "Chapter 1 of 3 · rubber-band");
    await click(cdp, "scroll-pull-edge");
    await waitText(cdp, "scroll-status", "stretched");
    await rests(0);
    // Switching to Windows immediately clears stale Apple stretch readout.
    await click(cdp, "pg-mod-scroll-physics-profile-option-windows");
    await waitText(cdp, "scroll-status", "hard clamp");
    assert(!(await cdp.eval(`(${byId("scroll-status")}?.textContent || "").includes("stretched")`)), "switching to Windows clears stale stretch");
    await click(cdp, "scroll-pull-edge");
    await waitText(cdp, "scroll-status", "Chapter 1 of 3 · hard clamp");
    assert(!(await cdp.eval(`(${byId("scroll-status")}?.textContent || "").includes("stretched")`)), "Windows clamps hard without rubber-band stretch");
    await shot("windows");
    // Back to Apple -> Next -> Chapter 2 settled screenshot -> Next -> Chapter 3 trailing edge pull.
    await click(cdp, "pg-mod-scroll-physics-profile-option-apple");
    await waitText(cdp, "scroll-status", "rubber-band");
    await click(cdp, "scroll-next");
    await waitText(cdp, "scroll-status", "Chapter 2 of 3");
    await rests(-w);
    await shot("chapter2");
    await click(cdp, "scroll-next");
    await waitText(cdp, "scroll-status", "Chapter 3 of 3");
    await rests(-2 * w);
    await click(cdp, "scroll-pull-edge");
    await waitText(cdp, "scroll-status", "Chapter 3 of 3 · rubber-band stretched");
    await rests(-2 * w);
    await click(cdp, "scroll-prev");
    await click(cdp, "scroll-prev");
    await rests(0);
    // Real horizontal drag gesture under Apple tracks the finger and settles on Chapter 2.
    const box = await cdp.eval(`(() => { const r = ${byId("scroll-viewport")}.getBoundingClientRect(); return { x: r.left, y: r.top + r.height / 2 }; })()`);
    const finger = (type, dx) =>
      cdp.touch
        ? cdp.send("Input.dispatchTouchEvent", {
            type: { down: "touchStart", move: "touchMove", up: "touchEnd" }[type],
            touchPoints: type === "up" ? [] : [{ x: box.x + dx, y: box.y }],
          })
        : cdp.send("Input.dispatchMouseEvent", {
            type: { down: "mousePressed", move: "mouseMoved", up: "mouseReleased" }[type],
            x: box.x + dx,
            y: box.y,
            button: "left",
            buttons: type === "up" ? 0 : 1,
            clickCount: 1,
          });
    await finger("down", 240);
    for (let i = 1; i <= 8; i++) {
      await finger("move", 240 - (140 * i) / 8);
      await sleep(30);
    }
    const mid = await offset();
    assert(mid < -80 && mid > -220, `scroll track follows horizontal drag: ${mid}`);
    await finger("up", 100);
    await waitText(cdp, "scroll-status", "Chapter 2 of 3");
    await rests(-w);
    // Pull right past Chapter 1 edge under Apple -> rubber-band resists asymptotically and rebounds.
    await click(cdp, "scroll-prev");
    await rests(0);
    await finger("down", 60);
    for (let i = 1; i <= 6; i++) {
      await finger("move", 60 + (140 * i) / 6);
      await sleep(20);
    }
    const pulled = await offset();
    assert(pulled > 20 && pulled < 120, `Apple rubber-bands past leading edge: ${pulled}`);
    await finger("up", 200);
    await rests(0);
    // Mid-flight interruption: launch spring to Chapter 2, catch genuinely mid-flight after pan
    // engages, and reverse back to Chapter 1.
    await click(cdp, "scroll-next");
    await cdp.eval(`new Promise((resolve, reject) => {
      const deadline = performance.now() + 2000;
      const step = () => {
        const x = ${byId("scroll-track")}.getBoundingClientRect().left - ${byId("scroll-viewport")}.getBoundingClientRect().left;
        if (x < -10 && x > -(${w}) + 10) return resolve(x);
        if (performance.now() > deadline) return reject(new Error("spring never entered mid-flight: " + x));
        requestAnimationFrame(step);
      };
      requestAnimationFrame(step);
    })`);
    await finger("down", 120);
    await finger("move", 136);
    const caught = await offset();
    assert(caught < -5 && caught > -w + 25, `caught genuinely mid-flight after pan engage: ${caught} (w=${w})`);
    for (let i = 1; i <= 4; i++) {
      await finger("move", 136 + (80 * i) / 4);
      await sleep(20);
    }
    await finger("up", 216);
    await waitText(cdp, "scroll-status", "Chapter 1 of 3");
    await rests(0);
    // OS prefers-reduced-motion: reduce snaps both Pull edge and chapter spring jumps immediately.
    await media(cdp, cdp.scheme, "reduce");
    await sleep(120);
    await click(cdp, "scroll-pull-edge");
    await waitText(cdp, "scroll-status", "Chapter 1 of 3 · rubber-band · wheel");
    await rests(0);
    await click(cdp, "scroll-next");
    await sleep(32);
    const snappedOs = await offset();
    assert(Math.abs(snappedOs + w) < 2, `OS reduced-motion snaps chapter spring immediately: ${snappedOs}`);
    await click(cdp, "scroll-prev");
    await rests(0);
    await media(cdp, cdp.scheme, "no-preference");
    await sleep(120);
    // Workbench Reduce motion switch also drives MotionValues::global() and survives OS dark/light flips.
    const hasWorkbench = await cdp.eval(`(${byId("docs-workbench-toggle")}?.getBoundingClientRect().width || 0) > 0`);
    if (hasWorkbench) {
      const closeWorkbench = async () => {
        await cdp.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        await cdp.waitFor(`!${byId("docs-workbench-reduced-motion")}`, 3000, "workbench popover closes");
      };
      await click(cdp, "docs-workbench-toggle");
      await cdp.waitFor(`!!${byId("docs-workbench-reduced-motion")}`, 3000, "workbench popover opens");
      await click(cdp, "docs-workbench-reduced-motion");
      await sleep(60);
      await closeWorkbench();
      const altScheme = cdp.scheme === "dark" ? "light" : "dark";
      await media(cdp, altScheme, "no-preference");
      await sleep(120);
      await click(cdp, "scroll-next");
      await sleep(32);
      const snappedWb = await offset();
      assert(Math.abs(snappedWb + w) < 2, `Workbench reduced-motion snaps spring and survives OS scheme flip: ${snappedWb}`);
      await click(cdp, "scroll-prev");
      await rests(0);
      await media(cdp, cdp.scheme, "no-preference");
      await sleep(80);
      await click(cdp, "docs-workbench-toggle");
      await cdp.waitFor(`!!${byId("docs-workbench-reduced-motion")}`, 3000, "workbench reopens");
      await click(cdp, "docs-workbench-reduced-motion");
      await closeWorkbench();
    }
  },
  http: async (cdp, shot) => {
    await waitText(cdp, "http-status", "Ready");
    assert(await cdp.eval(`!${byId("http-lots")}`), "http-lots hidden while idle");
    await click(cdp, "http-send");
    await waitText(cdp, "http-status", "HTTP 200");
    await waitText(cdp, "http-lots", "Ethiopia Worka");
    await waitText(cdp, "http-lots", "Kenya Nyeri");
    await shot("loaded");
    await click(cdp, "pg-mod-http-preset-option-head");
    await click(cdp, "http-send");
    await waitText(cdp, "http-status", "HTTP 200 · 0 B");
    assert(await cdp.eval(`!${byId("http-lots")}`), "http-lots hidden on HEAD");
    // Exercise mid-flight cancellation with an abortable pending fetch.
    await cdp.eval(`(() => {
      window.__nvOrigFetch = window.fetch;
      window.fetch = (_url, init) => new Promise((_res, rej) => {
        init?.signal?.addEventListener("abort", () => rej(new DOMException("Aborted", "AbortError")));
      });
    })()`);
    try {
      await click(cdp, "http-send");
      await waitText(cdp, "http-status", "Waiting for server response");
      assert(await cdp.eval(`!${byId("http-cancel")}.disabled`), "cancel enabled while loading");
      await click(cdp, "http-cancel");
      await waitText(cdp, "http-status", "Request cancelled.");
    } finally {
      await cdp.eval(`if (window.__nvOrigFetch) { window.fetch = window.__nvOrigFetch; delete window.__nvOrigFetch; }`);
    }
    await click(cdp, "pg-mod-http-preset-option-cap");
    await click(cdp, "http-send");
    await waitText(cdp, "http-status", "exceeded the 64 B cap");
    await shot("capped");
    await click(cdp, "pg-mod-http-preset-option-404");
    await click(cdp, "http-send");
    await waitText(cdp, "http-status", "HTTP 404");
  },
  "native-component": async (cdp, shot) => {
    const el = byId("native-comp-registered");
    await cdp.waitFor(
      `(() => { const n = ${el}; return n && n.tagName.toLowerCase() === "nv-demo-rating-card" && !!n.shadowRoot; })()`,
      5000,
      "RatingCard custom element upgraded",
    );
    await waitText(cdp, "native-comp-status", "4 / 5 stars");
    assert(await cdp.eval(`${byId("native-comp-reset")}.disabled`), "reset disabled at default 4 stars");
    const initMeta = await cdp.eval(`(() => {
      const sr = ${el}.shadowRoot;
      const grp = sr.querySelector('[role="radiogroup"]');
      const checked = sr.querySelector('[role="radio"][aria-checked="true"]');
      const bg = sr.querySelector(".card")?.style.getPropertyValue("--rc-bg") || "";
      return { hasGroup: !!grp, checkedStar: checked?.dataset.star || "", bg };
    })()`);
    assert(initMeta.hasGroup && initMeta.checkedStar === "4", `Shadow DOM radiogroup/checked: ${JSON.stringify(initMeta)}`);
    const expectBg = cdp.scheme === "dark" ? "#1c1c22" : "#ffffff";
    assert(initMeta.bg === expectBg, `Shadow DOM theme synced (${cdp.scheme}): got ${initMeta.bg}`);
    // Real keyboard navigation inside Shadow DOM must preserve focus across Rust nvProps updates.
    await cdp.eval(`${el}.shadowRoot.querySelector('button[data-star="4"]').focus()`);
    for (let i = 0; i < 2; i++) {
      await cdp.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "ArrowLeft", code: "ArrowLeft", windowsVirtualKeyCode: 37 });
      await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", key: "ArrowLeft", code: "ArrowLeft", windowsVirtualKeyCode: 37 });
      await sleep(60);
    }
    await waitText(cdp, "native-comp-status", "2 / 5 stars");
    await cdp.waitFor(`(${el}.shadowRoot.textContent || "").includes("2/5")`, 2000, "shadow DOM reflects 2/5");
    const focusedStar = await cdp.eval(`${el}.shadowRoot.activeElement?.dataset?.star || ""`);
    assert(focusedStar === "2", `focus retained on star 2 after nvProps commit: got ${focusedStar}`);
    await shot("rated");
    await click(cdp, "native-comp-reset");
    await waitText(cdp, "native-comp-status", "4 / 5 stars");
    await click(cdp, "pg-mod-native-component-kind-option-unregistered");
    await waitText(cdp, "native-comp-status", "fallback shown");
    assert(await cdp.eval(`!${byId("native-comp-reset")}`), "reset hidden in unregistered fallback mode");
    await cdp.waitFor(
      `${byId("native-comp-unregistered")}?.hasAttribute("data-nv-unregistered") && (${byId("native-comp-unregistered")}?.textContent || "").includes("LegacyMapView")`,
      3000,
      "unregistered fallback placeholder rendered",
    );
    await shot("unregistered");
  },
  splash: async (cdp, shot) => {
    await waitText(cdp, "splash-state", "State: Visible (held)");
    assert(await cdp.eval(`!!${byId("splash-overlay")}`), "splash overlay initially held");
    await click(cdp, "pg-mod-splash-exit-option-scale-fade");
    await waitText(cdp, "splash-metrics-label", "Scale + fade · 320 ms · 1.18×");
    await click(cdp, "splash-ready");
    await waitText(cdp, "splash-state", "State: Hidden");
    await cdp.waitFor(`!${byId("splash-overlay")}`, 3000, "splash overlay dismissed after animation");
    await waitText(cdp, "splash-exit-summary", "Scale + fade · 320 ms · 1.18×");
    await shot("ready");
    await click(cdp, "splash-replay");
    await waitText(cdp, "splash-state", "State: Visible (held)");
    await cdp.waitFor(`!!${byId("splash-overlay")}`, 3000, "splash overlay replayed");
    // Reduced motion must downgrade Scale + fade to an immediate Instant handoff.
    await cdp.send("Emulation.setEmulatedMedia", {
      features: [
        { name: "prefers-color-scheme", value: cdp.scheme },
        { name: "prefers-reduced-motion", value: "reduce" },
      ],
    });
    try {
      await waitText(cdp, "splash-metrics-label", "Instant · 0 ms");
      await click(cdp, "splash-ready");
      await sleep(32);
      assert(await cdp.eval(`(${byId("splash-state")}.textContent || "").includes("State: Hidden")`), "reduced motion snaps straight to Hidden");
      await waitText(cdp, "splash-exit-summary", "Instant · 0 ms");
    } finally {
      await cdp.send("Emulation.setEmulatedMedia", {
        features: [
          { name: "prefers-color-scheme", value: cdp.scheme },
          { name: "prefers-reduced-motion", value: "no-preference" },
        ],
      });
    }
  },
  widgets: async (cdp, shot) => {
    await waitText(cdp, "widget-count", "5 / 8");
    await waitText(cdp, "widget-family", "Small");
    assert(await cdp.eval(`${byId("widget-frame")}?.hasAttribute("data-nv-widget-container-shape")`), "WidgetWebSystem container shape attr");
    assert(await cdp.eval(`${byId("widget-count")}?.hasAttribute("data-nv-widget-privacy-sensitive")`), "WidgetWebSystem privacy attr");
    const addActionId = await cdp.eval(`${byId("widget-add")}?.getAttribute("data-nv-widget-action-id")`);
    const resetActionId = await cdp.eval(`${byId("widget-reset")}?.getAttribute("data-nv-widget-action-id")`);
    assert(/^[0-9a-f]{16}$/.test(addActionId || ""), `widget-add action id hex: ${addActionId}`);
    assert(/^[0-9a-f]{16}$/.test(resetActionId || ""), `widget-reset action id hex: ${resetActionId}`);
    assert(addActionId !== resetActionId, "distinct widget action ids for add vs reset");
    await click(cdp, "widget-add");
    await waitText(cdp, "widget-count", "6 / 8");
    await click(cdp, "widget-privacy");
    await waitText(cdp, "widget-count", "•• / ••");
    assert((await cdp.eval(`${byId("widget-privacy")}.getAttribute("aria-pressed")`)) === "true", "privacy pressed");
    assert((await cdp.eval(`(${byId("widget-privacy")}.textContent || "").trim()`)) === "Lock Screen privacy", "stable privacy label");
    await shot("small-redacted");
    await click(cdp, "widget-privacy");
    await waitText(cdp, "widget-count", "6 / 8");
    assert((await cdp.eval(`${byId("widget-privacy")}.getAttribute("aria-pressed")`)) === "false", "privacy released");
    await click(cdp, "widget-tint");
    assert((await cdp.eval(`${byId("widget-tint")}.getAttribute("aria-pressed")`)) === "true", "tint pressed");
    await click(cdp, "pg-mod-widgets-family-option-medium");
    await waitText(cdp, "widget-family", "Medium");
    await shot("medium-tinted");
    await click(cdp, "pg-mod-widgets-family-option-lock-screen");
    await waitText(cdp, "widget-family", "Lock Screen");
    await shot("lock-screen");
    await click(cdp, "widget-reset");
    await waitText(cdp, "widget-count", "0 / 8");
    assert(await cdp.eval(`${byId("widget-reset")}.disabled`), "reset disabled at 0 cups");
  },
  "web-auth": async (cdp, shot) => {
    await waitText(cdp, "web-auth-status", "Signed out");
    await click(cdp, "web-auth-invalid");
    await waitText(cdp, "web-auth-status", "Blocked javascript: URL before launch");
    const seenPopupIds = new Set();
    const waitPopupGone = async (targetId) => {
      const deadline = Date.now() + 3000;
      while (Date.now() < deadline) {
        const res = await fetch(`http://127.0.0.1:${cdp.debugPort}/json/list`);
        const targets = await res.json();
        if (!targets.some((t) => t.id === targetId)) return;
        await sleep(50);
      }
    };
    const openPopup = async () => {
      await click(cdp, "web-auth-start");
      await waitText(cdp, "web-auth-status", "Approve or close the popup");
      assert(await cdp.eval(`${byId("web-auth-invalid")}.disabled`), "invalid URL button disabled while waiting");
      assert(await cdp.eval(`!${byId("web-auth-cancel")}.disabled`), "cancel button enabled while waiting");
      let popupTarget = null;
      const deadline = Date.now() + 5000;
      while (Date.now() < deadline && !popupTarget) {
        const res = await fetch(`http://127.0.0.1:${cdp.debugPort}/json/list`);
        const targets = await res.json();
        popupTarget = targets.find(
          (t) => t.type === "page" && t.url.includes("oauth-signin.html") && !seenPopupIds.has(t.id),
        );
        if (!popupTarget) await sleep(60);
      }
      assert(popupTarget?.webSocketDebuggerUrl, "same-origin oauth-signin.html popup opened");
      seenPopupIds.add(popupTarget.id);
      return popupTarget;
    };
    const clickPopup = async (popupTarget, btnId) => {
      const popup = new CdpSession(popupTarget.webSocketDebuggerUrl);
      await popup.connect();
      try {
        await popup.send("Emulation.setEmulatedMedia", {
          features: [{ name: "prefers-color-scheme", value: cdp.scheme }],
        });
        await popup.waitFor(`!!document.getElementById(${JSON.stringify(btnId)})`, 3000, `popup #${btnId} ready`);
        const expectedBg = cdp.scheme === "dark" ? "rgb(30, 30, 36)" : "rgb(255, 255, 255)";
        const cardBg = await popup.eval(`getComputedStyle(document.querySelector(".card")).backgroundColor`);
        assert(cardBg === expectedBg, `oauth popup .card ${cdp.scheme} background (${cardBg} !== ${expectedBg})`);
        await popup.eval(`setTimeout(() => document.getElementById(${JSON.stringify(btnId)}).click(), 0)`);
      } finally {
        popup.close();
      }
      await waitPopupGone(popupTarget.id);
    };
    // 1. In-page Cancel aborts the open popup cleanly and allows a fresh sign-in afterwards.
    const cancelledPopup = await openPopup();
    await click(cdp, "web-auth-cancel");
    await waitText(cdp, "web-auth-status", "Sign-in cancelled.");
    await waitPopupGone(cancelledPopup.id);
    // 2. First approved sign-in succeeds with a per-attempt CSRF state nonce.
    await clickPopup(await openPopup(), "approve");
    await waitText(cdp, "web-auth-status", "Signed in · code nv_live_9f4a · state nv-");
    const firstStatus = await cdp.eval(`${byId("web-auth-status")}.textContent`);
    await shot("signed-in");
    // 3. Second approved sign-in produces a distinct per-attempt state nonce.
    await clickPopup(await openPopup(), "approve");
    await cdp.waitFor(
      `(() => { const t = ${byId("web-auth-status")}.textContent || ""; return t.includes("Signed in · code nv_live_9f4a · state nv-") && t !== ${JSON.stringify(firstStatus)}; })()`,
      3000,
      "second sign-in uses fresh per-attempt CSRF state nonce",
    );
    // 4. Popup Cancel button settles as cancelled.
    await clickPopup(await openPopup(), "cancel");
    await waitText(cdp, "web-auth-status", "Sign-in cancelled.");
  },
  "app-lifecycle": async (cdp, shot) => {
    await waitText(cdp, "lifecycle-state", "Visible");
    await waitText(cdp, "lifecycle-guard-count", "0 guards");
    await waitText(cdp, "lifecycle-toggle-guard", "Mark unsaved");
    assert(
      (await cdp.eval(`(() => { const ev = new Event("beforeunload", { cancelable: true }); window.dispatchEvent(ev); return ev.defaultPrevented; })()`)) === false,
      "beforeunload not prevented before arming guard",
    );
    await click(cdp, "lifecycle-toggle-guard");
    await waitText(cdp, "lifecycle-guard-count", "1 guard");
    await waitText(cdp, "lifecycle-toggle-guard", "Mark saved");
    await waitText(cdp, "lifecycle-status", "Unload guard #");
    assert(
      (await cdp.eval(`(() => { const ev = new Event("beforeunload", { cancelable: true }); window.dispatchEvent(ev); return ev.defaultPrevented; })()`)) === true,
      "beforeunload prevented while unload guard is armed",
    );
    await shot("armed");
    await click(cdp, "lifecycle-refresh");
    await waitText(cdp, "lifecycle-status", "Refreshed lifecycle snapshot");
    await click(cdp, "lifecycle-toggle-guard");
    await waitText(cdp, "lifecycle-guard-count", "0 guards");
    await waitText(cdp, "lifecycle-status", "back/forward cache eligible");
    assert(
      (await cdp.eval(`(() => { const ev = new Event("beforeunload", { cancelable: true }); window.dispatchEvent(ev); return ev.defaultPrevented; })()`)) === false,
      "beforeunload no longer prevented after releasing guard",
    );
  },
  audio: async (cdp, shot) => {
    assert(await cdp.eval(`!!${byId("audio-bar-0")} && !!${byId("audio-bar-23")}`), "24 RMS waveform bars rendered");
    await waitText(cdp, "audio-status", "Press Play");
    await click(cdp, "pg-mod-audio-rate-option-1.5x");
    await click(cdp, "audio-play");
    await waitText(cdp, "audio-status", "Playing at 1.5×");
    // Changing rate while actively playing updates the live WebAudio source rate.
    await click(cdp, "pg-mod-audio-rate-option-2x");
    await waitText(cdp, "audio-status", "Playing at 2.0×");
    await shot("playing");
    await click(cdp, "audio-play");
    await waitText(cdp, "audio-status", "Stopped");
  },
  "drag-out": async (cdp, shot) => {
    await waitText(cdp, "drag-out-mime", "application/pdf");
    await waitText(cdp, "drag-out-validation", "Validated · 2 items");
    await click(cdp, "drag-out-probe");
    await waitText(cdp, "drag-out-host", "Host supports: drag-out");
    await click(cdp, "pg-mod-drag-out-payload-option-uri");
    await waitText(cdp, "drag-out-mime", "text/uri-list");
    await click(cdp, "pg-mod-drag-out-payload-option-unsafe");
    await waitText(cdp, "drag-out-mime", "rejected");
    await waitText(cdp, "drag-out-validation", "Blocked before OS drag");
    await shot("blocked");
  },
  fonts: async (cdp, shot) => {
    await waitText(cdp, "fonts-range", "U+");
    await click(cdp, "fonts-toggle");
    await waitText(cdp, "fonts-status", "Registered NV Demo Mono");
    assert(
      await cdp.eval(`[...document.fonts].some(f => f.family.replace(/^['"]|['"]$/g, "") === "NV Demo Mono" && f.status === "loaded")`),
      "NV Demo Mono loaded in document.fonts",
    );
    assert(
      (await cdp.eval(`getComputedStyle(${byId("fonts-specimen-text")}).fontFamily`)).includes("NV Demo Mono"),
      "specimen computed fontFamily uses NV Demo Mono",
    );
    await shot("registered");
    await click(cdp, "fonts-toggle");
    await waitText(cdp, "fonts-status", "Unregistered font face");
    assert(
      !(await cdp.eval(`[...document.fonts].some(f => f.family.replace(/^['"]|['"]$/g, "") === "NV Demo Mono")`)),
      "NV Demo Mono removed from document.fonts after unregister",
    );
  },
  location: async (cdp, shot) => {
    await waitText(cdp, "location-zone", "Inside 250 m zone");
    await click(cdp, "pg-mod-location-spot-option-station");
    await waitText(cdp, "location-zone", "Outside zone");
    await waitText(cdp, "location-coords", "km");
    await shot("outside");
    // Verify mid-flight cancellation (both Cancel button and switching waypoints while locating).
    await cdp.eval(`(() => {
      window.__nvOrigGeo = navigator.geolocation.getCurrentPosition.bind(navigator.geolocation);
      navigator.geolocation.getCurrentPosition = () => {};
    })()`);
    try {
      await click(cdp, "location-live");
      await waitText(cdp, "location-note", "Requesting browser position");
      assert(!(await cdp.eval(`${byId("location-cancel")}.disabled`)), "cancel enabled while locating");
      await click(cdp, "location-cancel");
      await waitText(cdp, "location-note", "Location request cancelled.");
      assert(await cdp.eval(`${byId("location-cancel")}.disabled`), "cancel re-disabled after cancel");
      await click(cdp, "location-live");
      await waitText(cdp, "location-note", "Requesting browser position");
      await click(cdp, "pg-mod-location-spot-option-airport");
      await waitText(cdp, "location-note", "Showing preset waypoint.");
      assert(await cdp.eval(`${byId("location-cancel")}.disabled`), "cancel re-disabled on waypoint switch");
    } finally {
      await cdp.eval(`if (window.__nvOrigGeo) { navigator.geolocation.getCurrentPosition = window.__nvOrigGeo; delete window.__nvOrigGeo; }`);
    }
    await click(cdp, "pg-mod-location-spot-option-station");
    const origin = await cdp.eval(`location.origin`);
    try {
      await cdp.send("Browser.grantPermissions", { origin, permissions: ["geolocation"] });
      await cdp.send("Emulation.setGeolocationOverride", {
        latitude: 53.5415,
        longitude: 9.9843,
        accuracy: 12,
      });
      await click(cdp, "location-live");
      await waitText(cdp, "location-label", "Device fix");
      await waitText(cdp, "location-zone", "Inside 250 m zone");
      await waitText(cdp, "location-note", "Live fix received (±12 m).");
      await click(cdp, "location-reset");
      await waitText(cdp, "location-label", "Central Station");
    } finally {
      await cdp.send("Emulation.clearGeolocationOverride").catch(() => {});
    }
    await click(cdp, "pg-mod-location-spot-option-pier");
    await waitText(cdp, "location-zone", "Inside 250 m zone");
  },
  print: async (cdp, shot) => {
    await waitText(cdp, "print-dims", "595 × 842 pt");
    assert(await cdp.eval(`${byId("print-cancel")}.disabled`), "print-cancel starts disabled");
    await waitText(cdp, "print-css-rule", "@page");
    await waitText(cdp, "print-color-rule", "exact");
    await click(cdp, "print-orientation");
    await waitText(cdp, "print-dims", "842 × 595 pt");
    assert((await cdp.eval(`${byId("print-orientation")}.getAttribute("aria-pressed")`)) === "true", "landscape toggle pressed");
    await click(cdp, "pg-mod-print-paper-option-a5");
    await waitText(cdp, "print-dims", "595 × 420 pt");
    await click(cdp, "pg-mod-print-paper-option-letter");
    await waitText(cdp, "print-dims", "792 × 612 pt");
    await click(cdp, "print-bg");
    assert((await cdp.eval(`${byId("print-bg")}.getAttribute("aria-pressed")`)) === "false", "print backgrounds untoggled");
    await waitText(cdp, "print-color-rule", "economy");
    await shot("letter-landscape");
  },
  sensors: async (cdp, shot) => {
    await waitText(cdp, "sensors-readout", "Roll +0.0°");
    assert(await cdp.eval(`${byId("sensors-zero")}.disabled`), "zero disabled when offset is 0");
    await click(cdp, "pg-mod-sensors-preset-option-steep");
    for (let i = 0; i < 4; i++) await click(cdp, "sensors-right");
    await waitText(cdp, "sensors-readout", "Roll +45.0°");
    assert(await cdp.eval(`${byId("sensors-right")}.disabled`), "right nudge disables at +45° clamp");
    await click(cdp, "pg-mod-sensors-preset-option-right");
    await waitText(cdp, "sensors-readout", "Roll +14.0°");
    assert(
      (await cdp.eval(`getComputedStyle(${byId("sensors-bubble")}).transform`)) !== "none",
      "bubble translated off-center on tilt",
    );
    await click(cdp, "sensors-left");
    await waitText(cdp, "sensors-readout", "Roll +9.0°");
    assert(await cdp.eval(`!${byId("sensors-zero")}.disabled`), "zero enabled when offset is non-zero");
    await click(cdp, "sensors-probe");
    await waitText(cdp, "sensors-host", "Attitude");
    await shot("tilted");
  },
  "app-scene": async (cdp, shot) => {
    await waitText(cdp, "app-scene-presence", "Accessory");
    await click(cdp, "app-scene-settings");
    await waitText(cdp, "app-scene-presence", "Standard");
    assert((await cdp.eval(`${byId("app-scene-settings")}.getAttribute("aria-pressed")`)) === "true", "settings pressed");
    await click(cdp, "pg-mod-app-scene-progress-option-normal");
    await waitText(cdp, "app-scene-summary", "72% running");
    // Closing the sole non-hibernating surface clears app progress automatically.
    await click(cdp, "app-scene-settings");
    await waitText(cdp, "app-scene-presence", "Accessory");
    await waitText(cdp, "app-scene-summary", "Idle");
    // Open both singleton Settings window and hibernating Status flyout with 72% progress.
    await click(cdp, "app-scene-settings");
    await click(cdp, "app-scene-flyout");
    await click(cdp, "pg-mod-app-scene-progress-option-normal");
    await waitText(cdp, "app-scene-summary", "Settings: open · Flyout: open · 72% running");
    assert((await cdp.eval(`${byId("app-scene-progress-track")}.getAttribute("aria-valuenow")`)) === "72", "progress bar aria-valuenow is 72");
    await shot("standard-active");
    // Toggling the status flyout hibernates it cleanly while Settings stays open.
    await click(cdp, "app-scene-flyout");
    await waitText(cdp, "app-scene-summary", "Flyout: closed");
    assert((await cdp.eval(`${byId("app-scene-flyout")}.getAttribute("aria-pressed")`)) === "false", "flyout unpressed");
  },
  "desktop-menu": async (cdp, shot) => {
    await waitText(cdp, "menu-accel-10", "⌘S");
    await click(cdp, "pg-mod-desktop-menu-platform-option-desktop");
    await waitText(cdp, "menu-accel-10", "Ctrl+S");
    await waitText(cdp, "menu-accel-11", "Ctrl+Shift+E");
    await click(cdp, "menu-cmd-10");
    await waitText(cdp, "menu-cmd-10", "Saved");
    await waitText(cdp, "menu-status", "Save Changes");
    assert(await cdp.eval(`${byId("menu-cmd-10")}.disabled`), "Save disabled once clean");
    await shot("saved");
    await click(cdp, "menu-toggle-dirty");
    assert(await cdp.eval(`!${byId("menu-cmd-10")}.disabled`), "Save re-enabled when dirty");
    await waitText(cdp, "menu-status", "Save Changes enabled");
  },
  updater: async (cdp, shot) => {
    await waitText(cdp, "updater-feed-status", "Feed OK · SHA-256");
    await waitText(cdp, "updater-buckets", "Held on 1.4.2");
    await click(cdp, "pg-mod-updater-rollout-option-10");
    await cdp.waitFor(`!${byId("updater-buckets")}.textContent.includes("Receives 1.5.0")`, 3000, "10% rollout holds all 4 sample installs");
    await click(cdp, "pg-mod-updater-rollout-option-100");
    await cdp.waitFor(
      `${byId("updater-buckets")}.textContent.includes("Receives 1.5.0") && !${byId("updater-buckets")}.textContent.includes("Held on 1.4.2")`,
      3000,
      "100% rollout serves all 4 sample installs",
    );
    await click(cdp, "updater-toggle-feed");
    await waitText(cdp, "updater-feed-status", "Blocked insecure http://");
    await waitText(cdp, "updater-buckets", "Blocked (HTTP)");
    assert((await cdp.eval(`${byId("updater-toggle-feed")}.getAttribute("aria-pressed")`)) === "true", "insecure toggle pressed");
    await shot("blocked-http");
  },
  "secure-store": async (cdp, shot) => {
    await waitText(cdp, "vault-presence", "Empty");
    assert(await cdp.eval(`${byId("vault-reveal")}.disabled && ${byId("vault-delete")}.disabled`), "reveal/delete start disabled");
    await click(cdp, "vault-invalid");
    await waitText(cdp, "vault-status", "Rejected empty service key");
    await click(cdp, "vault-store");
    await waitText(cdp, "vault-presence", "Present");
    await waitText(cdp, "vault-secret", "••••");
    await click(cdp, "vault-reveal");
    await waitText(cdp, "vault-secret", "tok_live_v1_9f4a");
    assert((await cdp.eval(`${byId("vault-reveal")}.getAttribute("aria-pressed")`)) === "true", "reveal pressed");
    await click(cdp, "vault-store");
    await waitText(cdp, "vault-secret", "tok_live_v2_9f4a");
    await shot("revealed");
    await click(cdp, "vault-delete");
    await waitText(cdp, "vault-presence", "Empty");
    assert(await cdp.eval(`${byId("vault-reveal")}.disabled && ${byId("vault-delete")}.disabled`), "reveal/delete re-disable on delete");
    assert((await cdp.eval(`${byId("vault-reveal")}.getAttribute("aria-pressed")`)) === "false", "reveal aria-pressed resets on delete");
  },
  "layout-yoga": async (cdp, shot) => {
    await waitText(cdp, "yoga-readout", "x=[10, 112, 214]");
    await waitText(cdp, "yoga-readout", "middle w=56px");
    await click(cdp, "pg-mod-layout-yoga-justify-option-center");
    await waitText(cdp, "yoga-readout", "x=[48, 112, 176]");
    await click(cdp, "pg-mod-layout-yoga-justify-option-start");
    await waitText(cdp, "yoga-readout", "x=[10, 74, 138]");
    const xs = await cdp.eval(`(() => {
      const c = ${byId("yoga-canvas")}.getBoundingClientRect().left;
      return [0, 1, 2].map(i => Math.round(document.querySelector('[data-testid="yoga-box-' + i + '"]').getBoundingClientRect().left - c));
    })()`);
    assert(Math.abs(xs[0] - 10) <= 2 && Math.abs(xs[1] - 74) <= 2 && Math.abs(xs[2] - 138) <= 2, `yoga Start boxes positioned at [10,74,138], got ${JSON.stringify(xs)}`);
    await click(cdp, "yoga-grow");
    await waitText(cdp, "yoga-readout", "middle w=132px");
    assert((await cdp.eval(`${byId("yoga-grow")}.getAttribute("aria-pressed")`)) === "true", "grow pressed");
    await shot("grown");
  },
  "document-extract": async (cdp, shot) => {
    const field = `${byId("pg-mod-document-extract-root")}.querySelector("input")`;
    const search = async (text) => {
      await cdp.eval(`(${field}.focus(), ${field}.select())`);
      await cdp.send("Input.insertText", { text });
      await sleep(200);
      return cdp.eval(`${byId("file-search-results")}.textContent`);
    };
    assert((await cdp.eval(`${byId("file-search-results")}.textContent`)).includes("1,450 dollars.Lease.pdf"), "the PDF is read");
    assert((await search("budget")).includes("Notes.docx"), "the Word file is read");
    assert((await search("½ l milk")).includes("Pancakes.html"), "the page is read, with its symbols");
    await shot("found");
    assert((await search("umbrella")) === "Nothing found.", "a word that is in no file");
  },
  storage: async (cdp, shot) => {
    const left = (text) => waitText(cdp, "pack-left", text);
    await left("5 things to pack");
    for (const row of [0, 2, 4]) await click(cdp, `pack-${row}`);
    await left("2 things to pack");
    await click(cdp, "pack-4");
    await left("3 things to pack");
    await cdp.send("Page.reload");
    await sleep(500);
    await cdp.waitFor(`!!window.__NV_DOCS__ && !!${byId("pack-left")}`, 15000, "the demo is back");
    await left("3 things to pack");
    const state = await cdp.eval(`window.__NV_DOCS__.mismatches`);
    assert(state === 0, `hydration with a stored list: ${state}`);
    await cdp.eval(`${byId("docs-stage-module-storage")}.scrollIntoView({ block: "center" })`);
    await sleep(300);
    await shot("reloaded");
    await click(cdp, "pack-reset");
    await left("5 things to pack");
  },
  "system-env": async (cdp, shot) => {
    const text = (id) => cdp.eval(`${byId(id)}.textContent`);
    const zone = await cdp.eval(`Intl.DateTimeFormat().resolvedOptions().timeZone.replaceAll("_", " ")`);
    assert((await text("invitation-zone")) === zone, `the time zone of this device: ${await text("invitation-zone")}`);
    for (const scheme of ["dark", "light"]) {
      await media(cdp, scheme);
      await cdp.waitFor(`${byId("invitation-picture")}.currentSrc.includes("${scheme === "dark" ? "night" : "dunes"}")`, 3000, `the picture for ${scheme}`);
    }
    await media(cdp, cdp.scheme);
    await click(cdp, "pg-mod-system-env-device-option-berlin");
    await waitText(cdp, "invitation-time", "Freitag · 20:30");
    await cdp.waitFor(`${byId("invitation-picture")}.currentSrc.includes("dunes")`, 3000, "a light device");
    await click(cdp, "pg-mod-system-env-device-option-cairo");
    await waitText(cdp, "invitation-time", "8:30 م");
    assert(await cdp.eval(`getComputedStyle(${byId("invitation-title")}).direction === "rtl"`), "right to left");
    await cdp.waitFor(`${byId("invitation-picture")}.complete`, 3000, "picture loaded");
    await sleep(200);
    await shot("cairo");
  },
  "web-html": async (cdp, shot) => {
    const open = (id) => cdp.eval(`${byId(id)}.tagName === "DETAILS" && ${byId(id)}.open`);
    const height = (id) => cdp.eval(`${byId(id)}.getBoundingClientRect().height`);
    for (const id of ["question-ship", "question-name", "question-return"]) {
      assert(!(await open(id)), `${id} starts closed`);
      const closed = await height(id);
      await click(cdp, `${id}-title`);
      await sleep(150);
      assert(await open(id), `${id} opens`);
      assert((await height(id)) > closed + 15, `${id} shows its answer`);
    }
    assert(await cdp.eval(`!!${byId("question-name")}.querySelector("ruby rt")`), "the reading is above the word");
    await shot("open");
    await click(cdp, "question-ship-title");
    await sleep(150);
    assert(!(await open("question-ship")), "and closes again");
  },
  clipboard: async (cdp, shot) => {
    const text = (id) => cdp.eval(`${byId(id)}.textContent`);
    const field = `${byId("pg-mod-clipboard-root")}.querySelector("input")`;
    const allow = (setting) =>
      cdp.send("Browser.setPermission", { origin: cdp.origin, permission: { name: "clipboard-read" }, setting });
    await cdp.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    await click(cdp, "voucher-copy");
    await waitText(cdp, "voucher-copy", "Copied");
    await allow("denied");
    await click(cdp, "voucher-paste");
    await waitText(cdp, "voucher-status", "Paste the code into the field");
    assert((await text("voucher-total")) === "$60.00", "no code, full price");
    await allow("granted");
    await click(cdp, "voucher-paste");
    await waitText(cdp, "voucher-status", "Voucher used");
    assert((await cdp.eval(`${field}.value`)) === "SUMMER-20", "the copied code is in the field");
    assert((await text("voucher-total")) === "$48.00", "20% off");
    await shot("pasted");
    await cdp.eval(`(${field}.focus(), ${field}.select())`);
    await cdp.send("Input.insertText", { text: "WINTER" });
    await waitText(cdp, "voucher-status", "This code is not valid");
    assert((await text("voucher-total")) === "$60.00", "another code changes nothing");
  },
  "date-text": async (cdp, shot) => {
    const text = (id) => cdp.eval(`${byId(id)}.textContent`);
    const seconds = async () => (await text("auction-ends")).split(":").reduce((sum, part) => sum * 60 + Number(part), 0);
    const start = await seconds();
    assert(start > 8000 && start <= 8100, `about 2:15:00 left: ${await text("auction-ends")}`);
    const age = parseInt(await text("auction-last-bid"));
    assert(age >= 48, `the last bid is ${age} s old`);
    await sleep(2200);
    const later = await seconds();
    assert(start - later >= 2 && start - later <= 4, `the clock runs: ${start} to ${later}`);
    assert(parseInt(await text("auction-last-bid")) >= age + 2, "the age of the bid runs too");
    await click(cdp, "auction-bid");
    await waitText(cdp, "auction-bid", "Bid $190");
    assert(parseInt(await text("auction-last-bid")) <= 1, "a new bid starts again");
    assert((await seconds()) <= later, "a bid does not move the end");
    await sleep(1100);
    assert(parseInt(await text("auction-last-bid")) >= 1, "the new time runs");
    assert(await cdp.eval(`${byId("auction-ends")}.tagName === "TIME" && !!${byId("auction-ends")}.dateTime`), "a <time> with a date");
    await shot("bid");
  },
  gestures: async (cdp, shot) => {
    const position = (text) => waitText(cdp, "album-position", text);
    const offset = () => cdp.eval(`${byId("album-photos")}.getBoundingClientRect().left - ${byId("album")}.getBoundingClientRect().left`);
    const rests = (x) => cdp.waitFor(`Math.abs(${byId("album-photos")}.getBoundingClientRect().left - ${byId("album")}.getBoundingClientRect().left - ${x}) < 1`, 3000, `photos rest at ${x}`);
    const liked = () => cdp.eval(`${byId("album-like")}.getAttribute("aria-pressed") === "true"`);
    const box = await cdp.eval(`(() => { const r = ${byId("album")}.getBoundingClientRect(); return { x: r.left, y: r.top + r.height / 2 }; })()`);
    const finger = (type, x) => cdp.touch
      ? cdp.send("Input.dispatchTouchEvent", { type: { down: "touchStart", move: "touchMove", up: "touchEnd" }[type], touchPoints: type === "up" ? [] : [{ x: box.x + x, y: box.y }] })
      : cdp.send("Input.dispatchMouseEvent", { type: { down: "mousePressed", move: "mouseMoved", up: "mouseReleased" }[type], x: box.x + x, y: box.y, button: "left", buttons: type === "up" ? 0 : 1, clickCount: 1 });
    const drag = async (from, to, wait) => {
      await finger("down", from);
      for (let i = 1; i <= 8; i++) { await finger("move", from + ((to - from) * i) / 8); await sleep(wait); }
    };
    await drag(260, 80, 16);
    const during = await offset();
    assert(during < -100 && during > -200, `the photo follows the finger: ${during}`);
    await shot("dragging");
    await finger("up", 80);
    await position("2 of 3");
    await rests(-300);
    await drag(200, 160, 40);
    await sleep(400);
    await finger("up", 160);
    await rests(-300);
    await position("2 of 3");
    assert(!(await liked()), "not liked yet");
    for (let i = 0; i < 2; i++) { await finger("down", 150); await finger("up", 150); await sleep(60); }
    await cdp.waitFor(`${byId("album-like")}.getAttribute("aria-pressed") === "true"`, 2000, "a double tap likes the photo");
    await sleep(200);
    await shot("liked");
    await click(cdp, "album-next");
    await position("3 of 3");
    await rests(-600);
    assert(!(await liked()), "each photo has its own heart");
    await drag(260, 60, 16);
    const resisted = await offset();
    assert(resisted > -680 && resisted < -601, `the last photo resists: ${resisted}`);
    await finger("up", 60);
    await rests(-600);
    if (!cdp.touch) {
      const width = () => cdp.eval(`${byId("album")}.querySelectorAll("img")[2].getBoundingClientRect().width`);
      for (let i = 0; i < 6; i++) await cdp.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: box.x + 150, y: box.y, deltaX: 0, deltaY: -12, modifiers: 2 });
      const zoomed = await width();
      assert(zoomed > 320, `a pinch on the trackpad zooms: ${zoomed}`);
      await cdp.waitFor(`${byId("album")}.querySelectorAll("img")[2].getBoundingClientRect().width < 301`, 3000, "and lets go");
    }
  },
  shortcuts: async (cdp, shot) => {
    const selected = () => cdp.eval(`${byId("mails")}.querySelector('[aria-selected="true"]')?.dataset.testid`);
    const count = () => cdp.eval(`${byId("mails")}.querySelectorAll('[role="option"]').length`);
    const undo = (await cdp.eval(`${byId("mail-undo-keys")}.textContent`)).startsWith("⌘") ? 4 : 2;
    const press = async (key, code, modifiers = 0) => {
      const keyCode = { ArrowDown: 40, ArrowUp: 38, e: 69, z: 90 }[key];
      for (const type of ["rawKeyDown", "keyUp"]) await cdp.send("Input.dispatchKeyEvent", { type, key, code, modifiers, windowsVirtualKeyCode: keyCode });
      await sleep(120);
    };
    await press("e", "KeyE");
    assert((await count()) === 4, "the keys do nothing before the inbox has the focus");
    await click(cdp, "mail-1");
    assert((await selected()) === "mail-1", "a click selects");
    const active = () => cdp.eval(`document.getElementById(${byId("mails")}.getAttribute("aria-activedescendant"))?.dataset.testid`);
    assert((await active()) === "mail-1", `screen readers hear the selected mail: ${await active()}`);
    const scrolled = await cdp.eval("scrollY");
    await press("ArrowDown", "ArrowDown");
    assert((await selected()) === "mail-2", "the arrow goes to the next mail");
    assert((await cdp.eval("scrollY")) === scrolled, "and does not scroll the page");
    await press("e", "KeyE");
    assert((await count()) === 3 && (await selected()) === "mail-3", `E archives: ${await selected()}`);
    await press("e", "KeyE");
    assert((await count()) === 2 && (await selected()) === "mail-1", `the last mail is gone: ${await selected()}`);
    await shot("archived");
    await press("z", "KeyZ", undo);
    assert((await count()) === 3 && (await selected()) === "mail-3", "undo brings the mail back");
    await click(cdp, "mail-undo");
    assert((await count()) === 4 && (await selected()) === "mail-2", "the button does the same");
    await click(cdp, "mail-2");
    await press("ArrowUp", "ArrowUp");
    assert((await selected()) === "mail-1", "the keys work again");
  },
  "gpu-canvas": async (cdp, shot) => {
    const seats = () => cdp.eval(`${byId("seat-names")}.textContent`);
    const box = () => cdp.eval(`(() => { const r = ${byId("seat-map")}.getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; })()`);
    const mouse = (type, x, y, buttons = 1) => cdp.send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons, clickCount: 1 });
    const tap = async (x, y) => { await mouse("mousePressed", x, y); await mouse("mouseReleased", x, y, 0); await sleep(120); };
    assert((await painted(cdp, "seat-map")) > 0.15, "the seats are drawn");
    const map = await box();
    // Across a row until two free seats are taken: some seats are sold.
    for (let i = 0; i < 24 && !(await seats()).includes(","); i++) {
      await tap(map.x + map.w * (0.2 + i * 0.025), map.y + map.h / 2);
    }
    const chosen = await seats();
    assert(/^Your seats: [A-L]\d+, [A-L]\d+$/.test(chosen), `two seats: ${chosen}`);
    await shot("chosen");
    const before = await fingerprint(cdp, "seat-map");
    await click(cdp, "seat-zoom-in");
    await click(cdp, "seat-zoom-in");
    await sleep(200);
    const zoomed = await fingerprint(cdp, "seat-map");
    assert(zoomed !== before, "zooming in redraws");
    await mouse("mousePressed", map.x + 150, map.y + 100);
    for (let i = 1; i <= 8; i++) await mouse("mouseMoved", map.x + 150 + i * 8, map.y + 100 + i * 3);
    await mouse("mouseReleased", map.x + 214, map.y + 124, 0);
    await sleep(200);
    assert((await fingerprint(cdp, "seat-map")) !== zoomed, "dragging moves the hall");
    assert((await seats()) === chosen, "dragging chooses no seat");
    await shot("moved");
  },
  "adaptive-paint": async (cdp, shot) => {
    const colors = () => cdp.eval(`[["parcel-notice", "backgroundColor"], ["parcel-notice", "borderTopColor"], ["parcel-status", "backgroundColor"], ["parcel-title", "color"]].map(([id, key]) => getComputedStyle(document.querySelector('[data-testid="' + id + '"]'))[key]).join(" ")`);
    const page = await colors();
    const seen = {};
    for (const appearance of ["light", "dark"]) {
      await click(cdp, `pg-mod-adaptive-paint-appearance-option-${appearance}`);
      await sleep(300);
      seen[appearance] = await colors();
      await shot(appearance);
    }
    seen.light.split(") ").forEach((c, i) => assert(c !== seen.dark.split(") ")[i], `color ${i} changes: ${c}`));
    assert(page === seen[cdp.scheme], `"Like the page" is ${cdp.scheme}: ${page}`);
  },
  "animated-icons": async (cdp, shot) => {
    for (const id of ["post-like", "post-save", "post-follow"]) {
      const icon = `${byId(id)}.querySelector("canvas")`;
      const px = () => cdp.eval(`${icon}.toDataURL()`);
      const pressed = () => cdp.eval(`${byId(id)}.getAttribute("aria-pressed")`);
      const off = await px();
      assert((await pressed()) !== "true", `${id} starts off`);
      await click(cdp, id);
      await sleep(1300);
      const on = await px();
      assert((await pressed()) === "true", `${id} is on`);
      assert(on !== off, `${id}: the icon shows that it is on`);
      await sleep(300);
      assert(on === (await px()), `${id}: the icon comes to rest`);
    }
    await shot("on");
    const look = () => cdp.eval(`${byId("post-like")}.querySelector("canvas").toDataURL()`);
    const looks = new Set([await look()]);
    for (const color of ["monochrome", "hierarchical"]) {
      await click(cdp, `pg-mod-animated-icons-color-option-${color}`);
      await sleep(400);
      looks.add(await look());
      await shot(color);
    }
    assert(looks.size === 3, "every color choice looks different");
    await click(cdp, "post-like");
    await sleep(1300);
    assert(!looks.has(await look()), "the icon goes back to off");
  },
  "graph-layout": async (cdp, shot) => {
    const shown = () => cdp.eval(`Object.fromEntries([...document.querySelectorAll('button[data-testid^="service-"]')].map((b) => [b.dataset.testid.slice(8), b.getBoundingClientRect()]).filter(([, r]) => r.width > 0).map(([n, r]) => [n, Math.round(r.left)]))`);
    let map = await shown();
    assert(Object.keys(map).sort().join() === "accounts,app,catalog,gateway,orders,website", `around the gateway: ${Object.keys(map)}`);
    assert((await painted(cdp, "service-lines")) > 0.005, "lines join the services");
    const before = await fingerprint(cdp, "service-lines");
    await click(cdp, "service-orders");
    await sleep(300);
    map = await shown();
    assert(Object.keys(map).sort().join() === "email,gateway,orders,payments,shipping", `around the orders: ${Object.keys(map)}`);
    assert(map.gateway < map.orders && map.orders < map.payments, "callers left, callees right");
    assert(before !== (await fingerprint(cdp, "service-lines")), "the lines follow");
    assert(await cdp.eval(`document.activeElement?.dataset.testid === "service-orders"`), "the chosen service keeps the focus");
    await shot("orders");
    await click(cdp, "service-email");
    await sleep(300);
    assert(Object.keys(await shown()).sort().join() === "accounts,email,orders", "email is called by two services");
  },
  icons: async (cdp, shot) => {
    const shown = () => cdp.eval(`[...document.querySelectorAll('[data-testid="icon-results"] svg')].length`);
    const type = async (text) => {
      const field = `(${byId("find-icon")}.matches("input") ? ${byId("find-icon")} : ${byId("find-icon")}.querySelector("input"))`;
      await cdp.eval(`(() => { const i = ${field}; i.focus(); i.select(); })()`);
      await cdp.send("Input.insertText", { text });
      await sleep(250);
    };
    assert((await shown()) === 12, `every icon of the pack is there: ${await shown()}`);
    await type("arrow");
    assert((await shown()) === 2, "two arrows");
    await shot("arrow");
    const left = () => cdp.eval(`${byId("icon-arrow-left")}.getBoundingClientRect().left`);
    const before = await left();
    await click(cdp, "pg-mod-icons-rtl");
    await sleep(250);
    assert((await left()) > before, "right to left starts at the right edge");
    const align = await cdp.eval(`getComputedStyle(${byId("find-icon")}).textAlign`);
    assert(["start", "right"].includes(align), `the search field follows the direction: ${align}`);
    await shot("rtl");
    await type("serch");
    assert((await shown()) === 1 && (await cdp.eval(`!!${byId("icon-search")}`)), "a typo still finds it");
    await type("zzzzzzzzzz");
    await waitText(cdp, "icon-results", "No icon with this name.");
  },
  "media-fit": async (cdp, shot) => {
    await loaded(cdp, "crop-picture");
    const round = await cdp.eval(`(() => { const r = ${byId("crop-picture")}.getBoundingClientRect(); return [r.width, r.height]; })()`);
    assert(Math.abs(round[0] - round[1]) < 1, `the picture is round: ${round}`);
    const width = () => cdp.eval(`${byId("crop-frame")}.getBoundingClientRect().width`);
    const before = await width();
    const thumb = `(${byId("pg-mod-media-fit-zoom")}.matches("input") ? ${byId("pg-mod-media-fit-zoom")} : ${byId("pg-mod-media-fit-zoom")}.querySelector("input, [role=slider]"))`;
    await cdp.eval(`${thumb}.focus()`);
    for (let i = 0; i < 8; i++) {
      await cdp.send("Input.dispatchKeyEvent", { type: "keyDown", key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
      await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
    }
    await sleep(250);
    assert((await width()) < before - 5, `zooming in makes the frame smaller: ${before} -> ${await width()}`);
    await shot("zoomed");
  },
  "paint-effects": async (cdp, shot) => {
    const css = () => cdp.eval(`(() => { const s = getComputedStyle(${byId("projects-background")}); return s.backgroundImage + "|" + s.maskImage; })()`);
    const seen = new Set([await css()]);
    for (const pattern of ["grid", "stripes", "rings"]) {
      await click(cdp, `pg-mod-paint-effects-pattern-option-${pattern}`);
      await sleep(200);
      seen.add(await css());
      await shot(pattern);
    }
    assert(seen.size === 4 && [...seen].every((s) => s.includes("gradient")), "four different patterns");
    await click(cdp, "pg-mod-paint-effects-fade");
    await sleep(200);
    assert((await css()).endsWith("|none"), "without the fade there is no mask");
    await shot("full");
  },
  image: async (cdp, shot) => {
    await loaded(cdp, "profile-cover");
    await loaded(cdp, "profile-avatar");
    await click(cdp, "pg-mod-image-fit-option-contain");
    await cdp.waitFor(`getComputedStyle(${byId("profile-cover")}).objectFit === "contain"`, 2000, "contain");
    await shot("contain");
  },
  video: async (cdp, shot) => {
    await cdp.waitFor(`${byId("clip-player")}?.readyState >= 2`, 8000, "clip loaded");
    await cdp.eval(`(${byId("clip-player")}.muted = true, ${byId("clip-player")}.play())`);
    await cdp.waitFor(`${byId("clip-player")}.currentTime > 0.3`, 5000, "clip plays");
    await click(cdp, "pg-mod-video-fit-option-contain");
    await cdp.waitFor(`getComputedStyle(${byId("clip-player")}).objectFit === "contain"`, 2000, "contain");
    assert(await cdp.eval(`${byId("clip-player")}.currentTime > 0.3`), "changing the fit restarts the clip");
    await shot("contain");
  },
  lottie: async (cdp) => {
    await sleep(1400);
    const full = await painted(cdp, "payment-check");
    assert(full > 0.05, `check mark is drawn: ${full}`);
    await click(cdp, "payment-replay");
    await sleep(120);
    const early = await painted(cdp, "payment-check");
    assert(early < full, `play again starts over: ${early} < ${full}`);
    await sleep(1400);
  },
  glass: async (cdp, shot) => {
    const mergedCount = `["glass-zoom-out", "glass-favorite", "glass-zoom-in"].filter((id) => document.querySelector('[data-testid="' + id + '"]')?.hasAttribute("data-nv-glass-merged")).length`;
    assert((await cdp.eval(mergedCount)) === 3, "all three buttons share the merged glass container");
    assert(
      await cdp.eval(`getComputedStyle(document.querySelector('[data-nv-glass-root] > [data-nv-decoration]')).backdropFilter.includes("blur")`),
      "shared glass layer blurs the backdrop",
    );
    await click(cdp, "glass-zoom-in");
    await click(cdp, "glass-favorite");
    await cdp.waitFor(`!${byId("glass-zoom-out")}.disabled`, 2000, "zoom out enabled");
    await shot("zoomed");
    const layerMask = `(document.querySelector('[data-nv-glass-root] > [data-nv-decoration]')?.style.maskImage || document.querySelector('[data-nv-glass-root] > [data-nv-decoration]')?.style.webkitMaskImage || "")`;
    assert(await cdp.eval(`${layerMask}.includes("feGaussianBlur")`), "fluid merge uses smooth-union blur mask");
    await click(cdp, "pg-mod-glass-merge-option-sharp");
    await cdp.waitFor(`!${layerMask}.includes("feGaussianBlur")`, 2000, "sharp merge removes smooth-union blur");
    await click(cdp, "pg-mod-glass-merge-option-fluid");
    await cdp.waitFor(`${layerMask}.includes("feGaussianBlur")`, 2000, "fluid merge restores smooth-union blur");
    await click(cdp, "pg-mod-glass-variant-option-clear");
    await sleep(200);
    await shot("clear");
    await click(cdp, "pg-mod-glass-variant-option-tinted");
    await sleep(200);
    await shot("tinted");
  },
  particles: async (cdp, shot) => {
    await click(cdp, "savings-add");
    await waitText(cdp, "savings-amount", "$450");
    await click(cdp, "savings-add");
    await waitText(cdp, "savings-title", "You reached your goal");
    await sleep(350);
    const flying = await painted(cdp, "savings-particles");
    await shot("burst");
    assert(flying > 0, `particles fly: ${flying}`);
    await cdp.waitFor(`${byId("savings-particles")}?.closest("[data-nv-particles-active='true']") === null`, 6000, "burst ends");
  },
  shader: async (cdp, shot) => {
    const moves = async () => {
      const a = await fingerprint(cdp, "weather-background");
      await sleep(400);
      return a !== (await fingerprint(cdp, "weather-background"));
    };
    assert(await moves(), "the background moves");
    await media(cdp, cdp.scheme, "reduce");
    await sleep(200);
    assert(!(await moves()), "reduced motion holds the background");
    await media(cdp, cdp.scheme);
    await sleep(200);
    assert(await moves(), "the background goes on");
    for (const preset of ["mesh", "ripple"]) {
      await click(cdp, `pg-mod-shader-preset-option-${preset}`);
      await sleep(250);
      await shot(preset);
    }
  },
};

function media(cdp, scheme, reducedMotion = "no-preference") {
  return cdp.send("Emulation.setEmulatedMedia", {
    features: [
      { name: "prefers-color-scheme", value: scheme },
      { name: "prefers-reduced-motion", value: reducedMotion },
    ],
  });
}

const views = [
  { name: "desktop-dark", scheme: "dark", size: [1440, 900, false, 1] },
  { name: "desktop-light", scheme: "light", size: [1440, 900, false, 1] },
  { name: "phone-dark", scheme: "dark", size: [390, 844, true, 2] },
];

async function checkDemo({ browsers, origin, shotsDir }, slug, view) {
  const { cdp } = await createPageCdp(browsers.get(view.size[3]).debugPort);
  try {
    Object.assign(cdp, {
      scheme: view.scheme,
      origin,
      touch: view.size[2],
      debugPort: browsers.get(view.size[3]).debugPort,
    });
    await cdp.setViewport(...view.size);
    await media(cdp, view.scheme);
    await cdp.navigate(`${origin}/docs/modules/${slug}/`);
    await cdp.waitFor(`!!window.__NV_DOCS__ || !!window.__NV_DOCS_ERROR__`, 15000, "hydration");
    const state = await cdp.eval(`({ error: window.__NV_DOCS_ERROR__ || null, mismatches: window.__NV_DOCS__?.mismatches, replaced: window.__NV_DOCS__?.replaced_nodes })`);
    assert(!state.error, `hydration error: ${state.error}`);
    assert(state.mismatches === 0 && state.replaced === 0, `hydration: ${JSON.stringify(state)}`);
    await cdp.waitFor(`!!${byId(`pg-mod-${slug}-root`)}`, 8000, "demo mounted");
    if (view.size[2]) {
      await cdp.capturePng(path.join(shotsDir, `${slug}-${view.name}-top.png`));
      await click(cdp, "docs-stage-jump");
      await cdp.waitFor(
        `(() => { const r = ${byId(`docs-stage-module-${slug}`)}.getBoundingClientRect(); return r.top > 0 && (r.top < innerHeight / 2 || r.bottom <= innerHeight); })()`,
        3000,
        "the link below the title shows the demo",
      );
      await cdp.capturePng(path.join(shotsDir, `${slug}-${view.name}-jumped.png`));
    }
    await cdp.eval(`${byId(`docs-stage-module-${slug}`)}.scrollIntoView({ block: "center" })`);
    await sleep(500);
    const shot = (name) => cdp.capturePng(path.join(shotsDir, `${slug}-${view.name}-${name}.png`));
    await shot("start");
    await demos[slug](cdp, shot);
    const overflow = await cdp.eval(`document.documentElement.scrollWidth - window.innerWidth`);
    assert(overflow <= 0, `the page scrolls sideways by ${overflow}px`);
    const clipped = await cdp.eval(`(() => {
      const root = ${byId(`pg-mod-${slug}-root`)}, box = root.getBoundingClientRect();
      return [...root.querySelectorAll("button, [role=radio], [role=slider], input")]
        .filter((e) => { const r = e.getBoundingClientRect(); return r.width && (r.left < box.left - 1 || r.right > box.right + 1); })
        .map((e) => e.dataset.testid || e.textContent);
    })()`);
    assert(clipped.length === 0, `controls leave the demo: ${clipped.join(", ")}`);
    assert(cdp.consoleErrors.length === 0, `console errors: ${cdp.consoleErrors.join(" | ")}`);
  } finally {
    cdp.close();
  }
}

const own = ["--only", "--origin"];
const option = (name) => (process.argv.includes(name) ? process.argv[process.argv.indexOf(name) + 1] : undefined);
const { distDir, shotsDir } = parseArgs(process.argv.slice(2).filter((a, i, all) => !own.includes(a) && !own.includes(all[i - 1])));
const only = option("--only")?.split(",") ?? Object.keys(demos);
fs.mkdirSync(shotsDir, { recursive: true });
const { server, port } = await startStaticServer(distDir, "");
// One browser per screen density: emulating a density other than the browser's own leaves embedded
// pages (WebView) at the browser's density, drawn at the wrong size and out of reach of touches.
const browsers = new Map();
for (const density of new Set(views.map((view) => view.size[3]))) {
  browsers.set(density, await launchHeadlessChrome(findChromeBinary(), [`--force-device-scale-factor=${density}`]));
}
const failures = [];
try {
  const ctx = { browsers, origin: option("--origin") ?? `http://127.0.0.1:${port}`, shotsDir };
  for (const slug of only) {
    for (const view of views) {
      try {
        await checkDemo(ctx, slug, view);
        console.log(`ok    ${slug} ${view.name}`);
      } catch (e) {
        failures.push(`${slug} ${view.name}`);
        console.log(`FAIL  ${slug} ${view.name}: ${e.message}`);
      }
    }
  }
} finally {
  for (const { proc, userDataDir } of browsers.values()) {
    try { proc.kill("SIGTERM"); } catch {}
    try { fs.rmSync(userDataDir, { recursive: true, force: true }); } catch {}
  }
  server.close();
}
process.exit(failures.length ? 1 : 0);
