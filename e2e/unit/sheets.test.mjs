import assert from "node:assert/strict";
import test from "node:test";

import { label } from "../../web/alix/review/dom.js";
import { createSheets } from "../../web/alix/review/sheets.js";

function downloadRig(replies = {}) {
  const rig = {
    fetched: [],
    links: [],
    blobs: [],
    revoked: [],
    scheduled: [],
    notices: [],
  };
  rig.fetchApi = async (path) => {
    rig.fetched.push(path);
    const reply = replies[path] ?? { status: 200, name: "file.zip" };
    if (reply.status !== 200) throw Object.assign(new Error("failed"), { status: reply.status });
    return {
      blob: async () => ({ path }),
      headers: {
        get: (name) => (name === "Content-Disposition" ? `attachment; filename="${reply.name}"` : null),
      },
    };
  };
  rig.urls = {
    createObjectURL: (blob) => {
      rig.blobs.push(blob);
      return `blob:${rig.blobs.length}`;
    },
    revokeObjectURL: (address) => rig.revoked.push(address),
  };
  rig.createElement = (tag) => {
    const link = { tag, clicks: 0, removed: false, click() { this.clicks++; }, remove() { this.removed = true; } };
    rig.links.push(link);
    return link;
  };
  rig.body = { appendChild: (node) => node };
  rig.timers = { setInterval: () => 1, clearInterval: () => {}, setTimeout: (run) => rig.scheduled.push(run) };
  rig.notice = (message) => rig.notices.push(message);
  return rig;
}

function harness(pickerKeys = {}, rig = downloadRig()) {
  const calls = [];
  const reportLink = {
    listeners: {},
    addEventListener(type, handler) { this.listeners[type] = handler; },
    async fire(type) { return this.listeners[type]?.({ target: this, preventDefault() {} }); },
  };
  const sheet = {
    hidden: true,
    dataset: {},
    addEventListener: () => {},
  };
  const panel = {
    innerHTML: "",
    querySelector: (selector) => selector === "#bugReport" ? reportLink : null,
  };
  const nodes = { sheet, sheetPanel: panel };
  const sheets = createSheets({
    api: async (path, options) => {
      calls.push({ path, options });
      return {};
    },
    fetchApi: rig.fetchApi,
    post: (body) => ({ method: "POST", body }),
    focusedRowName: () => null,
    pickerKeys: () => pickerKeys,
    notice: rig.notice,
    refreshPicker: () => {},
    timers: rig.timers,
    ui: {
      document: {
        addEventListener: () => {},
        getElementById: (id) => nodes[id],
        createElement: rig.createElement,
        body: rig.body,
      },
      FileReader: class {},
      label,
      Option: class {},
      URL: rig.urls,
    },
  });
  return { calls, panel, reportLink, rig, sheet, sheets };
}

function removalHarness(responses) {
  const calls = [];
  const notices = [];
  const listeners = (initial = {}) => ({
    ...initial,
    isConnected: true,
    textContent: "",
    addEventListener(type, handler) { this.listeners[type] = handler; },
    async fire(type) { return this.listeners[type]?.({ target: this }); },
    focus() { this.focused = true; },
    listeners: {},
  });
  const sheet = listeners({ hidden: true, dataset: {} });
  const nodes = { sheet };
  const panel = {
    querySelector: () => null,
    get innerHTML() { return this.html || ""; },
    set innerHTML(value) {
      this.html = value;
      if (!value.includes("removeLoading")) return;
      Object.assign(nodes, {
        removeLoading: listeners(),
        removePreviewRetry: listeners({ hidden: true }),
        removeDetails: listeners({ hidden: true }),
        removeTarget: listeners(),
        removeKind: listeners(),
        removeStakes: listeners(),
        removeArtifacts: listeners(),
        removeDependents: listeners(),
        removeConfirm: listeners({ value: "" }),
        removeGo: listeners({ disabled: true }),
        removeStatus: listeners(),
      });
    },
  };
  nodes.sheetPanel = panel;
  let refreshes = 0;
  const sheets = createSheets({
    api: async (path, options) => {
      calls.push({ path, options });
      const response = responses.shift();
      if (response instanceof Error) throw response;
      return response;
    },
    fetchApi: async () => {},
    post: (body) => ({ method: "POST", body }),
    focusedRowName: () => "animals",
    notice: (message) => notices.push(message),
    refreshPicker: () => { refreshes++; },
    timers: { setInterval: () => 1, clearInterval: () => {} },
    ui: {
      document: {
        addEventListener: () => {},
        getElementById: (id) => nodes[id],
      },
      FileReader: class {},
      Option: class {},
    },
  });
  return { calls, nodes, notices, panel, refreshes: () => refreshes, sheet, sheets };
}

