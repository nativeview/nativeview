/**
 * The kitchen-sink deals as a board, in real Chrome: a card that the mouse drags to another stage, the same with the keys
 * and from the menu, a stage that people hide, and one stage at a time on a phone, with a card that a finger drops on a name.
 */

import { capturePng, findByTestId, setViewport } from "./helpers.mjs";
import { ALT, MOD, SHIFT, expect, key, mouse, textOf } from "./collection_helpers.mjs";

const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** The headings of the stages on the screen, in the order in which people see them. */
const stagesOf = (evalJs, cdp) => evalJs(cdp, `(() => {
  const root = document.querySelector('[data-testid="ks-deals-lanes"]').getBoundingClientRect();
  return [...document.querySelectorAll('[data-testid^="ks-deals-lane-"]')].map((lane) => {
    const r = lane.getBoundingClientRect();
    const heading = lane.querySelector('[data-testid^="ks-deals-line-"]');
    const cards = [...lane.querySelectorAll('[data-testid^="ks-deals-card-"]')].filter((card) => {
      // One that is scrolled away is there too, but nobody can touch it.
      const c = card.getBoundingClientRect();
      return card.contains(document.elementFromPoint(c.left + 40, c.top + 22));
    }).map((card) => {
      const c = card.getBoundingClientRect();
      return { id: card.dataset.testid, x: c.left + c.width / 2, y: c.top + c.height / 2, title: { x: c.left + 40, y: c.top + 22 }, height: c.height, width: c.width, says: card.getAttribute('aria-label') ?? card.textContent };
    }).filter((card) => card.height > 0).sort((a, b) => a.y - b.y);
    return { id: lane.dataset.testid, label: heading?.getAttribute('aria-label'), left: r.left, right: r.right, top: r.top, bottom: r.bottom, cards };
  }).filter((lane) => lane.right > root.left + 20 && lane.left < root.right - 20).sort((a, b) => a.left - b.left);
})()`);

/** Clicks an item of an open menu where it stands: a menu closes, or moves, when the page is scrolled first. */
async function choose({ cdp, evalJs }, item) {
  const at = await evalJs(cdp, `(() => {
    const r = document.querySelector('[data-testid="ks-deals-menu-item-${item}"]').getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  })()`);
  for (const [type, buttons] of [["mouseMoved", 0], ["mousePressed", 1], ["mouseReleased", 0]]) await mouse(cdp, type, at.x, at.y, buttons);
}

const countIn = (label) => Number(/(\d+) records?/.exec(label ?? "")?.[1] ?? Number.NaN);

export async function runBoardSuite(ctx) {
  const { cdp, waitForCondition, clickElement, evalJs, qaDir } = ctx;
  await clickElement(cdp, findByTestId("ks-deals-layout-option-board"), "Show the deals as a board");
  await waitForCondition(cdp, "The stages", () => document.querySelectorAll('[data-testid^="ks-deals-lane-"]').length >= 3);
  await wait(200);
  const stages = await stagesOf(evalJs, cdp);
  expect(stages.length >= 3 && stages[0].label.startsWith("Lead"), "the stages stand next to each other", stages.map((s) => s.label));
  expect(stages.every((s) => s.cards.length > 1), "they have cards", stages.map((s) => s.cards.length));
  await capturePng(cdp, qaDir, "board-1");
  await dragCard(ctx);
  await moveWithKeys(ctx);
  await menuOfCard(ctx);
  await hideStage(ctx);
  await boardOnPhone(ctx);
}

/** People see the card in the hand where the pointer is, however far the page is scrolled. */
async function expectInHand({ cdp, evalJs }, x, y) {
  const hand = await evalJs(cdp, `document.querySelector('[data-testid="ks-deals-hand"]').getBoundingClientRect().toJSON()`);
  const isHeld = x >= hand.left - 12 && x <= hand.right + 12 && y >= hand.top - 12 && y <= hand.bottom + 12;
  expect(isHeld, "the card is under the pointer", { x, y, hand });
}

