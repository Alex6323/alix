import assert from "node:assert/strict";
import test from "node:test";

import { ApiError, createApiClient, createTokenStore } from "../../web/alix/review/api.js";
import { validatorFor } from "../../web/alix/review/contracts.js";

function storage(initial = {}) {
  const values = new Map(Object.entries(initial));
  return {
    getItem: (key) => values.get(key) ?? null,
    removeItem: (key) => values.delete(key),
    setItem: (key, value) => values.set(key, value),
  };
}

function response(status, body, onJson = () => {}) {
  return {
    ok: status >= 200 && status < 300,
    status,
    json: async () => {
      onJson();
      return body;
    },
  };
}

test("api errors retain a structured response body for recovery UI", async () => {
  let decodes = 0;
  const client = createApiClient({
    fetchImpl: async () => response(503, { phase: "error" }, () => decodes++),
    tokens: createTokenStore(() => storage()),
    onUnauthorized: () => {},
    revision: () => null,
  });

  await assert.rejects(client.get("/api/state"), (error) => {
    assert.ok(error instanceof ApiError);
    assert.equal(error.status, 503);
    assert.deepEqual(error.body, { phase: "error" });
    return true;
  });
  assert.equal(decodes, 1);
});

test("api rejects a response that fails its route validator", async () => {
  const client = createApiClient({
    fetchImpl: async () => response(200, { kind: "surprise" }),
    tokens: createTokenStore(() => storage()),
    onUnauthorized: () => {},
    revision: () => null,
  });

  await assert.rejects(
    client.get("/api/state", (value) => value.kind === "review"),
    /invalid response from \/api\/state/,
  );
});

test("api attaches the current study revision to mutations", async () => {
  let request;
  const client = createApiClient({
    fetchImpl: async (path, options) => {
      request = { path, options };
      return response(200, { kind: "review" });
    },
    tokens: createTokenStore(() => storage()),
    onUnauthorized: () => {},
    revision: () => 41,
  });

  await client.post("/api/grade", { grade: "passed" });
  assert.equal(request.path, "/api/grade");
  assert.equal(request.options.headers["X-Alix-Study-Revision"], "41");
  assert.equal(request.options.headers["Content-Type"], "application/json");
  assert.equal(request.options.body, '{"grade":"passed"}');
});

test("api clears a rejected pairing token once", async () => {
  let unauthorized = 0;
  let calls = 0;
  const saved = storage({ "alix.token": "00112233445566778899aabbccddeeff" });
  const client = createApiClient({
    fetchImpl: async () => {
      calls++;
      return response(401, {});
    },
    tokens: createTokenStore(() => saved),
    onUnauthorized: () => unauthorized++,
    revision: () => null,
  });

  await assert.rejects(client.get("/api/state"), ApiError);
  await assert.rejects(client.get("/api/state"), ApiError);
  assert.equal(calls, 2);
  assert.equal(saved.getItem("alix.token"), null);
  assert.equal(unauthorized, 1);
});

test("every walk route validates the shape it returns", () => {
  const walk = { kind: "walk", phase: "front" };
  const picker = { kind: "review", phase: "select" };
  for (const route of ["/api/walk", "/api/walk/reveal", "/api/walk/grade", "/api/walk/restart"]) {
    const validate = validatorFor(route);
    assert.equal(validate(walk), true, `${route} accepts a WalkDto`);
    assert.equal(validate(picker), false, `${route} rejects a StateDto`);
    assert.equal(validate({ kind: "walk", phase: "review" }), false, `${route} rejects an unknown walk phase`);
  }
  assert.equal(validatorFor("/api/walk/leave")(picker), true, "leave returns the picker StateDto");
});

test("the state read accepts a browse payload and the mutations do not", () => {
  const browse = { phase: "browse", label: "pictures", cards: [] };
  assert.equal(validatorFor("/api/state")(browse), true, "/api/state accepts a BrowseDto");
  assert.equal(validatorFor("/api/state")({ phase: "browse", label: "x" }), false, "/api/state rejects a browse without cards");
  assert.equal(validatorFor("/api/state")({ kind: "review", phase: "select" }), true, "/api/state still accepts a StateDto");
  assert.equal(validatorFor("/api/grade")(browse), false, "/api/grade rejects a BrowseDto");
});
