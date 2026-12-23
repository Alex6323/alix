import assert from "node:assert/strict";
import test from "node:test";

import { createKidsPicker, kidsCatalogFailed } from "../../web/alix-kids/kids/picker.js";

class Node {
  constructor(tag) {
    this.tagName = tag.toUpperCase();
    this.children = [];
    this.className = "";
    this.textContent = "";
    this.listeners = new Map();
  }

  appendChild(child) {
    this.children.push(child);
    return child;
  }

  addEventListener(type, listener) {
    this.listeners.set(type, listener);
  }

  setAttribute() {}
}

function findClass(node, className) {
  if (node.className.split(" ").includes(className)) return node;
  for (const child of node.children) {
    const found = findClass(child, className);
    if (found) return found;
  }
  return null;
}

function pickerHarness(catalog) {
  const listing = { catalog };
  const document = { createElement: (tag) => new Node(tag) };
  const stage = new Node("main");
  const actionbar = new Node("nav");
  const el = (tag, className, text) => {
    const node = new Node(tag);
    node.className = className || "";
    node.textContent = text || "";
    return node;
  };
  let picker;
  const rerender = () => {
    stage.children = [];
    actionbar.children = [];
    picker.render();
  };
  picker = createKidsPicker({
    api: async () => listing.catalog,
    post: (body) => body,
    openStudy: () => {},
    rerender,
    isVisible: () => true,
    ui: { actionbar, document, el, mascot: () => new Node("div"), stage },
  });
  return { picker, stage, actionbar, listing };
}

test("kids catalog failure preserves the previous catalog and becomes retryable", () => {
  const catalog = { workspaces: [{ name: "animals" }] };
  const state = {
    currentBox: { name: "animals" },
    currentDeck: null,
    selectError: false,
    deckList: catalog,
    loadError: false,
  };

  const next = kidsCatalogFailed(state);

  assert.notEqual(next, state);
  assert.equal(next.deckList, catalog);
  assert.equal(next.currentBox, state.currentBox);
  assert.equal(next.loadError, true);
});

test("a box whose workspace cannot be read does not tell a kid it is all caught up", async () => {
  const run = pickerHarness({
    workspaces: [{
      name: "broken",
      label: "broken",
      state: "error",
      reviewable: false,
      members: [],
    }],
  });

  await run.picker.load();

  assert.equal(
    findClass(run.stage, "box-ready").textContent,
    "needs a grown-up 🔧",
    "an unreadable workspace (state error, no members) must not read as complete",
  );

  findClass(run.stage, "box").listeners.get("click")();

  assert.equal(
    findClass(run.stage, "soft").textContent,
    "This one needs a grown-up's help before practising. 🔧",
    "the opened box must not claim an unreadable workspace simply has no decks",
  );
});

test("a box with damaged progress does not tell a kid it is all caught up", async () => {
  const member = {
    name: "animals/facts.md",
    label: "Facts",
    state: "error",
    reviewable: false,
    reviewable_recognize: false,
    reviewable_recall: false,
  };
  const run = pickerHarness({
    workspaces: [{
      name: "animals",
      label: "Animals",
      reviewable: false,
      members: [member],
    }],
  });

  await run.picker.load();

  assert.equal(
    findClass(run.stage, "box-ready").textContent,
    "needs a grown-up 🔧",
    "the first screen must surface damaged progress instead of a false completion claim",
  );

  const mixed = pickerHarness({
    workspaces: [{
      name: "mixed",
      label: "Mixed",
      reviewable: true,
      members: [member, { ...member, name: "mixed/ready.md", state: "due", reviewable: true }],
    }],
  });

  await mixed.picker.load();

  assert.equal(
    findClass(mixed.stage, "box-ready").textContent,
    "ready to practise",
    "a healthy ready sibling keeps the existing box-level readiness behavior",
  );
});

test("a box with a deck that fails to load asks for a grown-up on every surface", async () => {
  const run = pickerHarness({
    workspaces: [{
      name: "animals",
      label: "Animals",
      state: "workspace",
      reviewable: false,
      members: [{
        name: "animals/broken.md",
        label: "Broken",
        state: "error",
        meta: "this deck cannot be read; run alix doctor",
        selectable: true,
        reviewable: false,
        reviewable_recognize: false,
        reviewable_recall: false,
      }],
    }],
  });

  await run.picker.load();
  const homeClaim = findClass(run.stage, "box-ready").textContent;
  findClass(run.stage, "box").listeners.get("click")();
  const deckClaim = findClass(run.stage, "pill-new").textContent;
  findClass(run.stage, "deck-row").listeners.get("click")();
  const launchClaim = findClass(run.stage, "soft").textContent;
  const depthButtons = findClass(run.stage, "depth-btn");

  assert.deepEqual(
    [homeClaim, deckClaim, launchClaim, depthButtons],
    [
      "needs a grown-up 🔧",
      "needs a grown-up 🔧",
      "This one needs a grown-up's help before practising. 🔧",
      null,
    ],
    "an unreadable deck document must not look complete, new, or launchable",
  );
});

test("an open box and deck follow a new listing by name, and a box that is gone returns home", async () => {
  const deck = { name: "animals/facts.md", label: "Facts", reviewable_recognize: true, reviewable_recall: true };
  const box = (icon, members = [deck]) => ({ name: "animals", label: "Animals", icon, reviewable: true, members });
  const run = pickerHarness({ workspaces: [box("/img/old")] });
  await run.picker.load();
  findClass(run.stage, "box").listeners.get("click")();

  run.listing.catalog = { workspaces: [box("/img/new")] };
  await run.picker.load();
  assert.equal(findClass(run.stage, "hero-icon").src, "/img/new", "the open box shows the new listing's icon");

  findClass(run.stage, "deck-row").listeners.get("click")();
  run.listing.catalog = { workspaces: [box("/img/newer")] };
  await run.picker.load();
  assert.equal(findClass(run.stage, "launch-icon").src, "/img/newer", "the launch screen shows the new listing's icon");

  run.listing.catalog = { workspaces: [box("/img/newer", [])] };
  await run.picker.load();
  assert.equal(findClass(run.stage, "launch"), null, "a deck that is gone returns to its box");
  assert.notEqual(findClass(run.stage, "box-detail"), null, "the box stays open");

  run.listing.catalog = { workspaces: [{ ...box("/img/x"), name: "plants", label: "Plants" }] };
  await run.picker.load();
  assert.equal(run.picker.isHome(), true, "a box that is gone returns home");
  assert.notEqual(findClass(run.stage, "box-grid"), null, "home lists the remaining boxes");
});

test("a name shared by two rows of a new listing opens neither: a box returns home, a deck returns to its box", async () => {
  const deck = { name: "animals/facts.md", label: "Facts", reviewable_recognize: true, reviewable_recall: true };
  const box = (label, members = [deck]) => ({ name: "animals", label, reviewable: true, members });
  const run = pickerHarness({ workspaces: [box("Animals")] });
  await run.picker.load();
  findClass(run.stage, "box").listeners.get("click")();
  findClass(run.stage, "deck-row").listeners.get("click")();

  run.listing.catalog = { workspaces: [box("Animals", [deck, { ...deck, label: "Other facts" }])] };
  await run.picker.load();
  assert.equal(findClass(run.stage, "launch"), null, "two decks named alike: the launch screen closes");
  assert.notEqual(findClass(run.stage, "box-detail"), null, "the box stays open");

  run.listing.catalog = { workspaces: [box("Animals"), box("Other animals")] };
  await run.picker.load();
  assert.equal(run.picker.isHome(), true, "two boxes named alike: the page returns home");
});
