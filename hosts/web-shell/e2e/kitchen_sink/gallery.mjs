/**
 * The kitchen-sink deals as a gallery, in real Chrome: cards next to each other with pictures, a card that the mouse drags
 * into another group and between two others, the keys, and two cards next to each other on a phone.
 */

import { capturePng, findByTestId, setViewport } from "./helpers.mjs";
import { MOD, expect, key, mouse, textOf } from "./collection_helpers.mjs";

const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** The cards and headings on the screen, from top to bottom and from left to right. */
const shown = (evalJs, cdp) => evalJs(cdp, `(() => {
  const root = document.querySelector('[data-testid="ks-deals-grid"]').getBoundingClientRect();
  const all = (selector) => [...document.querySelectorAll(selector)].map((node) => {
    const r = node.getBoundingClientRect();
    return { id: node.dataset.testid, at: Number(node.dataset.testid.split('-').at(-1)), x: r.left, y: r.top, width: r.width, height: r.height,
      says: (node.closest('[role="treeitem"]') ?? node).getAttribute('aria-label') };
  }).filter((r) => r.height > 0 && r.y + r.height > root.top && r.y < root.bottom).sort((a, b) => a.y - b.y || a.x - b.x);
  return {
    root: root.toJSON(),
    cards: all('[data-testid^="ks-deals-ground-"]'),
    headings: all('[role="treeitem"][aria-expanded][data-testid^="ks-deals-line-"]'),
  };
})()`);

const inRow = (cards) => cards.filter((card) => Math.abs(card.y - cards[0].y) < 1);
const centre = (card) => [card.x + card.width / 2, card.y + card.height / 2];

export async function runGallerySuite(ctx) {
  const { cdp, waitForCondition, clickElement, evalJs, qaDir } = ctx;
  await clickElement(cdp, findByTestId("ks-deals-layout-option-gallery"), "Show the deals as a gallery");
  await clickElement(cdp, findByTestId("ks-deals-logos-option-cover"), "With their logos");
  await waitForCondition(cdp, "The pictures", () => {
    const pictures = [...document.querySelectorAll('[data-slot="collection-cover"] img')];
    return pictures.length > 2 && pictures.every((picture) => picture.complete && picture.naturalWidth > 0);
  });
  // It opens where people were on the board, and the pictures make its cards higher. Then it goes to its beginning, with
  // whole cards in the window for the mouse.
  await evalJs(cdp, `(() => {
    const grid = document.querySelector('[data-testid="ks-deals-grid"]');
    grid.scrollIntoView({ block: 'center' });
    grid.scrollTop = 0;
  })()`);
  await waitForCondition(cdp, "The first group", () => Boolean(document.querySelector('[data-testid="ks-deals-line-0"]')));
  await wait(200);
  const { root, cards, headings } = await shown(evalJs, cdp);
  const row = inRow(cards);
  expect(row.length >= 3, "cards stand next to each other", row);
  expect(new Set(row.map((card) => Math.round(card.height))).size === 1, "the cards of a row are as high as each other", row);
  expect(headings[0].width > root.width - 60, "a heading goes from one side to the other", headings[0]);
  const cover = await evalJs(cdp, `document.querySelector('[data-slot="collection-cover"]').getBoundingClientRect().toJSON()`);
  expect(Math.abs(cover.width / cover.height - 2) < 0.05, "a picture is twice as wide as high", cover);
  await capturePng(cdp, qaDir, "gallery-1");
  await dragCard(ctx);
  await goWithKeys(ctx);
  await galleryOnPhone(ctx);
}

