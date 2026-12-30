// Run against the dev bundle from hosts/web-shell/build.sh --dev dev.
// heavy test --fresh -- node packages/tools/devtools/tests/studio.mjs [web-shell-dir]
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import {
  connectFirstPage, evalJs, findChromeBinary, launchHeadlessChrome, startStaticServer, stopChrome,
} from "../../../../hosts/web-shell/e2e/cdp.mjs";
import {
  WEB_SHELL_DIR, clickElement, pressKey, typeIntoInput, waitForCondition,
} from "../../../../hosts/web-shell/e2e/helpers.mjs";
import { navigateAndWait } from "../../../../scripts/e2e/chrome_cdp.mjs";

const { server, port } = await startStaticServer(path.resolve(process.argv[2] ?? WEB_SHELL_DIR));
let chrome, cdp, scale;
const js = expression => evalJs(cdp, expression);
// ResizeObserver delivers layout after paint, then the panel commits the scroll request.
const settle = () => js(`new Promise(resolve => {
  let remaining = 6;
  function paint() {
    if (--remaining) requestAnimationFrame(paint);
    else resolve(true);
  }
  requestAnimationFrame(paint);
})`);
async function click(name) {
  await clickElement(cdp, `q(${JSON.stringify(name)})`, name);
  await settle();
}
async function capture(name) {
  const dir = process.env.NV_DEVTOOLS_TREE_SHOTS;
  if (!dir) return;
  const { data } = await cdp.send("Page.captureScreenshot", { format: "png" });
  fs.writeFileSync(path.join(dir, `studio-${scale}x-${name}.png`), Buffer.from(data, "base64"));
}

async function pick(name, fromBottom = false) {
  // Scroll only the inspected app to the button. The tree starts at the opposite edge.
  await js(`q("${name}").scrollIntoView({block:"center"}); tree().scrollTop = ${fromBottom ? "tree().scrollHeight" : 0}`);
  await settle();
  const id = await js(`(() => {
    const r = rect(q("${name}"));
    return dt.pick_at(r.x + r.width / 2, r.y + r.height / 2);
  })()`);
  assert.ok(id, name);
  await settle();
  const result = await js("selection()");
  console.log("Pick", name, result);
  assert.equal(result.key, `nv-dt-row-${id}`);
  assert.ok(result.above >= 0 && result.below >= 0, `offscreen pick of ${name}`);
  return result;
}

async function staysPut(label, action) {
  const before = await js("tree().scrollTop");
  assert.ok(before > 0);
  await action();
  await settle();
  assert.equal(await js("tree().scrollTop"), before, label);
  console.log(label, before);
}

async function toggle(name, stable = false) {
  const toggleId = await js(`toggleFor(rowFor("${name}"))`);
  if (!stable) return click(toggleId);
  await js(`q("${toggleId}").scrollIntoView({block:"center",inline:"nearest"})`);
  await settle();
  await staysPut(`Collapse ${name}`, () => click(toggleId));
}

async function exercisePaging() {
  await js("tree().focus()");
  const key = async (name, code) => {
    await pressKey(cdp, { key:name, code:name, windowsVirtualKeyCode:code });
    await settle();
    const result = await js("selection()");
    console.log(name, result);
    assert.ok(result.above >= 0 && result.below >= 0, name);
    return result;
  };
  await key("Home", 36);
  const page = await js("rows().filter(r => rect(r).bottom <= rect(tree()).bottom - 8).length");
  assert.ok(page > 1);
  assert.equal((await key("PageDown", 34)).index, page);
  const end = await key("End", 35);
  assert.equal(end.index, end.count - 1);
  // Chrome rounds the CSS scroll extent and the final device-pixel offset independently.
  const rounding = 1 + 0.5 / scale;
  assert.ok(Math.abs(end.below - 8) <= rounding, `last row clearance ${end.below} at ${scale}×`);
  await key("Home", 36);
}