async function dragCard({ cdp, evalJs, waitForCondition, qaDir }) {
  const [lead, talks] = await stagesOf(evalJs, cdp);
  // People take a card where its title is, which is a node of its own.
  const card = lead.cards[1].title;
  await mouse(cdp, "mouseMoved", card.x, card.y, 0);
  await mouse(cdp, "mousePressed", card.x, card.y);
  const to = { x: (talks.left + talks.right) / 2, y: (talks.top + talks.bottom) / 2 };
  for (let step = 1; step <= 12; step++) {
    await mouse(cdp, "mouseMoved", card.x + ((to.x - card.x) * step) / 12, card.y + ((to.y - card.y) * step) / 12);
    await wait(16);
  }
  await waitForCondition(cdp, "The card in the hand", () => Boolean(document.querySelector('[data-testid="ks-deals-hand"]')));
  await expectInHand({ cdp, evalJs }, to.x, to.y);
  await capturePng(cdp, qaDir, "board-2-dragged");
  await mouse(cdp, "mouseReleased", to.x, to.y, 0);
  await waitForCondition(cdp, "Nothing in the hand", () => !document.querySelector('[data-testid="ks-deals-hand"]'));
  const after = await stagesOf(evalJs, cdp);
  expect(countIn(after[0].label) === countIn(lead.label) - 1 && countIn(after[1].label) === countIn(talks.label) + 1,
    "the card is in the other stage", { before: [lead.label, talks.label], after: after.map((s) => s.label) });
  expect((await textOf(evalJs, cdp, "ks-deals-opened")).startsWith("Open a deal"), "a drag opens nothing", null);
  const active = await evalJs(cdp, "document.activeElement?.dataset.testid");
  expect(active === "ks-deals-lanes", "the board has the keys", active);
  await key(cdp, "z", MOD);
  await waitForCondition(cdp, "One undo takes it back", `() =>
    document.querySelector('[data-testid="ks-deals-line-0"]')?.getAttribute('aria-label') === ${JSON.stringify(lead.label)}`);
  console.log("    PASS Collection board: a card goes to another stage with the mouse");
}

async function moveWithKeys({ cdp, evalJs, waitForCondition, clickElement }) {
  const [lead] = await stagesOf(evalJs, cdp);
  await clickElement(cdp, findByTestId("ks-deals-line-0"), "The heading of the first stage");
  await key(cdp, "ArrowDown");
  const here = () => evalJs(cdp, `document.activeElement?.getAttribute('aria-activedescendant')`);
  expect((await here()) === "ks-deals-line-1", "the arrow goes to the first card", await here());
  await key(cdp, "ArrowRight", ALT | SHIFT);
  await waitForCondition(cdp, "The card is in the next stage", `() => {
    const label = document.querySelector('[data-testid="ks-deals-line-0"]')?.getAttribute('aria-label');
    return label && !label.includes(${JSON.stringify(lead.label.split(", ")[1])});
  }`);
  await key(cdp, "z", MOD);
  await waitForCondition(cdp, "It is back", `() =>
    document.querySelector('[data-testid="ks-deals-line-0"]')?.getAttribute('aria-label') === ${JSON.stringify(lead.label)}`);
  // The page behind the board does not scroll with the keys.
  const top = () => evalJs(cdp, `document.querySelector('[data-testid="ks-deals-root"]').getBoundingClientRect().top`);
  const before = await top();
  await key(cdp, "ArrowDown");
  await key(cdp, "ArrowRight");
  await wait(300);
  expect((await top()) === before, "the page stays where it is", { before, after: await top() });
  console.log("    PASS Collection board: the keys go from card to card and move them");
}

async function menuOfCard({ cdp, evalJs, waitForCondition, clickElement, qaDir }) {
  await clickElement(cdp, findByTestId("ks-deals-line-0"), "The heading of the first stage");
  await key(cdp, "ArrowDown");
  await key(cdp, "ArrowDown", ALT);
  await waitForCondition(cdp, "The menu with the focus", () => document.activeElement?.dataset.testid === "ks-deals-menu");
  await wait(250);
  const at = await evalJs(cdp, `(() => {
    const [menu, button] = ['menu', 'options-1'].map((id) => document.querySelector('[data-testid="ks-deals-' + id + '"]')?.getBoundingClientRect());
    if (!menu || !button) return null;
    const gap = Math.min(Math.abs(menu.top - button.bottom), Math.abs(button.top - menu.bottom));
    return { gap, menu: menu.toJSON(), button: button.toJSON(), height: innerHeight };
  })()`);
  expect(at && at.gap < 16 && at.menu.top >= 0 && at.menu.bottom <= at.height + 0.5, "it stands at the button of the card", at);
  await capturePng(cdp, qaDir, "board-3-menu");
  await key(cdp, "Escape");
  await waitForCondition(cdp, "The board has the keys again", () => document.activeElement?.dataset.testid === "ks-deals-lanes");
  await waitForCondition(cdp, "The menu has faded out", () => !document.querySelector('[data-testid="ks-deals-menu-item-open"]'));
  console.log("    PASS Collection board: the menu of a card has the keys while it is open");
}

