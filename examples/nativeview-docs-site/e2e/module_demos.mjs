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

async function checkDemo({ debugPort, origin, shotsDir }, slug, view) {
  const { cdp } = await createPageCdp(debugPort);
  try {
    cdp.scheme = view.scheme;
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
const chrome = await launchHeadlessChrome(findChromeBinary());
const failures = [];
try {
  const ctx = { debugPort: chrome.debugPort, origin: option("--origin") ?? `http://127.0.0.1:${port}`, shotsDir };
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
  try { chrome.proc.kill("SIGTERM"); } catch {}
  try { fs.rmSync(chrome.userDataDir, { recursive: true, force: true }); } catch {}
  server.close();
}
process.exit(failures.length ? 1 : 0);
