#!/usr/bin/env node
// Opens module pages in Chrome (desktop dark, desktop light, phone), uses their live demo and saves screenshots.
//   node examples/nativeview-docs-site/e2e/module_demos.mjs <distDir> --shots-dir <dir> [--only glass,video] [--origin https://nativeview.org]

import fs from "node:fs";
import path from "node:path";
import {
  assert,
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
    const blurred = `["glass-zoom-out", "glass-favorite", "glass-zoom-in"].filter((id) => getComputedStyle(document.querySelector('[data-testid="' + id + '"]')).backdropFilter.includes("blur"))`;
    assert((await cdp.eval(`${blurred}.length`)) === 3, "all three buttons are made of glass");
    await click(cdp, "glass-zoom-in");
    await click(cdp, "glass-favorite");
    await cdp.waitFor(`!${byId("glass-zoom-out")}.disabled`, 2000, "zoom out enabled");
    await shot("zoomed");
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
    Object.assign(cdp, { scheme: view.scheme, origin, touch: view.size[2] });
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
