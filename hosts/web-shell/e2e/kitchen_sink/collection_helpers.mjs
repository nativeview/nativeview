/** What the browser tests of tables, lists and boards share. */

import { pressKey } from "../helpers.mjs";

export const ALT = 1;
export const MOD = process.platform === "darwin" ? 4 : 2;
export const SHIFT = 8;

export const key = (cdp, name, modifiers = 0) => {
  const isLetter = /^[a-z]$/.test(name);
  return pressKey(cdp, {
    key: name,
    code: isLetter ? `Key${name.toUpperCase()}` : name,
    windowsVirtualKeyCode: isLetter ? name.toUpperCase().charCodeAt(0) : { Enter: 13, Escape: 27, Tab: 9, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, End: 35, Home: 36 }[name] || 0,
    modifiers,
    text: name === "Enter" ? "\r" : "",
  });
};

export const textOf = (evalJs, cdp, id) => evalJs(cdp, `document.querySelector('[data-testid="${id}"]')?.textContent ?? null`);

export function expect(is, what, detail) {
  if (!is) throw new Error(`Collection: ${what}: ${JSON.stringify(detail)}`);
}