async function hideStage(ctx) {
  const { cdp, evalJs, waitForCondition, clickElement, qaDir } = ctx;
  const names = async () => (await stagesOf(evalJs, cdp)).map((stage) => stage.label.split(",")[0]);
  const before = await names();
  await clickElement(cdp, findByTestId("ks-deals-options-0"), "The menu of the first stage");
  await waitForCondition(cdp, "Its menu", () => Boolean(document.querySelector('[data-testid="ks-deals-menu-item-hide"]')));
  await wait(250);
  await choose(ctx, "hide");
  await waitForCondition(cdp, "The stage is gone", `() =>
    !document.querySelector('[data-testid^="ks-deals-lane-"] [aria-label^="${before[0]},"]')`);
  await key(cdp, "End");
  await waitForCondition(cdp, "The tray at the end", () => {
    const tray = document.querySelector('[data-testid="ks-deals-tray"]')?.getBoundingClientRect();
    const root = document.querySelector('[data-testid="ks-deals-lanes"]').getBoundingClientRect();
    return Boolean(tray) && tray.left < root.right;
  });
  await wait(300);
  await capturePng(cdp, qaDir, "board-4-hidden");
  await evalJs(cdp, `(() => { const el = document.querySelector('[data-testid="ks-deals-lanes"]'); el.scrollLeft = el.scrollWidth; })()`);
  await waitForCondition(cdp, "All of the tray", () => {
    const line = document.querySelector('[data-testid="ks-deals-tray"] [role="treeitem"]')?.getBoundingClientRect();
    const root = document.querySelector('[data-testid="ks-deals-lanes"]').getBoundingClientRect();
    return Boolean(line) && line.right <= root.right + 1;
  });
  await clickElement(cdp, `document.querySelector('[data-testid="ks-deals-tray"] [role="treeitem"]')`, "Bring the stage back");
  await evalJs(cdp, `document.querySelector('[data-testid="ks-deals-lanes"]').scrollLeft = 0`);
  await waitForCondition(cdp, "It is the first again", `() => {
    const lane = document.querySelector('[data-testid="ks-deals-lane-0"] [aria-label^="${before[0]},"]');
    return Boolean(lane) && !document.querySelector('[data-testid="ks-deals-tray"]');
  }`);
  console.log("    PASS Collection board: a hidden stage waits at the end and comes back");
}

