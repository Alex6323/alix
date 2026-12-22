export class ApiError extends Error {
  constructor(path, status, body) {
    super(`request to ${path} failed with status ${status}`);
    this.name = "ApiError";
    this.path = path;
    this.status = status;
    this.body = body;
  }
}

export function createPictureRecovery({ refetch }) {
  let used = false;
  return function recoverPicture(event) {
    const target = event && event.target;
    if (used || !target || target.tagName !== "IMG") return;
    let path;
    try { path = new URL(target.src).pathname; } catch (_) { return; }
    if (!path.startsWith("/img/")) return;
    used = true;
    refetch();
  };
}

export function createTokenStore(storage) {
  let held = null;
  return {
    get() {
      if (held !== null) return held;
      try { return storage().getItem("alix.token"); } catch (_) { return null; }
    },
    set(token) {
      try {
        storage().setItem("alix.token", token);
        held = null;
      } catch (_) {
        held = token;
      }
    },
    clear() {
      held = null;
      try { storage().removeItem("alix.token"); } catch (_) {}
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

  function authenticated(path, options = {}) {
    const token = tokens.get();
    if (!token || !String(path).startsWith("/api")) return options;
    return {
      ...options,
      headers: { ...(options.headers || {}), Authorization: `Bearer ${token}` },
    };
  }

  async function fetchResponse(path, options = {}) {
    const response = await fetchImpl(path, authenticated(path, options));
    if (response.status === 401 && String(path).startsWith("/api")) {
      tokens.clear();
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

  function withToken(path) {
    const token = tokens.get();
    if (!token) return path;
    const separator = path.includes("?") ? "&" : "?";
    return `${path}${separator}token=${encodeURIComponent(token)}`;
  }

  return { fetch: fetchResponse, get, post, postOptions, request, withToken };
}
