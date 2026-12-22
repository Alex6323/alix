import assert from "node:assert/strict";
import test from "node:test";

import * as adult from "../../web/alix/review/api.js";
import * as kids from "../../web/alix-kids/kids/api.js";

const CLIENTS = [
  ["adult", adult, { capture: adult.capturePairingToken, client: adult.createApiClient, get: (c, path) => c.get(path) }],
  ["kids", kids, { capture: kids.captureKidsPairingToken, client: kids.createKidsApiClient, get: (c, path) => c.request(path) }],
];

function storage(initial = {}) {
  const values = new Map(Object.entries(initial));
  return {
    values,
    getItem: (key) => values.get(key) ?? null,
    removeItem: (key) => values.delete(key),
    setItem: (key, value) => values.set(key, value),
  };
}

function denied() {
  throw new Error("SecurityError: storage is disabled");
}

function pictureError(src, tagName = "IMG", shown = [src]) {
  return { target: { tagName, src, ownerDocument: { images: shown.map((s) => ({ src: s })) } } };
}

test("both clients carry one shape of every shared helper", () => {
  for (const name of ["createPictureRecovery", "createTokenStore"]) {
    assert.equal(String(adult[name]), String(kids[name]), `${name} differs between the clients`);
  }
});

for (const [client, module, api] of CLIENTS) {
  test(`${client}: the pairing link's token is kept in local storage and stripped from the address`, () => {
    const local = storage();
    let replaced = null;
    api.capture({
      location: { search: "?token=abc&x=1", href: "http://127.0.0.1:7777/?token=abc&x=1" },
      history: { replaceState: (_state, _title, url) => { replaced = String(url); } },
      tokens: module.createTokenStore(() => local),
    });
    assert.deepEqual([...local.values], [["alix.token", "abc"]], "local storage holds the token");
    assert.equal(replaced, "http://127.0.0.1:7777/?x=1", "the address keeps everything but the token");
  });

  test(`${client}: a stored token goes out as a bearer header on /api only`, async () => {
    const seen = [];
    const c = api.client({
      fetchImpl: async (path, options = {}) => {
        seen.push([path, (options.headers || {}).Authorization ?? null]);
        return { ok: true, status: 200, json: async () => ({}) };
      },
      tokens: module.createTokenStore(() => storage({ "alix.token": "abc" })),
      onUnauthorized: () => {},
      revision: () => null,
    });
    await api.get(c, "/api/decks");
    await api.get(c, "/health");
    assert.deepEqual(seen, [["/api/decks", "Bearer abc"], ["/health", null]]);
  });

  test(`${client}: storage that throws keeps the token for the tab`, () => {
    for (const [label, broken] of [
      ["storage that cannot be reached", denied],
      ["storage that refuses writes", () => ({ getItem: () => null, setItem: denied, removeItem: denied })],
    ]) {
      const tokens = module.createTokenStore(broken);
      assert.equal(tokens.get(), null, `${label}: nothing before a token arrives`);
      tokens.set("abc");
      assert.equal(tokens.get(), "abc", `${label}: the tab keeps the token`);
      tokens.clear();
      assert.equal(tokens.get(), null, `${label}: a refused token is gone`);
    }
  });

  test(`${client}: a picture error re-reads only for an address the server no longer knows`, async () => {
    for (const [label, answer, expected] of [
      ["an unknown key (410)", async () => 410, 1],
      ["a current key whose file is missing (404)", async () => 404, 0],
      ["a picture that loads on a second try (200)", async () => 200, 0],
      ["a network failure", async () => { throw new TypeError("Failed to fetch"); }, 0],
    ]) {
      const asked = [];
      let rereads = 0;
      const recover = module.createPictureRecovery({
        probe: (address) => { asked.push(address); return answer(); },
        refetch: () => rereads++,
      });
      await recover(pictureError("http://127.0.0.1:7777/img/0123456789abcdef?v=1"));
      assert.deepEqual(asked, ["/img/0123456789abcdef"], `${label}: the address is asked once, without its query`);
      assert.equal(rereads, expected, `${label}: re-reads`);
    }
  });

  test(`${client}: each failed address is asked once, so a re-read cannot loop`, async () => {
    const asked = [];
    let rereads = 0;
    const recover = module.createPictureRecovery({
      probe: async (address) => { asked.push(address); return 410; },
      refetch: () => rereads++,
    });

    await recover(pictureError("http://127.0.0.1:7777/img/0123456789abcdef"));
    await recover(pictureError("http://127.0.0.1:7777/img/0123456789abcdef"));
    assert.deepEqual([asked.length, rereads], [1, 1], "the same address twice: one question, one re-read");
    await recover(pictureError("http://127.0.0.1:7777/img/fedcba9876543210"));
    assert.deepEqual([asked.length, rereads], [2, 2], "a new stale address after a second restart: one more");
  });

  test(`${client}: an address whose question failed on the network is asked again on its next error`, async () => {
    let fail = true;
    let rereads = 0;
    const recover = module.createPictureRecovery({
      probe: async () => { if (fail) throw new TypeError("Failed to fetch"); return 410; },
      refetch: () => rereads++,
    });

    await recover(pictureError("http://127.0.0.1:7777/img/0123456789abcdef"));
    assert.equal(rereads, 0, "no re-read while the server is unreachable");
    fail = false;
    await recover(pictureError("http://127.0.0.1:7777/img/0123456789abcdef"));
    assert.equal(rereads, 1, "the next error asks again");
  });

  test(`${client}: a 410 re-reads only while a picture with that address is still shown`, async () => {
    const stale = "http://127.0.0.1:7777/img/0123456789abcdef";
    for (const [label, shown, expected] of [
      ["the failed picture still shown", [stale], 1],
      ["another copy of it shown, the failed one replaced", ["http://127.0.0.1:7777/img/0123456789abcdef?v=2"], 1],
      ["the screen moved on", ["http://127.0.0.1:7777/img/fedcba9876543210"], 0],
      ["no picture left", [], 0],
    ]) {
      let rereads = 0;
      const recover = module.createPictureRecovery({ probe: async () => 410, refetch: () => rereads++ });
      await recover(pictureError(stale, "IMG", shown));
      assert.equal(rereads, expected, `${label}: re-reads`);
    }
  });

  test(`${client}: an address that was no longer shown is asked again when it fails again`, async () => {
    const stale = "http://127.0.0.1:7777/img/0123456789abcdef";
    const asked = [];
    let rereads = 0;
    const recover = module.createPictureRecovery({
      probe: async (address) => { asked.push(address); return 410; },
      refetch: () => rereads++,
    });
    await recover(pictureError(stale, "IMG", []));
    await recover(pictureError(stale));
    assert.deepEqual([asked.length, rereads], [2, 1], "asked twice, re-read once it is shown");
  });

  test(`${client}: an error that is not an /img picture asks nothing`, async () => {
    const asked = [];
    const recover = module.createPictureRecovery({
      probe: async (address) => { asked.push(address); return 410; },
      refetch: () => {},
    });

    for (const event of [
      pictureError("data:image/png;base64,AAAA"),
      pictureError("http://127.0.0.1:7777/fonts/x.woff2"),
      pictureError("http://127.0.0.1:7777/img/0123456789abcdef", "SCRIPT"),
      {},
    ]) {
      await recover(event);
    }
    assert.deepEqual(asked, []);
  });

  test(`${client}: a 401 for an older token keeps the token stored while the request was in flight`, async () => {
    const local = storage({ "alix.token": "old" });
    let answer;
    let prompts = 0;
    const c = api.client({
      fetchImpl: () => new Promise((resolve) => { answer = resolve; }),
      tokens: module.createTokenStore(() => local),
      onUnauthorized: () => prompts++,
      revision: () => null,
    });
    const pending = api.get(c, "/api/keys").catch(() => {});
    local.setItem("alix.token", "new");
    answer({ ok: false, status: 401, json: async () => ({}) });
    await pending;
    assert.equal(local.getItem("alix.token"), "new", "the token stored while the request was in flight");
    assert.equal(prompts, 1, "the refusal still shows the pairing prompt");
  });

  test(`${client}: a 401 for a request sent without a token clears nothing`, async () => {
    const local = storage();
    let answer;
    const c = api.client({
      fetchImpl: () => new Promise((resolve) => { answer = resolve; }),
      tokens: module.createTokenStore(() => local),
      onUnauthorized: () => {},
      revision: () => null,
    });
    const pending = api.get(c, "/api/state").catch(() => {});
    local.setItem("alix.token", "entered");
    answer({ ok: false, status: 401, json: async () => ({}) });
    await pending;
    assert.equal(local.getItem("alix.token"), "entered", "the token entered while the tokenless request was in flight");
  });
}
