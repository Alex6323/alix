export class KidsApiError extends Error {
  constructor(method, path, status) {
    super(`${method} ${path} → ${status}`);
    this.name = "KidsApiError";
    this.status = status;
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

export function captureKidsPairingToken({ location, history, tokens }) {
  const token = new URLSearchParams(location.search).get("token");
  if (!token) return;
  tokens.set(token);
  const url = new URL(location.href);
  url.searchParams.delete("token");
  history.replaceState(null, "", url);
}

export function createKidsApiClient({ fetchImpl, tokens, onUnauthorized, revision }) {
  let unauthorizedShown = false;

  function authenticated(token, options = {}) {
    if (!token) return options;
    return {
      ...options,
      headers: { ...(options.headers || {}), Authorization: `Bearer ${token}` },
    };
  }

  async function request(path, options) {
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
      throw new KidsApiError((options && options.method) || "GET", path, response.status);
    }
    return response.json();
  }

  function postOptions(body) {
    const headers = { "Content-Type": "application/json" };
    const currentRevision = revision();
    if (Number.isSafeInteger(currentRevision)) {
      headers["X-Alix-Study-Revision"] = String(currentRevision);
    }
    return { method: "POST", headers, body: JSON.stringify(body) };
  }

  return { request, postOptions };
}

export function createKidsErrorReporter({ console, timers, ui }) {
  let timer = null;

  function dismiss() {
    if (timer !== null) timers.clearTimeout(timer);
    timer = null;
    ui.oops.hidden = true;
  }

  function show(detail) {
    if (detail) console.error("alix kids:", detail);
    ui.oops.textContent = "Oops, that didn't work. Try again? 🌱";
    ui.oops.hidden = false;
    if (timer !== null) timers.clearTimeout(timer);
    timer = timers.setTimeout(dismiss, 6000);
  }

  function handleUnhandledRejection(event) {
    if (event.reason && event.reason.status === 401) return;
    show(event.reason);
  }

  function handleError(event) {
    show(event.error || event.message);
  }

  return { dismiss, handleError, handleUnhandledRejection, show };
}
