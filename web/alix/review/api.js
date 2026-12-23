export class ApiError extends Error {
  constructor(path, status, body) {
    super(`request to ${path} failed with status ${status}`);
    this.name = "ApiError";
    this.path = path;
    this.status = status;
    this.body = body;
  }
}

export function createPictureRecovery({ probe, refetch }) {
  const asked = new Set();
  return function recoverPicture(event) {
    const target = event && event.target;
    if (!target || target.tagName !== "IMG") return;
    let address;
    try { address = new URL(target.src).pathname; } catch (_) { return; }
    if (!address.startsWith("/img/") || asked.has(address)) return;
    asked.add(address);
    const forget = () => { asked.delete(address); };
    return probe(address).then(
      (status) => {
        if (status === 410 && shows(target.ownerDocument, address)) refetch();
        else forget();
      },
      forget,
    );
  };

  function shows(doc, address) {
    return Array.from(doc.images, (img) => img.src).some((src) => {
      try { return new URL(src).pathname === address; } catch (_) { return false; }
    });
  }
}

export function inertAround(prompt) {
  const body = prompt.ownerDocument.body;
  for (let node = prompt; node !== body && node.parentElement; node = node.parentElement) {
    for (const sibling of node.parentElement.children) {
      if (sibling !== node) sibling.inert = true;
    }
  }
}

export function pairingToken(value) {
  const token = String(value ?? "").trim();
  return /^[0-9a-f]{32}$/.test(token) ? token : null;
}

export function createTokenStore(storage) {
  let held = null;
  return {
    get() {
      if (held !== null) return held;
      let stored;
      try { stored = storage().getItem("alix.token"); } catch (_) { return null; }
      if (stored === null || pairingToken(stored) === stored) return stored;
      this.clear();
      return null;
    },
    set(value) {
      const token = pairingToken(value);
      if (!token) return false;
      try {
        storage().setItem("alix.token", token);
        held = null;
      } catch (_) {
        held = token;
      }
      return true;
    },
    clear() {
      held = null;
      try { storage().removeItem("alix.token"); } catch (_) {}
    },
    clearIfStill(sent) {
      if (sent && this.get() === sent) this.clear();
    },
  };
}

export function capturePairingToken({ location, history, tokens }) {
  const token = new URLSearchParams(location.search).get("token");
  if (!token) return;
  tokens.set(token);
  const url = new URL(location.href);
  url.searchParams.delete("token");
  history.replaceState(null, "", url);
}

export function createApiClient({ fetchImpl, tokens, onUnauthorized, revision }) {
  let unauthorizedShown = false;

  function authenticated(token, options = {}) {
    if (!token) return options;
    return {
      ...options,
      headers: { ...(options.headers || {}), Authorization: `Bearer ${token}` },
    };
  }

  async function fetchResponse(path, options = {}) {
    const sent = String(path).startsWith("/api") ? tokens.get() : null;
    const response = await fetchImpl(path, authenticated(sent, options));
    if (response.status === 401 && String(path).startsWith("/api")) {
      tokens.clearIfStill(sent);
      if (!unauthorizedShown) {
        unauthorizedShown = true;
        onUnauthorized();
      }
    }
    if (!response.ok) {
      let body;
      try { body = await response.json(); } catch { body = undefined; }
      throw new ApiError(path, response.status, body);
    }
    return response;
  }

  async function request(path, options, validate) {
    const response = await fetchResponse(path, options);
    let value;
    try {
      value = await response.json();
    } catch (error) {
      throw new Error(`invalid JSON from ${path}`, { cause: error });
    }
    if (validate && !validate(value)) throw new Error(`invalid response from ${path}`);
    return value;
  }

  function get(path, validate) {
    return request(path, undefined, validate);
  }

  function post(path, body, validate) {
    return request(path, postOptions(body), validate);
  }

  function postOptions(body) {
    const headers = { "Content-Type": "application/json" };
    const currentRevision = revision();
    if (Number.isSafeInteger(currentRevision)) {
      headers["X-Alix-Study-Revision"] = String(currentRevision);
    }
    return { method: "POST", headers, body: JSON.stringify(body) };
  }

  return { fetch: fetchResponse, get, post, postOptions, request };
}
