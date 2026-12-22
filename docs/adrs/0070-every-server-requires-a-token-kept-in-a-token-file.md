# 0070: Every server requires a token, kept in a token file

- Status: Proposed
- Recorded: 2026-12-22
- Retrospective: No

## Context

alix runs a local web server for its web page and for a paired Android app.
Every server belongs to a named profile (ADR 0068), each with its own port
and decks folder. Before this decision a server listening only on
127.0.0.1 ran without a token unless one was configured, through the
profile's `[serve] token` key or the `--token` flag; a server opened to the
local network always had one.

DNS rebinding lets a web page reach such a server: the page's domain name is
pointed at 127.0.0.1 after the page loads, and the browser then treats the
alix server as the page's own site. The check that a request's `Origin`
header matches its `Host` does not help, because both carry the attacker's
name. A tokenless test server answered a request carrying a foreign `Host`,
which is the request a rebound page sends.

A host rule (a tokenless server answers only `localhost`, an IP address or
`*.localhost`) was drafted and rejected: it breaks name-based reverse
proxies in front of a tokenless server and keeps two security modes.

## Decision

- Every server requires a token on `/api/*`, on 127.0.0.1 as on the
  network. No flag or setting starts a server without one, and none
  supplies the token: the `--token` flag and the `[serve] token` key are
  removed.
- Each profile keeps its token in its own file, `tokens/<profile>` in
  alix's data directory (`ProjectDirs::data_dir()`; on Linux
  `~/.local/share/alix/tokens/<profile>`), never in a configuration file or
  the decks folder.
- The file is TOML with the single key `token = "<32 lowercase hex
  characters>"` (128 random bits from the operating system) and no version
  key; a later format adds one, and its absence means this format. Unknown
  keys are refused; comments and blank lines are allowed, as in any TOML.
- The first start of a profile creates the file after the listener is
  bound, with `create_new` and, on unix, mode 0600 set at open. If the file
  exists by then it is read. Every later start reads it. The order of a
  start is: bind, then read or create the token file, then print the
  address.
- A token file with other content (empty, not TOML, an unknown key, other
  characters, another length), or on unix with any group or other
  permission bit, stops the start with alix's own error naming the file.
  The error never quotes the file's content. Nothing repairs or replaces
  the file. On Windows no mode is checked.
- Deleting the file and restarting replaces a token; there is no command
  for it. Renaming a profile renames its token file; removing a profile
  deletes it.
- The printed launch address always carries the token
  (`http://<host>:<port>/?token=<t>`), under `--local` the loopback one.
- The API accepts the token only as `Authorization: Bearer <token>`; a
  `?token=` query parameter on `/api` is not read. The web clients keep the
  token in the browser's `localStorage` for the page's origin and download
  files by `fetch` with the header, so no request address after the launch
  link carries it.

## Consequences

- A rebound page cannot call the API: it never sees the token.
- A configuration file no longer carries a secret. A profile file that
  still contains a `token` line fails to load as an unknown key.
- A phone paired with a token from a profile file pairs again once, unless
  its value is copied into the token file by hand or by a one-off script
  outside the repository.
- Two first starts of one profile at the same instant can race on the new
  file: the loser may read it before it is written and fail its start. This
  is a named gap, not handled.
- The connection is plain HTTP: on a shared network the token can be read
  off the wire. Encryption is a separate, undecided matter.

## Alternatives considered

- Host rule for a tokenless server: rejected (see Context).
- A flag for a tokenless server (for development): rejected; it keeps the
  second security mode the decision removes.
- Token in the profile file: rejected; configuration files get shared,
  synced and read by tools, and alix writes them with ordinary file
  permissions.
- Token file inside the decks folder: rejected; that folder is often a
  shared or versioned one.
- A bare line, JSON, or a `version = 1` key for the token file: rejected
  in favour of the TOML form above.
- A reset command: rejected; deleting the file is enough, and replacing a
  token is rare.

## Compatibility

The token file is a new persisted format. The `--token` flag and the
`[serve] token` key are removed with nothing that recognises them: an old
invocation fails as an unknown argument, and an old profile file as an
unknown key. Pre-1.0 alix keeps no earlier behaviour.

## Security

`docs/security/README.md` records the always-on token, the token file's
location, form and permissions, the failed start, and the tests below. The
`Origin` check still runs before the token check.

## Orchestrator

Used for the token file module, asymmetric mode; not for the guard and the
launch wiring, which have no frozen interface.

## Verification

- `law_every_api_route_refuses_a_request_without_the_token_and_changes_nothing`
  and `law_every_api_route_refuses_a_foreign_origin_and_changes_nothing`
  (`tests/api.rs`);
- the token file's form, mode and minting in `tests/token_file.rs` and the
  tests in `src/token_file.rs`;
- `a_first_start_mints_the_token_file_owner_only`,
  `a_second_start_reuses_the_token`,
  `deleting_the_token_file_mints_a_new_one`,
  `a_token_file_with_wrong_content_or_mode_fails_the_start`,
  `a_start_that_cannot_bind_mints_no_token_file`,
  `two_starts_of_one_profile_end_with_one_token_both_accept` and
  `the_first_run_profile_gets_its_token_at_its_first_start`
  (`tests/cli.rs`);
- `the_launch_link_serves_the_page_and_an_api_request_with_only_a_query_token_is_refused`
  (`tests/api.rs`), and the Playwright specs `adult-token.spec.ts`,
  `kids-token.spec.ts` and `adult-downloads.spec.ts`.

## Reversal

Revisit if a supported deployment cannot keep a data directory between
starts.
