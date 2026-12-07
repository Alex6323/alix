# 0068: An API request with a foreign Origin is refused

- Status: Accepted
- Recorded: 2026-12-07
- Retrospective: No
- Evidence: fn is_same_origin in src/serve/respond.rs
- Evidence: fn law_every_api_route_refuses_a_foreign_origin_and_changes_nothing in tests/api.rs
- Evidence: fn a_cross_site_simple_request_is_refused_and_changes_nothing in tests/api.rs
- Evidence: fn a_request_from_the_servers_own_origin_or_with_no_origin_is_served in tests/api.rs

## Context

A server started without `--lan` and without a token binds to loopback and
authorizes every request. The API reads a JSON body whatever content type
the request declares. A browser sends a POST with a `text/plain` or
`application/x-www-form-urlencoded` body to any address without asking first
(no preflight), and attaches an `Origin` header naming the page that sent it.
So a page on any site, open in the same browser as the learner's alix, could
post to `http://127.0.0.1:<port>/api/...`.

This was reproduced against the real server over a socket, sending the
headers a browser sends: `POST /api/select` opened a session and
`POST /api/library/remove` deleted a deck file, both answered 200. The
sending page cannot read the answers, but the change is made. Routes that
require the `X-Alix-Study-Revision` header were not reachable this way,
because a custom header forces a preflight the server never grants. The
reproduction did not use a real browser.

## Decision

1. Every request whose path starts with `/api/` is checked before
   authorization and routing. A request that carries an `Origin` header is
   served only when that header is `http://` or `https://` followed by
   exactly the request's `Host` header value, compared without regard to
   ASCII case. Anything else, `Origin: null` and a request with an `Origin`
   but no `Host` included, is refused.
2. A request without an `Origin` header passes this check. Clients that are
   not browsers (the phone app, curl, scripts) send none, and a browser
   omits it on a same-origin GET.
3. The refusal is status 403 with the body `{"error":"foreign origin"}`
   (`RefusalDto`). It applies whether or not a token is configured.
4. The scheme is not compared. A TLS-terminating proxy that forwards the
   `Host` header serves the page as `https://<host>`, and that page's
   requests must pass.
5. The server sends no CORS response headers and answers no preflight, as
   before. No other site is given a way to call the API from a browser.

## Consequences

- A cross-site form post or `fetch` from another site's page cannot change
  state on a default server.
- The served web apps are unaffected: they call the API with relative URLs,
  so the browser sends either no `Origin` or the page's own.
- A reverse proxy must forward the browser's `Host` header. One that
  rewrites `Host` to the upstream address makes every POST from the served
  page fail with 403.
- A future browser client served from another origin (a hosted page, a
  browser extension, an embedded web view with its own scheme) is refused.
  Admitting one means replacing this record, not adding a CORS header.
- Any future client must either be a non-browser client or be served by the
  server it calls.

## Alternatives considered

### Require `Content-Type: application/json`

A cross-site page cannot send that type without a preflight, so the check
would also stop the simple-request path. It leaves GET untouched and
refuses non-browser callers that send another content type or none (curl's
default is `application/x-www-form-urlencoded`). The Origin check names the
actual difference between the served page and a foreign one.

### Mint a token on loopback too

A token on every launch closes this path and DNS rebinding together, since a
foreign page holds no token. It changes the default launch for every user
(the page must bootstrap a token from its URL) and was not chosen here. It
remains the strongest option for the open item below.

### Compare the scheme as well

Stricter, and it refuses the page a TLS proxy serves. No attacker controls
a page at the same host and port under the other scheme, so the comparison
buys nothing.

## Compatibility

`docs/API.md` gains the 403 and `RefusalDto`. No persisted data changes. A
deployment behind a proxy that rewrites `Host` breaks until the proxy
forwards it.

## Security

Closes cross-site state changes by simple requests against the tokenless
default server, and refuses foreign-origin reads on servers of every mode.

Not closed: DNS rebinding. A hostile domain that re-resolves to `127.0.0.1`
makes the browser send `Host` and `Origin` that agree with each other, so
this check passes, and a tokenless server then answers that page as its own:
it can read every API response and delete decks. Refusing it needs a rule on
which `Host` names a tokenless server answers to. That rule is undecided,
because an Android emulator reaches a loopback server as `10.0.2.2` and a
hosts-file alias or a proxy can name it anything. A server with a token is
not exposed this way: the rebound page holds no token.

Also not covered: the page shell and `/img/<key>` sit outside `/api/` and
are not checked; a client that is not a browser can forge any header.

## Verification

`law_every_api_route_refuses_a_foreign_origin_and_changes_nothing` takes
every GET and POST `/api/` route from the dispatch source, sends each one
four foreign origins, and requires the 403 body, an unchanged session, and a
byte-identical served folder.
`a_cross_site_simple_request_is_refused_and_changes_nothing` is the original
reproduction. `a_request_from_the_servers_own_origin_or_with_no_origin_is_served`
pins the passing side, and
`an_origin_is_the_servers_own_only_when_its_authority_equals_the_host`
(`src/serve/tests.rs`) tables the comparison.

## Reversal

A legitimate browser client on another origin, or evidence that proxies in
use cannot forward `Host`, would justify replacing the comparison with an
explicit list of allowed origins in the profile configuration.
