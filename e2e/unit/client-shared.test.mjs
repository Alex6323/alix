import assert from "node:assert/strict";
import test from "node:test";

import * as adult from "../../web/alix/review/api.js";
import * as kids from "../../web/alix-kids/kids/api.js";

const CLIENTS = [
  ["adult", adult],
  ["kids", kids],
];

function pictureError(src, tagName = "IMG") {
  return { target: { tagName, src } };
}

test("both clients carry one shape of every shared helper", () => {
  for (const name of ["createPictureRecovery"]) {
    assert.equal(String(adult[name]), String(kids[name]), `${name} differs between the clients`);
  }
});

for (const [client, module] of CLIENTS) {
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