test("sheets own visibility and cancel live work when closed", () => {
  const run = harness();

  run.sheets.openShortcuts();

  assert.equal(run.sheets.isOpen(), true);
  assert.equal(run.sheet.hidden, false);
  assert.match(run.panel.innerHTML, /Picker shortcuts/);

  run.sheet.dataset.shareLive = "1";
  run.sheets.close();

  assert.equal(run.sheets.isOpen(), false);
  assert.equal(run.sheet.hidden, true);
  assert.equal(run.panel.innerHTML, "");
  assert.deepEqual(run.calls, [{
    path: "/api/share/close",
    options: { method: "POST", body: {} },
  }]);
});

function shareHarness(row, rig = downloadRig()) {
  const calls = [];
  const listeners = (initial = {}) => ({
    ...initial,
    isConnected: true,
    textContent: "",
    addEventListener(type, handler) { this.listeners[type] = handler; },
    async fire(type) { return this.listeners[type]?.({ target: this, preventDefault() {} }); },
    listeners: {},
  });
  const sheet = listeners({ hidden: true, dataset: {} });
  const nodes = { sheet };
  const panel = {
    querySelector: (selector) => selector === "b" ? nodes.subject : null,
    get innerHTML() { return this.html || ""; },
    set innerHTML(value) {
      this.html = value;
      if (!value.includes("shareGo")) return;
      Object.assign(nodes, {
        subject: listeners(),
        shareGo: listeners(),
        shareZip: listeners(),
        shareSources: listeners({ checked: false }),
        jobLine: listeners(),
      });
    },
  };
  nodes.sheetPanel = panel;
  const sheets = createSheets({
    api: async (path, options) => {
      calls.push({ path, options });
      return {};
    },
    fetchApi: rig.fetchApi,
    post: (body) => ({ method: "POST", body }),
    focusedRowName: () => row,
    pickerKeys: () => ({}),
    notice: rig.notice,
    refreshPicker: () => {},
    timers: rig.timers,
    ui: {
      document: {
        addEventListener: () => {},
        getElementById: (id) => nodes[id],
        createElement: rig.createElement,
        body: rig.body,
      },
      FileReader: class {},
      label,
      Option: class {},
      URL: rig.urls,
    },
  });
  return { calls, nodes, panel, rig, sheets };
}

test("share leaves exam sources home unless the folded option is ticked", async () => {
  const run = shareHarness("animals");

  run.sheets.openShare();

  assert.match(run.panel.innerHTML, /<details class="sheet-more"><summary>More<\/summary>/);
  assert.equal(run.nodes.subject.textContent, "animals");
  await run.nodes.shareZip.fire("click");
  run.nodes.shareSources.checked = true;
  await run.nodes.shareZip.fire("click");
  assert.deepEqual(run.rig.fetched, [
    "/api/share/zip?deck=animals",
    "/api/share/zip?deck=animals&with_sources=1",
  ]);

  await run.nodes.shareGo.fire("click");
  assert.deepEqual(run.calls[0], {
    path: "/api/share",
    options: { method: "POST", body: { deck: "animals", with_sources: true } },
  });
});

