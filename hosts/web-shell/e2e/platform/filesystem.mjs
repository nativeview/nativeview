/**
 * Real headless Chromium E2E for `nativeview-filesystem-web` (generated `export_filesystem_web_host!`
 * binding over `web/js/host.js`, ADR-018), driven through the dev-bundle probe
 * `host_services_filesystem` (the active host's `ServiceSlots` `FilesystemService`) and through
 * Studio's Import / Save Markdown buttons.
 *
 * Verifies against the real browser APIs:
 *  1. OPFS read, write, delete, directory and traversal errors, and an exceeded storage quota.
 *  2. `<input type="file">` files, directories and dismissal, and `<a download>` bytes on disk.
 *  3. File System Access: dismissed pickers, permission states of files on disk, in-place write and
 *     delete, and grants that survive a reload in IndexedDB.
 *  4. Studio imports a Markdown file and saves it as a download.
 *
 * CDP can dismiss the File System Access pickers but not choose files in them, and it cannot answer
 * the browser's permission prompt. Handles of files on disk therefore come from a real file drop
 * (`getAsFileSystemHandle`), and the granted read-write state from an origin-private handle; the
 * picker functions return those handles.
 */

import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const SURFACE = 1;
const UNSUPPORTED = -2;
const PERMISSION_DENIED = -3;
const INVALID_ARG = -4;
const NOT_FOUND = -5;
const IO_ERROR = -7;
const READ = 1;
const READ_WRITE = 2;
const GRANTED = 1;
const PROMPT = 2;

const PICK_MANY = 1;
const PICK_DIRECTORY = 2;

/** Defines `__fs(op, arg, flag, text)`, which resolves with the value or `{ err: status }`. */
const INSTALL_PROBE = `
  window.__fs = async (op, arg = '', flag = 0, text = '') => {
    try {
      const v = await window.__nvWasmMod.host_services_filesystem(
        ${SURFACE}, op, arg, flag, new TextEncoder().encode(text));
      return v instanceof Uint8Array ? new TextDecoder().decode(v) : v;
    } catch (err) {
      if (typeof err !== 'number') throw err;
      return { err };
    }
  };
  window.__pickers = {
    open: window.showOpenFilePicker, dir: window.showDirectoryPicker, save: window.showSaveFilePicker,
  };
  true`;

/** Removes the File System Access pickers, as in Firefox and Safari. */
const HIDE_PICKERS = `
  window.showOpenFilePicker = window.showDirectoryPicker = window.showSaveFilePicker = undefined; true`;
const RESTORE_PICKERS = `
  window.showOpenFilePicker = window.__pickers.open;
  window.showDirectoryPicker = window.__pickers.dir;
  window.showSaveFilePicker = window.__pickers.save; true`;

async function waitUntil(what, check, timeoutMs = 10000) {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const value = check();
    if (value) return value;
    if (Date.now() > deadline) throw new Error(`Filesystem E2E: timed out waiting for ${what}`);
    await new Promise((r) => setTimeout(r, 25));
  }
}

/**
 * Saves the downloads of the browser into `dir`. Returns `read(name)`, which waits until the browser
 * says that the download `name` is complete: the file is there before its content is.
 */
async function trackDownloads(cdp, dir) {
  const names = new Map();
  const states = new Map();
  cdp.on("Browser.downloadWillBegin", ({ guid, suggestedFilename }) => names.set(guid, suggestedFilename));
  cdp.on("Browser.downloadProgress", ({ guid, state }) => states.set(names.get(guid), state));
  await cdp.send("Browser.setDownloadBehavior", { behavior: "allow", downloadPath: dir, eventsEnabled: true });
  return async (name) => {
    await waitUntil(`the download of ${name}`, () => {
      assert.notEqual(states.get(name), "canceled", `the browser canceled the download of ${name}`);
      return states.get(name) === "completed";
    });
    return fs.readFileSync(path.join(dir, name), "utf8");
  };
}