/** People drag the first card behind the second one, and take it back. */
async function dragCard({ cdp, evalJs, waitForCondition, qaDir }) {
  const { cards } = await shown(evalJs, cdp);
  const [first, second, third] = cards;
  const from = { x: first.x + 40, y: first.y + first.height - 30 };
  const to = { x: second.x + second.width - 20, y: second.y + second.height / 2 };
  await mouse(cdp, "mouseMoved", from.x, from.y, 0);
  await mouse(cdp, "mousePressed", from.x, from.y);
  for (let step = 1; step <= 12; step++) {
    await mouse(cdp, "mouseMoved", from.x + ((to.x - from.x) * step) / 12, from.y + ((to.y - from.y) * step) / 12);
    await wait(16);
  }
  await waitForCondition(cdp, "The card in the hand", () => Boolean(document.querySelector('[data-testid="ks-deals-hand"]')));
  await capturePng(cdp, qaDir, "gallery-2-dragged");
  await mouse(cdp, "mouseReleased", to.x, to.y, 0);
  await waitForCondition(cdp, "Nothing in the hand", () => !document.querySelector('[data-testid="ks-deals-hand"]'));
  const after = (await shown(evalJs, cdp)).cards;
  expect(after[0].says === second.says && after[1].says === first.says && after[2].says === third.says,
    "the card is behind the other one", { before: cards.slice(0, 3), after: after.slice(0, 3) });
  await key(cdp, "z", MOD);
  await waitForCondition(cdp, "One undo takes it back", `() =>
    document.querySelector('[data-testid="${first.id.replace("ground", "line")}"]')?.getAttribute('aria-label') === ${JSON.stringify(first.says)}`);
  console.log("    PASS Collection gallery: cards with pictures stand next to each other, and the mouse puts one between others");
}

async function goWithKeys({ cdp, evalJs, waitForCondition }) {
  const { cards } = await shown(evalJs, cdp);
  const columns = inRow(cards).length;
  const [x, y] = centre(cards[0]);
  const active = () => evalJs(cdp, `document.activeElement?.getAttribute('aria-activedescendant')`);
  // Where people are when they open a card is where the keys go on.
  await mouse(cdp, "mouseMoved", x, y, 0);
  await mouse(cdp, "mousePressed", x, y);
  await mouse(cdp, "mouseReleased", x, y, 0);
  await waitForCondition(cdp, "The card is open", () => document.querySelector('[data-testid="ks-deals-opened"]').textContent.startsWith("Opened"));
  await key(cdp, "ArrowRight");
  expect((await active())?.endsWith(`-${cards[1].at}`), "to the right is the next card", await active());
  await key(cdp, "ArrowDown");
  expect((await active())?.endsWith(`-${cards[1 + columns].at}`), "below it is the one in its column", await active());
  await key(cdp, "ArrowUp");
  await key(cdp, "ArrowLeft");
  await key(cdp, "Enter");
  expect(cards[0].says.startsWith((await textOf(evalJs, cdp, "ks-deals-opened")).replace("Opened: ", "")), "Enter opens the first one", cards[0]);
  console.log("    PASS Collection gallery: the arrow keys go to the card that is there");
}

async function galleryOnPhone({ cdp, evalJs, waitForCondition, clickElement, qaDir }) {
  await setViewport(cdp, 390, 844, true);
  await clickElement(cdp, findByTestId("ks-deals-logos-option-avatar"), "Round logos");
  await clickElement(cdp, findByTestId("ks-deals-rows-option-compact"), "Small cards");
  // The frame of the page takes a part of the window, so there is only room for one card next to another in a wide one.
  for (const [width, count] of [[390, 1], [480, 2]]) {
    await setViewport(cdp, width, 844, true);
    await evalJs(cdp, `document.querySelector('[data-testid="ks-deals-root"]').scrollIntoView({ block: 'center' })`);
    await wait(300);
    const { root, cards } = await shown(evalJs, cdp);
    const row = inRow(cards);
    expect(row.length === count, `${count} next to each other in ${width}`, row);
    const last = row[count - 1];
    expect(row[0].x >= root.left + 8 && last.x + last.width <= root.right - 8, "they have room at the sides", { root, row });
    await capturePng(cdp, qaDir, `gallery-3-phone-${width}`);
  }
  await clickElement(cdp, findByTestId("ks-deals-rows-option-medium"), "The usual size");
  await clickElement(cdp, findByTestId("ks-deals-logos-option-"), "No logos");
  await waitForCondition(cdp, "No pictures", () => !document.querySelector('[data-testid="ks-deals-root"] img'));
  console.log("    PASS Collection gallery: as many small cards next to each other as a phone has room for");
}