test("sharing the whole library posts a null deck and sources off by default", async () => {
  const run = shareHarness(null);

  run.sheets.openShare();
  await run.nodes.shareGo.fire("click");

  assert.equal(run.nodes.subject.textContent, "the whole library");
  await run.nodes.shareZip.fire("click");
  assert.deepEqual(run.rig.fetched, ["/api/share/zip"]);
  assert.deepEqual(run.calls[0], {
    path: "/api/share",
    options: { method: "POST", body: { deck: null, with_sources: false } },
  });
});

test("the bug report downloads by fetch under the server's file name and releases its blob", async () => {
  const run = harness({}, downloadRig({ "/api/bug-report": { status: 200, name: "alix-bug-report-0.9.0.zip" } }));

  await run.sheets.openAbout();
  assert.match(run.panel.innerHTML, /<a id="bugReport" href="#">Prepare a bug report<\/a>/);
  await run.reportLink.fire("click");

  assert.deepEqual(run.rig.fetched, ["/api/bug-report"], "fetched through the API client, no token in the address");
  const [link] = run.rig.links;
  assert.equal(link.download, "alix-bug-report-0.9.0.zip", "the Content-Disposition file name");
  assert.equal(link.href, "blob:1");
  assert.equal(link.clicks, 1, "clicked once");
  assert.equal(link.removed, true, "taken out of the page");
  assert.deepEqual(run.rig.revoked, [], "kept until the click has started the download");
  run.rig.scheduled.forEach((later) => later());
  assert.deepEqual(run.rig.revoked, ["blob:1"], "then released");
});

test("a failed download starts nothing and says so", async () => {
  for (const status of [401, 404, 500]) {
    const run = harness({}, downloadRig({ "/api/bug-report": { status } }));
    await run.sheets.openAbout();
    await run.reportLink.fire("click");
    assert.deepEqual(run.rig.links, [], `${status}: no link`);
    assert.deepEqual(run.rig.blobs, [], `${status}: no blob`);
    assert.deepEqual(run.rig.notices, ["download failed: the server log has details"], `${status}: one notice`);
  }
});

test("library removal previews stakes and requires the exact focused name", async () => {
  const run = removalHarness([
    {
      target: "animals",
      kind: "workspace",
      decks: 2,
      cards_with_progress: 7,
      earliest_review_ms: 1_700_000_000_000,
      files: ["decks/one.md", "alix.toml"],
      directories: ["assets"],
      dependents: ["advanced.md"],
    },
    {
      target: "animals",
      kind: "workspace",
      removed: ["decks/one.md", "alix.toml"],
      decks_removed: 2,
      directory_removed: false,
      dependents: ["advanced.md"],
    },
  ]);

  await run.sheets.openLibraryRemoval();

  assert.deepEqual(run.calls[0], {
    path: "/api/library/remove/preview",
    options: { method: "POST", body: { name: "animals" } },
  });
  assert.equal(run.nodes.removeTarget.textContent, "animals");
  assert.match(run.nodes.removeStakes.textContent, /7 cards with progress/);
  assert.match(run.nodes.removeDependents.textContent, /advanced\.md/);
  assert.equal(run.nodes.removeConfirm.focused, true);
  assert.equal(run.nodes.removeGo.disabled, true);

  run.nodes.removeConfirm.value = "animal";
  await run.nodes.removeConfirm.fire("input");
  assert.equal(run.nodes.removeGo.disabled, true);
  run.nodes.removeConfirm.value = "animals";
  await run.nodes.removeConfirm.fire("input");
  assert.equal(run.nodes.removeGo.disabled, false);

  await run.nodes.removeGo.fire("click");

  assert.deepEqual(run.calls[1], {
    path: "/api/library/remove",
    options: { method: "POST", body: { name: "animals" } },
  });
  assert.equal(run.sheet.hidden, true);
  assert.equal(run.refreshes(), 1);
  assert.deepEqual(run.notices, [
    "removed workspace 'animals'; folder kept: it contains files Alix doesn't own",
  ]);
});