export async function runFilesystemWebSuite({ cdp, evalJs, waitForCondition, clickElement, capturePng, qaDir }) {
  console.log("  [Filesystem] generated web host binding (OPFS, pickers, grants, downloads)");
  const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "nv-web-e2e-fs-")));
  const downloads = path.join(dir, "downloads");
  fs.mkdirSync(downloads);
  const readDownload = await trackDownloads(cdp, downloads);

  const ready = async () => {
    await waitForCondition(
      cdp,
      "filesystem probe export",
      () => typeof window.__nvWasmMod?.host_services_filesystem === "function" && window.__nvController
    );
    await evalJs(cdp, INSTALL_PROBE);
  };
  const call = (...args) => evalJs(cdp, `__fs(...${JSON.stringify(args)})`);
  /** Starts a call inside a user gesture; `await finish()` returns its result. */
  const callWithGesture = async (...args) => {
    await cdp.send("Runtime.evaluate", {
      expression: `window.__pending = __fs(...${JSON.stringify(args)}); undefined`,
      userGesture: true,
    });
    return () => evalJs(cdp, "window.__pending");
  };
  const choosers = [];
  cdp.on("Page.fileChooserOpened", (ev) => choosers.push(ev));
  /** Catches file dialogs for `choose`, or dismisses them. */
  const interceptDialogs = async ({ dismiss = false } = {}) => {
    choosers.length = 0;
    await cdp.send("Page.setInterceptFileChooserDialog", { enabled: true, cancel: dismiss });
  };
  const nextChooser = () => waitUntil("a file chooser", () => choosers.shift());
  const choose = async (files) =>
    cdp.send("DOM.setFileInputFiles", { files, backendNodeId: (await nextChooser()).backendNodeId });

  try {
    await ready();
    await opfsSection({ cdp, evalJs, call });
    await domFallbackSection({ cdp, evalJs, call, callWithGesture, choose, interceptDialogs, dir, readDownload });
    await grantSection({ cdp, evalJs, call, callWithGesture, interceptDialogs, ready, dir });
    await studioSection({ capturePng, qaDir, cdp, evalJs, waitForCondition, clickElement, choose, interceptDialogs, dir, readDownload });
  } finally {
    await cdp.send("Page.setInterceptFileChooserDialog", { enabled: false });
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

async function opfsSection({ cdp, evalJs, call }) {
  assert.deepEqual(await call("capabilities"), [true, false, true, true, true, true, true, false]);
  assert.deepEqual(
    [await call("path", "", 1), await call("path", "", 4), await call("path", "", 5)],
    ["opfs://data", "opfs://temp", { err: UNSUPPORTED }]
  );
  const file = "opfs://data/e2e/nested/my%20n%C3%B6te.txt";
  assert.equal(await call("write", file, 0, "first version, longer"), true);
  assert.equal(await call("write", file, 0, "second"), true);
  assert.equal(await call("read", file), "second", "a shorter write truncates");
  const names = await evalJs(
    cdp,
    `(async () => {
      let d = await navigator.storage.getDirectory();
      for (const n of ['data', 'e2e', 'nested']) d = await d.getDirectoryHandle(n);
      return Array.fromAsync(d.keys());
    })()`
  );
  assert.deepEqual(names, ["my nöte.txt"], "the file has its decoded name in the browser's storage");

  for (const uri of ["opfs://data", "opfs://data/e2e", "opfs://data/e2e/", `${file}/child`]) {
    assert.deepEqual(await call("read", uri), { err: IO_ERROR }, `read ${uri}`);
    assert.deepEqual(await call("write", uri, 0, "x"), { err: IO_ERROR }, `write ${uri}`);
    assert.deepEqual(await call("delete", uri), { err: IO_ERROR }, `delete ${uri}`);
  }
  for (const uri of ["", "opfs://data/../x", "opfs://data/%2e%2e/x", "opfs://data/a%2Fb"]) {
    assert.deepEqual(await call("read", uri), { err: INVALID_ARG }, `read ${uri}`);
  }
  assert.deepEqual(await call("read", "opfs://data/e2e/missing"), { err: NOT_FOUND });
  assert.deepEqual(await call("read", "https://nv.dev/x"), { err: UNSUPPORTED });

  const origin = await evalJs(cdp, "location.origin");
  await cdp.send("Storage.overrideQuotaForOrigin", { origin, quotaSize: 1024 });
  try {
    assert.deepEqual(await call("write", file, 0, "x".repeat(256 * 1024)), { err: IO_ERROR });
    assert.equal(await call("read", file), "second", "a write over quota keeps the old contents");
  } finally {
    await cdp.send("Storage.overrideQuotaForOrigin", { origin });
  }

  assert.equal(await call("persist", file, READ_WRITE), file);
  assert.equal(await call("check", file, READ_WRITE), GRANTED);
  assert.equal(await call("delete", file), true);
  assert.deepEqual(await call("read", file), { err: NOT_FOUND });
  console.log("    PASS filesystem: OPFS read/write/delete, directory and URI errors, quota");
}

async function domFallbackSection({ cdp, evalJs, call, callWithGesture, choose, interceptDialogs, dir, readDownload }) {
  fs.writeFileSync(path.join(dir, "a b.txt"), "file a");
  fs.writeFileSync(path.join(dir, "c.txt"), "file c");
  const tree = path.join(dir, "my proj");
  fs.mkdirSync(path.join(tree, "src"), { recursive: true });
  fs.writeFileSync(path.join(tree, "src", "main.rs"), "fn main() {}");

  await evalJs(cdp, HIDE_PICKERS);
  await interceptDialogs();
  assert.deepEqual((await call("capabilities")).slice(2), [true, true, false, true, false, false]);

  let finish = await callWithGesture("pick", "txt", PICK_MANY);
  await choose([path.join(dir, "a b.txt"), path.join(dir, "c.txt")]);
  const files = await finish();
  assert.equal(files.length, 2);
  assert.match(files[0], /^nv-file:\/\/\d+\/a%20b\.txt$/);
  assert.deepEqual([await call("read", files[0]), await call("read", files[1])], ["file a", "file c"]);
  assert.deepEqual(await call("write", files[0], 0, "x"), { err: UNSUPPORTED });
  assert.deepEqual(await call("persist", files[0], READ), { err: UNSUPPORTED });
  assert.equal(await evalJs(cdp, `document.querySelectorAll('input[type=file]').length`), 0);

  finish = await callWithGesture("pick", "", PICK_DIRECTORY);
  await choose([tree]);
  const [root, ...rest] = await finish();
  assert.deepEqual(rest, []);
  assert.match(root, /\/my%20proj$/);
  assert.equal(await call("read", `${root}/src/main.rs`), "fn main() {}");
  assert.deepEqual(await call("read", `${root}/src`), { err: IO_ERROR });

  await interceptDialogs({ dismiss: true });
  finish = await callWithGesture("pick", "txt");
  assert.deepEqual(await finish(), [], "dismissing the dialog is an empty selection");

  const uri = await (await callWithGesture("save", "../my report.csv"))();
  assert.match(uri, /^nv-download:\/\/\d+\/my%20report\.csv$/);
  assert.equal(await call("write", uri, 0, "a,b\n1,2"), true);
  assert.equal(await readDownload("my report.csv"), "a,b\n1,2");
  assert.deepEqual(await call("delete", uri), { err: UNSUPPORTED });
  await evalJs(cdp, RESTORE_PICKERS);
  console.log("    PASS filesystem: <input> files, directory and dismissal, <a download> on disk");
}

/** Drops `files` on the page and keeps their handles as `window.__handles`. */
async function dropHandles(cdp, evalJs, files) {
  await evalJs(
    cdp,
    `window.__dropped = new Promise((resolve) => {
      const el = document.createElement('div');
      el.style.cssText = 'position:fixed;inset:0;z-index:2147483647';
      el.addEventListener('dragover', (e) => e.preventDefault());
      el.addEventListener('drop', async (e) => {
        e.preventDefault();
        el.remove();
        window.__handles = await Promise.all(Array.from(e.dataTransfer.items, (i) => i.getAsFileSystemHandle()));
        resolve(window.__handles.map((h) => h?.kind));
      });
      document.body.append(el);
    }); undefined`
  );
  const data = { items: [], files, dragOperationsMask: 1 };
  for (const type of ["dragEnter", "dragOver", "drop"]) {
    await cdp.send("Input.dispatchDragEvent", { type, x: 200, y: 200, data });
  }
  return evalJs(cdp, "window.__dropped");
}

async function grantSection({ cdp, evalJs, call, callWithGesture, interceptDialogs, ready, dir }) {
  // The real pickers, dismissed.
  await interceptDialogs({ dismiss: true });
  assert.deepEqual(await (await callWithGesture("pick", "txt,c++,tar.gz"))(), []);
  assert.deepEqual(await (await callWithGesture("pick", "", PICK_DIRECTORY))(), []);
  assert.equal(await (await callWithGesture("save", "report.csv"))(), null);
  await cdp.send("Page.setInterceptFileChooserDialog", { enabled: false });

  const onDisk = path.join(dir, "grant.txt");
  const folder = path.join(dir, "folder");
  fs.writeFileSync(onDisk, "from disk");
  fs.mkdirSync(folder);
  fs.writeFileSync(path.join(folder, "in.txt"), "in folder");
  assert.deepEqual(await dropHandles(cdp, evalJs, [onDisk, folder]), ["file", "directory"]);
  await evalJs(
    cdp,
    `(async () => {
      const [file, folder] = window.__handles;
      const root = await navigator.storage.getDirectory();
      // Origin-private handles are always granted: the state after the user allows editing.
      const allowed = await root.getFileHandle('allowed.txt', { create: true });
      window.showOpenFilePicker = async () => [file, allowed];
      window.showDirectoryPicker = async () => folder;
      return true;
    })()`
  );
  const [uri, allowedUri] = await call("pick", "txt", PICK_MANY);
  const [folderUri] = await call("pick", "", PICK_DIRECTORY);
  assert.equal(await call("read", uri), "from disk");
  assert.equal(await call("read", `${folderUri}/in.txt`), "in folder");
  assert.deepEqual(await call("delete", folderUri), { err: IO_ERROR });
  const states = async (u) => [await call("check", u, READ), await call("check", u, READ_WRITE)];
  assert.deepEqual(await states(uri), [GRANTED, PROMPT], "readable, writing needs consent");
  assert.deepEqual(await states(allowedUri), [GRANTED, GRANTED]);
  const tokens = [];
  for (const [u, mode] of [[uri, READ_WRITE], [`${folderUri}/in.txt`, READ], [allowedUri, READ_WRITE]]) {
    tokens.push(await call("persist", u, mode));
  }
  for (const token of tokens) assert.match(token, /^nv-grant:\/\/[0-9a-f-]{36}$/);

  await cdp.send("Page.reload");
  await waitUntilReloaded(cdp, evalJs);
  await ready();
  // The fresh page has seen no user gesture, which pickers and permission prompts require.
  assert.deepEqual(await call("pick", "txt"), { err: PERMISSION_DENIED });
  assert.deepEqual(await call("save", "a.txt"), { err: PERMISSION_DENIED });
  await evalJs(cdp, HIDE_PICKERS);
  assert.deepEqual(await call("pick", "txt"), { err: PERMISSION_DENIED });
  assert.deepEqual(await call("save", "a.txt"), { err: PERMISSION_DENIED });
  await evalJs(cdp, RESTORE_PICKERS);
  assert.deepEqual(await call("read", uri), { err: NOT_FOUND }, "picker URIs end with the page");
  const restored = [];
  for (const token of tokens) restored.push(await call("resolve", token));
  assert.match(restored[0], /^nv-file:\/\/\d+\/grant\.txt$/);
  assert.match(restored[1], /^nv-file:\/\/\d+\/folder\/in\.txt$/);
  assert.equal(await call("resolve", tokens[0]), restored[0], "one entry per token");
  assert.deepEqual(await states(restored[0]), [PROMPT, PROMPT], "a reload drops consent, not the grant");
  assert.deepEqual(await call("read", restored[0]), { err: PERMISSION_DENIED });
  assert.deepEqual(await call("request", restored[0], READ), { err: PERMISSION_DENIED });

  assert.equal(await call("request", restored[2], READ_WRITE), GRANTED);
  assert.equal(await call("write", restored[2], 0, "edited in place"), true);
  assert.equal(await call("read", restored[2]), "edited in place");
  assert.equal(await call("delete", restored[2]), true);
  assert.deepEqual(await call("read", restored[2]), { err: NOT_FOUND });

  for (const token of tokens) {
    assert.equal(await call("release", token), true);
    assert.deepEqual(await call("resolve", token), { err: NOT_FOUND });
    assert.equal(await call("release", token), true, "releasing again is a no-op");
  }
  console.log("    PASS filesystem: picker dismissal, permission states, grants across a reload");
}

async function waitUntilReloaded(cdp, evalJs) {
  for (;;) {
    if (await evalJs(cdp, "window.__fs === undefined && document.readyState === 'complete'").catch(() => false)) return;
    await new Promise((r) => setTimeout(r, 50));
  }
}

async function studioSection({ capturePng, qaDir, cdp, evalJs, waitForCondition, clickElement, choose, interceptDialogs, dir, readDownload }) {
  const source = path.join(dir, "field notes.md");
  fs.writeFileSync(source, "Observed at dawn.\n");
  await evalJs(cdp, HIDE_PICKERS);
  await interceptDialogs();
  const button = (id) => `document.querySelector('#app [data-testid="${id}"]')`;
  await clickElement(cdp, button("nav-docs"), "Docs");
  await waitForCondition(cdp, "Docs import button", () =>
    Boolean(document.querySelector('#app [data-testid="doc-import-md"]'))
  );
  await clickElement(cdp, button("doc-import-md"), "Import .md");
  await choose([source]);
  await waitForCondition(cdp, "imported document", () => {
    const text = document.getElementById("app").innerText;
    return text.includes("field notes") && text.includes("Observed at dawn.");
  });
  if (qaDir) await capturePng(cdp, qaDir, "studio-docs-import");
  await clickElement(cdp, button("doc-save-md"), "Save .md");
  assert.match(await readDownload("field-notes.md"), /Observed at dawn\./);
  console.log("    PASS filesystem: Studio imports a Markdown file and saves it as a download");
}