async function exerciseTree() {
  // The host's divider takes one pixel out of the default right dock.
  assert.ok(await js(`(() => {
    const strip = rect(q("nv-devtools-toolbar"));
    return Array.from(q("nv-dt-tabs").querySelectorAll('[role=tab]')).every(tab =>
      rect(tab).left >= strip.left && rect(tab).right <= rect(q("nv-dt-close")).left);
  })()`), "all tabs visible in the tall right dock");
  const originalCount = await js("rows().length");
  await toggle("task-status-1");
  assert.ok(await js("rows().length") < originalCount);
  await pick("task-status-1");
  assert.equal(await js("rows().length"), originalCount);
  await capture("expanded");

  await toggle("task-status-3", true);
  await toggle("task-status-1", true);
  const next = await js('rowFor("task-status-1").nextElementSibling.dataset.testid');
  await js("tree().focus()");
  await pressKey(cdp, { key: "ArrowDown", code: "ArrowDown", windowsVirtualKeyCode: 40 });
  await settle();
  assert.equal(await js("selection().key"), next);
  assert.ok(await js("tree().scrollTop") > 0);
  await js("tree().scrollTop = 300");
  await settle();
  await staysPut("Widen by 4", () => js('dock.style.flexBasis = "424px"'));
  await click("btn-toggle-studio");
  await staysPut("Refresh after removing the Studio panel", () => js("dt.refresh()"));
  assert.ok(await js('!rowFor("tt-live")'));
  await click("btn-toggle-studio");
  await js('dock.style.flexBasis = ""; dt.refresh()');
  await settle();
  await toggle("task-status-1");
  await toggle("task-status-3");

  await typeIntoInput(cdp, 'q("board-new-task-input")', "Fresh DevTools target", "new issue");
  await pressKey(cdp, { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
  await settle();
  assert.ok(await js('!!q("task-status-5") && !rowFor("task-status-5")'));
  await pick("task-status-5");

  // Collapsing the only Done card means the Active filter removes exactly one row.
  const cardToggle = await js(`(() => {
    const items = rows(), link = rowFor("task-open-3");
    const level = Number(link.getAttribute("aria-level")) - 2;
    return toggleFor(items.slice(0, items.indexOf(link)).findLast(r => Number(r.getAttribute("aria-level")) === level));
  })()`);
  await click(cardToggle);
  let previous = await pick("toggle-xray");
  for (const [filter, delta] of [["active", -1], ["all", 1], ["done", -12], ["all", 12]]) {
    await click(`filter-${filter}`);
    const current = await pick("toggle-xray", delta < 0);
    assert.equal(current.key, previous.key);
    const shift = current.index - previous.index;
    if (delta === -1) assert.equal(shift, -1);
    else assert.ok(delta > 0 ? shift >= delta : shift <= delta);
    previous = current;
  }

  await click("nav-docs");
  await js("dt.refresh()");
  await settle();
  const before = await pick("doc-block-down-1");
  await click("doc-block-down-1");
  const after = await pick("doc-block-down-1");
  assert.equal(after.key, before.key);
  assert.equal(after.count, before.count);
  assert.equal(after.height, before.height);
  assert.ok(after.index > before.index);
  await capture("reordered");
}

async function exerciseBottomClamp() {
  // Shrink the available scroll range while the new projection is awaiting layout.
  // Exercise an actual viewport resize as well as removal of preceding rows.
  for (const height of [575, 600, 760]) {
    await resizeDock("right", 419, 480);
    await js("tree().scrollTop = tree().scrollHeight");
    await settle();
    const result = await js(`(() => {
      const b = rect(q("nav-docs"));
      const prior = tree().scrollTop;
      dock.style.height = "${height}px";
      const id = dt.pick_at(b.x + b.width/2, b.y + b.height/2);
      return {prior, id};
    })()`);
    await settle();
    const selected = await js("selection()");
    assert.ok(result.prior > 0 && selected.key === "nv-dt-row-" + result.id);
    assert.ok(selected.above >= 0 && selected.below >= 0, "resize clamp " + JSON.stringify(selected));
  }
  await js("tree().scrollTop = tree().scrollHeight");
  await settle();
  const manual = await js(`(() => {
    const b = rect(q("nav-docs"));
    dt.pick_at(b.x + b.width/2, b.y + b.height/2);
    tree().scrollTop -= 60;
    return tree().scrollTop;
  })()`);
  await settle();
  assert.equal(await js("tree().scrollTop"), manual, "manual scroll wins over pending pick");
  await js('dock.style.cssText = ""');
  await settle();
}

async function focusEdges(name) {
  return js(`(() => {
    const button = q("${name}"), strip = stripOf(button);
    const c = rect(strip), b = rect(button);
    const left = strip.scrollLeft > 1 ? 20 : 0;
    const right = strip.scrollLeft + strip.clientWidth < strip.scrollWidth - 1 ? 20 : 0;
    const bounds = rect(q("nv-devtools-toolbar"));
    return {
      focused:document.activeElement === button,
      left:b.left - Math.max(c.left + left, bounds.left),
      right:Math.min(c.right - right, rect(q("nv-dt-close")).left) - b.right,
    };
  })()`);
}

async function checkFocus(name, context) {
  const edges = await focusEdges(name);
  assert.ok(edges.focused && edges.left >= -1 / scale && edges.right >= -1 / scale,
    `${context} focus ${name} ${JSON.stringify(edges)}`);
}

async function exerciseFocus() {
  for (const [width, height] of [[240,480], [280,480], [320,480], [419,600]]) {
    await resizeDock("right", width, height);
    const controls = await js(`Array.from(q("nv-devtools-toolbar").querySelectorAll('[role=button],[role=tab]'),
      el => el.dataset.testid).filter(name => name && name !== "nv-dt-close")`);
    assert.ok(controls.includes("nv-dt-dock-detached") && controls.includes("nv-dt-refresh"));
    await js('q("nv-dt-pick").focus({preventScroll:true})');
    for (const reverse of [false, true]) {
      const sequence = reverse ? [...controls].reverse() : controls;
      for (const [index, name] of sequence.entries()) {
        if (index !== 0) {
          await pressKey(cdp, {key:"Tab", code:"Tab", windowsVirtualKeyCode:9, modifiers:reverse ? 8 : 0});
        }
        await settle();
        await checkFocus(name, `${width}×${height}`);
      }
    }
    console.log("Toolbar focus", width, height, controls.length);
  }
  await resizeDock("right", 420, 760);
}

async function exerciseTabFit() {
  // At this width changing the selected font weight can tip Warnings
  // onto a third line and make the whole toolbar switch layouts.
  await resizeDock("right", 279, 600);
  const height = () => js('rect(q("nv-devtools-toolbar")).height');
  const before = await height();
  for (const tab of ["warnings", "elements"]) {
    await js(`q("nv-dt-tab-${tab}").click()`);
    await settle();
    assert.ok(await js(`q("nv-dt-tab-${tab}").getAttribute("aria-selected")==="true"`));
    assert.equal(await height(), before, "selection should not change toolbar height");
  }
  await js('dock.style.cssText = ""');
  await settle();
}

async function exerciseFocusedResizes() {
  const failed = [];
  await resizeDock("right", 419, 600);
  for (const mode of ["bottom","right"]) {
    const name = "nv-dt-dock-" + mode;
    await js(`q("${name}").focus({preventScroll:true})`);
    await settle();
    await pressKey(cdp, {key:"Enter", code:"Enter", windowsVirtualKeyCode:13});
    await settle();
    assert.equal(await js('document.getElementById("nv-workspace-split").dataset.devtoolsDock'), mode);
    try { await checkFocus(name, "Enter"); } catch (e) { failed.push(e.message); }
  }
  for (const name of ["nv-dt-dock-detached","nv-dt-theme","nv-dt-flag-warn","nv-dt-tab-warnings"]) {
    await resizeDock("right", 320, 480);
    await js(`q("${name}").focus({preventScroll:true})`);
    await settle();
    for (const width of [240,419,280]) {
      await resizeDock("right", width, 480);
      try { await checkFocus(name, width); } catch (e) { failed.push(e.message); }
    }
  }
  assert.deepEqual(failed, [], "focused controls after resizing");
}

async function exercisePartialClicks() {
  await resizeDock("bottom", 240, 480);
  const failed = [];
  for (const name of ["flag-box", "flag-flash", "flag-stack", "flag-warn",
                      "tab-reactivity", "tab-a11y", "tab-timeline", "tab-warnings"]) {
    const id = "nv-dt-" + name;
    // Leave 16px exposed on either the leading or the trailing edge.
    await js(`(() => {
      const button = q("${id}"), strip = stripOf(button);
      const b = rect(button), s = rect(strip);
      const right = strip.scrollLeft + b.left - s.right + 16;
      strip.scrollLeft = right > 0 ? right : strip.scrollLeft + b.right - s.left - 16;
    })()`);
    await settle();
    const point = await js(`(() => {
      const button = q("${id}"), b = rect(button), s = rect(stripOf(button));
      const l = Math.max(b.left, s.left), r = Math.min(b.right, s.right);
      return { x:(l+r)/2, y:b.top+b.height/2, visible:r-l, left:b.left, flags:__nvController.inspector_flags() };
    })()`);
    assert.ok(point.visible >= 10 && point.visible <= 20, `${id} ${JSON.stringify(point)}`);
    const {x,y} = point;
    await cdp.send("Input.dispatchMouseEvent", {type:"mouseMoved", x, y, button:"none"});
    await cdp.send("Input.dispatchMouseEvent", {type:"mousePressed", x, y, button:"left", clickCount:1});
    await settle();
    const held = await js(`rect(q("${id}")).left`);
    await cdp.send("Input.dispatchMouseEvent", {type:"mouseReleased", x, y, button:"left", clickCount:1});
    await settle();
    const activated = name.startsWith("tab-")
      ? await js(`q("${id}").getAttribute("aria-selected")==="true"`)
      : (await js("__nvController.inspector_flags()")) !== point.flags;
    if (!activated || held !== point.left) failed.push({name,activated,delta:held-point.left});
  }
  await js('q("nv-dt-tab-elements").click()');
  await settle();
  assert.deepEqual(failed, [], "partial toolbar clicks");
}

async function resizeDock(mode, width, height) {
  await js(`dt.set_dock_mode("${mode}");
    dock.style.cssText = "position:fixed;right:0;bottom:0;z-index:10;border:none;width:${width}px;height:${height}px"`);
  await settle();
}

async function exerciseDock() {
  for (const [width, heights] of [
    [320, [260, 367, 368]], [240, [260, 431, 432]],
    [420, [440, 575, 576, 639, 640, 760]], [800, [300]],
  ]) {
    let previous = 0;
    for (const height of heights) {
      await resizeDock(width === 420 ? "right" : "bottom", width, height);
      const size = await js(`(() => {
        const c = rect(q("nv-dt-close")), d = rect(dock);
        const hit = document.elementFromPoint(c.x + c.width / 2, c.y + c.height / 2);
        return { width:d.width, height:d.height, rows:rect(tree()).height, inset:d.right - c.right,
          close:c.left >= d.left && c.right <= d.right && c.top >= d.top && c.bottom <= d.bottom
            && q("nv-dt-close").contains(hit) };
      })()`);
      console.log("Dock", size);
      assert.ok(Math.abs(size.width - width) < 1 / scale);
      assert.ok(Math.abs(size.height - height) < 1 / scale);
      assert.ok(size.close && size.rows >= 120 && size.rows >= previous);
      previous = size.rows;
      if ([260, 300, 575, 760].includes(height)) await capture(`${width}x${height}`);
    }
  }
  // Scrolling through the remaining tools cannot move the dismissal target.
  const pinned = await js(`(() => {
    const button = q("nv-dt-close");
    const start = rect(button).x;
    const strip = stripOf(q("nv-dt-pick"));
    strip.scrollLeft = strip.scrollWidth;
    return strip.scrollLeft > 0 && rect(button).x === start;
  })()`);
  assert.ok(pinned);
  await click("nv-dt-close");
  assert.ok(await js("dock.hidden && !window.__nvDevTools"));
}

async function run() {
  // CDP device metrics alone can leave layout snapping at whole CSS pixels.
  chrome = await launchHeadlessChrome(findChromeBinary(), [
    "--window-size=1720,940", `--force-device-scale-factor=${scale}`,
  ]);
  cdp = await connectFirstPage(chrome);
  await cdp.send("Page.enable");
  const actual = await js("window.devicePixelRatio");
  console.log("Chrome device scale", actual);
  assert.ok(Math.abs(actual - scale) < 0.001);
  await navigateAndWait(cdp, `http://127.0.0.1:${port}/?app=studio&ws=off&bundle=dev&devtools=right`);
  await waitForCondition(cdp, "Studio and Elements", () =>
    window.__nvDevTools && document.querySelector('[data-testid="nv-devtools-tree-list"]'));
  await js(`
    window.dt = window.__nvDevTools;
    window.dock = document.getElementById("nv-devtools-dock");
    window.q = name => document.querySelector('[data-testid="' + name + '"]');
    window.rect = el => el.getBoundingClientRect();
    window.stripOf = button => {
      let strip = button.parentElement;
      while (strip && strip !== q("nv-devtools-toolbar")) {
        if (getComputedStyle(strip).overflowX === "auto" && strip.scrollWidth > strip.clientWidth) return strip;
        strip = strip.parentElement;
      }
      return q("nv-devtools-toolbar");
    };
    window.tree = () => q("nv-devtools-tree-list");
    window.rows = () => Array.from(tree().querySelectorAll('[role=treeitem]'));
    window.rowFor = name => rows().find(r => r.textContent.includes("#" + name));
    window.toggleFor = row => row.querySelector("[data-testid^=nv-dt-toggle-]").dataset.testid;
    window.selection = () => {
      const row = tree().querySelector("[aria-selected=true]"), r = rect(row), t = rect(tree());
      return { key:row.dataset.testid, index:rows().indexOf(row), count:rows().length,
        height:tree().scrollHeight, above:r.top - t.top, below:t.bottom - r.bottom };
    };
    true`);
  await settle();
  const failures = [];
  for (const exercise of [exercisePaging, exerciseTree, exerciseBottomClamp, exerciseTabFit, exerciseFocus,
                          exerciseFocusedResizes, exercisePartialClicks, exerciseDock]) {
    try { await exercise(); console.log("PASS", scale, exercise.name); }
    catch (error) { console.error(scale, exercise.name, error); failures.push(exercise.name); }
  }
  assert.deepEqual(failures, []);
  console.log("Studio DevTools passed", scale);
}

try {
  const failures = [];
  for (scale of [2, 1.75, 2.25, 0.9, 1, 1.1, 1.25, 1.5, 1.8]) {
    try {
      await run();
    } catch (error) {
      console.error(scale, error);
      failures.push(scale);
    } finally {
      cdp?.close();
      if (chrome) await stopChrome(chrome);
      cdp = chrome = undefined;
    }
  }
  assert.deepEqual(failures, [], "failed device scales");
} finally {
  server.close();
}