async function boardOnPhone({ cdp, evalJs, waitForCondition, qaDir }) {
  await setViewport(cdp, 390, 844, true);
  await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: true });
  try {
    await waitForCondition(cdp, "The names of the stages", () => Boolean(document.querySelector('[data-testid="ks-deals-names"] [role="tab"]')));
    await evalJs(cdp, `document.querySelector('[data-testid="ks-deals-root"]').scrollIntoView({ block: 'center' })`);
    await wait(300);
    const at = await evalJs(cdp, `(() => {
      const lanes = document.querySelector('[data-testid="ks-deals-lanes"]').getBoundingClientRect();
      const names = [...document.querySelectorAll('[data-testid="ks-deals-names"] [role="tab"]')].map((el) => {
        const r = el.getBoundingClientRect();
        return { label: el.getAttribute('aria-label'), selected: el.getAttribute('aria-selected'), x: r.left + r.width / 2, y: r.top + r.height / 2, height: r.height };
      }).sort((a, b) => a.x - b.x);
      return { left: lanes.left, right: lanes.right, y: lanes.top + lanes.height / 2, names, overflow: document.scrollingElement.scrollWidth - innerWidth };
    })()`);
    expect(at.overflow <= 0, "nothing is wider than the phone", at);
    expect(at.names.length >= 3 && at.names.every((name) => name.height >= 44), "names are high enough for a finger", at.names);
    expect(at.names[0].selected === "true" && at.names[1].selected === "false", "the first stage is there", at.names);
    const [only, ...others] = await stagesOf(evalJs, cdp);
    expect(others.length === 0 && Math.abs(only.right - only.left - (at.right - at.left)) < 1, "one stage at a time", { only, others });
    await capturePng(cdp, qaDir, "board-5-phone");

    const touch = (type, x, y) => cdp.send("Input.dispatchTouchEvent", { type, touchPoints: x === undefined ? [] : [{ x, y, id: 1 }] });
    // A swipe goes to the next stage, and the line below the names with it.
    await touch("touchStart", at.right - 40, at.y);
    for (let moved = 20; moved <= 260; moved += 20) {
      await touch("touchMove", at.right - 40 - moved, at.y);
      await wait(16);
    }
    await touch("touchEnd");
    await waitForCondition(cdp, "The next stage", `() => {
      const lanes = document.querySelector('[data-testid="ks-deals-lanes"]');
      const tabs = [...document.querySelectorAll('[data-testid="ks-deals-names"] [role="tab"]')];
      const second = tabs.find((el) => el.getAttribute('aria-label') === ${JSON.stringify(at.names[1].label)});
      return Math.abs(lanes.scrollLeft - lanes.clientWidth) < 1 && second?.getAttribute('aria-selected') === 'true';
    }`);
    await wait(200);

    // A finger holds a card, and drops it on the name of another stage.
    const shown = (await stagesOf(evalJs, cdp))[0];
    const card = shown.cards[0].title;
    const names = await evalJs(cdp, `[...document.querySelectorAll('[data-testid="ks-deals-names"] [role="tab"]')].map((el) => {
      const r = el.getBoundingClientRect();
      return { label: el.getAttribute('aria-label'), selected: el.getAttribute('aria-selected'), x: r.left + r.width / 2, y: r.top + r.height / 2 };
    }).filter((name) => name.x > 10 && name.x < innerWidth - 10).sort((a, b) => a.x - b.x)`);
    const target = names.find((name) => name.selected === "false");
    await touch("touchStart", card.x, card.y);
    await wait(700);
    await waitForCondition(cdp, "The card in the hand", () => Boolean(document.querySelector('[data-testid="ks-deals-hand"]')));
    for (let step = 1; step <= 10; step++) {
      await touch("touchMove", card.x + ((target.x - card.x) * step) / 10, card.y + ((target.y - card.y) * step) / 10);
      await wait(16);
    }
    await expectInHand({ cdp, evalJs }, target.x, target.y);
    await waitForCondition(cdp, "The card makes room for the names", `() => {
      const hand = document.querySelector('[data-testid="ks-deals-hand"]');
      const card = hand.firstElementChild.getBoundingClientRect();
      const names = document.querySelector('[data-testid="ks-deals-names"]').getBoundingClientRect();
      return card.top >= names.bottom && card.width < hand.getBoundingClientRect().width * 0.6;
    }`);
    await capturePng(cdp, qaDir, "board-6-phone-dragged");
    await touch("touchEnd");
    const label = target.label.split(",")[0];
    await waitForCondition(cdp, "The card is in the stage of that name", `() => {
      const name = [...document.querySelectorAll('[data-testid="ks-deals-names"] [role="tab"]')].find((el) => el.getAttribute('aria-label').startsWith(${JSON.stringify(`${label},`)}));
      return name?.getAttribute('aria-label').includes(${JSON.stringify(`${countIn(target.label) + 1} records`)});
    }`);
    console.log("    PASS Collection board: a phone shows one stage at a time, and a card is dropped on a name");

    // With a keyboard, the names are tabs.
    const strip = `document.querySelector('[data-testid="ks-deals-names"]')`;
    const current = () => evalJs(cdp, `${strip}.querySelector('[aria-selected="true"]')?.id`);
    const before = await current();
    await evalJs(cdp, `${strip}.focus()`);
    await key(cdp, "End");
    await waitForCondition(cdp, "The last stage", `() => {
      const selected = ${strip}.querySelector('[aria-selected="true"]')?.id;
      return selected && selected !== ${JSON.stringify(before)} && ${strip}.getAttribute('aria-activedescendant') === selected;
    }`);
    await key(cdp, "Home");
    await waitForCondition(cdp, "The first stage", `() => ${strip}.querySelector('[aria-selected="true"]')?.id === 'ks-deals-name-0'`);
    expect((await evalJs(cdp, "document.activeElement?.dataset.testid")) === "ks-deals-names", "the names keep the keys", null);
    console.log("    PASS Collection board: the arrows go from name to name");
  } finally {
    await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: false });
  }
}
