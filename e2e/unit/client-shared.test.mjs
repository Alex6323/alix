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

function pictureError(src, tagName = "IMG") {
  return { target: { tagName, src } };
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

  test(`${client}: a picture error refetches the deck data once per page load`, () => {
    let refetches = 0;
    const recover = module.createPictureRecovery({ refetch: () => refetches++ });

    recover(pictureError("http://127.0.0.1:7777/img/0123456789abcdef"));
    assert.equal(refetches, 1, "the first stale picture refetches");
    recover(pictureError("http://127.0.0.1:7777/img/fedcba9876543210"));
    assert.equal(refetches, 1, "a second picture error in the same page load does not");
  });

  test(`${client}: an error that is not an /img picture neither refetches nor spends the one refetch`, () => {
    let refetches = 0;
    const recover = module.createPictureRecovery({ refetch: () => refetches++ });

    for (const [label, event] of [
      ["a data address", pictureError("data:image/png;base64,AAAA")],
      ["another path", pictureError("http://127.0.0.1:7777/fonts/x.woff2")],
      ["a script element", pictureError("http://127.0.0.1:7777/img/0123456789abcdef", "SCRIPT")],
      ["an event with no target", {}],
    ]) {
      recover(event);
      assert.equal(refetches, 0, `${label}: no refetch`);
    }
    recover(pictureError("http://127.0.0.1:7777/img/0123456789abcdef"));
    assert.equal(refetches, 1, "the next stale picture still refetches");
  });
}