test("an in-flight library removal posts only once", async () => {
  let finishRemoval;
  const removal = new Promise((resolve) => { finishRemoval = resolve; });
  const run = removalHarness([
    {
      target: "animals",
      kind: "workspace",
      decks: 2,
      cards_with_progress: 0,
      earliest_review_ms: null,
      files: ["alix.toml"],
      directories: [],
      dependents: [],
    },
    removal,
  ]);
  await run.sheets.openLibraryRemoval();
  run.nodes.removeConfirm.value = "animals";
  await run.nodes.removeConfirm.fire("input");

  const first = run.nodes.removeGo.fire("click");
  await run.nodes.removeGo.fire("click");

  assert.equal(run.nodes.removeGo.disabled, true);
  assert.equal(run.calls.length, 2, "preview plus one removal request");
  finishRemoval({
    target: "animals",
    kind: "workspace",
    removed: ["alix.toml"],
    decks_removed: 2,
    directory_removed: true,
    dependents: [],
  });
  await first;
});

test("partial library removal stays in the sheet and directs recovery", async () => {
  const error = Object.assign(new Error("failed"), {
    status: 500,
    body: {
      error: "removal incomplete",
      completed: ["decks/one.md"],
      failed: ".alix/progress/deck-one.json",
      recovery: "Run alix doctor to inspect and repair the remaining artifacts.",
    },
  });
  const run = removalHarness([
    {
      target: "animals",
      kind: "workspace",
      decks: 2,
      cards_with_progress: 7,
      earliest_review_ms: null,
      files: ["decks/one.md", "alix.toml"],
      directories: [],
      dependents: [],
    },
    error,
  ]);
  await run.sheets.openLibraryRemoval();
  run.nodes.removeConfirm.value = "animals";
  await run.nodes.removeConfirm.fire("input");

  await run.nodes.removeGo.fire("click");

  assert.equal(run.sheet.hidden, false);
  assert.equal(run.nodes.removeGo.disabled, true);
  assert.equal(run.nodes.removeGo.textContent, "Removal stopped");
  assert.match(run.nodes.removeStatus.textContent, /decks\/one\.md/);
  assert.match(run.nodes.removeStatus.textContent, /\.alix\/progress\/deck-one\.json/);
  assert.match(run.nodes.removeStatus.textContent, /alix doctor/);
});

test("a raced active session leaves library removal ready to retry", async () => {
  const run = removalHarness([
    {
      target: "animals",
      kind: "workspace",
      decks: 2,
      cards_with_progress: 0,
      earliest_review_ms: null,
      files: ["alix.toml"],
      directories: [],
      dependents: [],
    },
    Object.assign(new Error("busy"), { status: 409 }),
  ]);
  await run.sheets.openLibraryRemoval();
  run.nodes.removeConfirm.value = "animals";
  await run.nodes.removeConfirm.fire("input");

  await run.nodes.removeGo.fire("click");

  assert.match(run.nodes.removeStatus.textContent, /study session is active/);
  assert.equal(run.nodes.removeGo.textContent, "Try again");
  assert.equal(run.nodes.removeGo.disabled, false);
});

test("the picker shortcuts sheet names the configured keys", () => {
  const key = (k, ctrl = false) => [{ k, ctrl }];
  const run = harness({
    filter: key("f", true),
    depth: key("d"),
    recognize: key("a"),
    recall: key("s"),
    reconstruct: key("<"),
    cram: key("z"),
  });

  run.sheets.openShortcuts();
  const html = run.panel.innerHTML;

  for (const shown of ["ctrl-f", "d", "a", "s", "&lt;", "z"]) {
    assert.ok(html.includes(`<kbd>${shown}</kbd>`), `the sheet shows ${shown}: ${html}`);
  }
  for (const literal of ["/", "v", "1", "2", "3", "c", "m"]) {
    assert.ok(!html.includes(`<kbd>${literal}</kbd>`), `the sheet still hard-codes ${literal}`);
  }
});
