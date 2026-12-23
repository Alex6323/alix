# 0070: Every server requires a token, kept in a token file

- Status: Accepted
- Evidence: law_every_api_route_refuses_a_request_without_the_token_and_changes_nothing in tests/api.rs
- Evidence: a_profile_file_with_a_token_line_is_an_unknown_key in tests/cli.rs
- Recorded: 2026-12-22
- Retrospective: No

## Context

alix runs a local web server for its web page and for a paired Android app
(pairing: handing the app the server's address and token once, after which
it calls the server's API). Every server belongs to a profile, a named
setup with its own decks folder and port (ADR 0068). A server binds every
network interface by default, so the local network can reach it, and
`--local` binds only 127.0.0.1. Before this decision a network-bound
server always had a token: the `--token` flag or the profile's
`[serve] token` key gave one, or a start without either minted a fresh
random one. A server started with `--local` ran without a token unless one
of those gave one.

DNS rebinding lets a web page reach such a server: the page's domain name is
pointed at 127.0.0.1 after the page loads, and the browser then treats the
alix server as the page's own site. The check that a request's `Origin`
header matches its `Host` does not help, because both carry the attacker's
name. During the design (2026-12-07) a request sent over a raw socket to a
tokenless loopback server, with a foreign `Host` and a matching `Origin`,
was answered: that is the request a rebound page sends.

During the same design a host rule (a tokenless server answers only
`localhost`, an IP address or `*.localhost`) was drafted and rejected: it
breaks name-based reverse proxies in front of a tokenless server and keeps
two security modes (servers guarded by a token, servers guarded by the host
rule).

## Decision

- Every server requires a token on `/api/*`, on 127.0.0.1 as on the
  network. No launch option starts a server without one or sets its value:
  the `--token` flag and the `[serve] token` key are removed, and the token
  file below is the only source of the token.
- Each profile keeps its token in its own file, `tokens/<profile>` in the
  platform's data directory (on Linux `~/.local/share/alix/tokens/<profile>`),
  never in a configuration file or the decks folder.
- The file is TOML with the single key `token = "<32 lowercase hex
  characters>"` (128 random bits from the operating system) and no version
  key; a later format adds one, and its absence means this format. Unknown
  keys are refused; comments and blank lines are allowed, as in any TOML.
  A key named twice is not valid TOML and is refused by the parser.
- A start reads the file; when there is none, it creates it after the
  listener is bound, with `create_new` (the open fails if the file already
  exists) and, on unix, mode 0600 (read and write for the owner only) set
  at open. If the create fails because another start created the file in
  the meantime, the file is read; one found empty or half-written is a
  refused file (next bullet). The order of a start is: bind, then read or
  create the token file, then print the launch address.
- A token file with other content (empty, not TOML, an unknown key, other
  characters, another length) stops the start with alix's own error naming
  the file. On unix, so does a file with any group or other permission bit;
  on Windows alix sets and checks no permission, and the file has whatever
  access the data directory gives it. The error never quotes the file's
  content. A start never repairs or replaces the file.
- Deleting the file and restarting replaces a token; there is no command
  for it. Renaming a profile moves its token file and removing a profile
  deletes it; neither checks whether the profile's server is running.
- The launch address, the URL a start prints for opening the web page,
  always carries the token (`http://<host>:<port>/?token=<t>`). Under
  `--local` it is the 127.0.0.1 address. A network start prints instead the
  pairing block: that URL with the machine's local-network address, a QR
  code of it, and the host, port and token for pairing the app by hand;
  when the machine has no such address, the block shows
  `<this-machine's-IP>` in its place and no QR code.
- The API accepts the token only as `Authorization: Bearer <token>`. A
  `?token=` query parameter on `/api` is not read, so such a request is
  refused with 401 like any request without the header. The two web
  clients, the adult app and the kids app, read the launch address's token
  once, keep it in the browser's `localStorage` for the page's origin and
  download files by `fetch` with the header, so no request address after
  the launch address carries it.
- `alix profile pair <name>` prints the same pairing block from the token
  file, whether or not the server runs; it never creates the file.
- Outside the token stay: the page shell and static assets, which hold no
  user data and must load before the page has a token; `GET /health`,
  which answers only `{"app":"alix","profile":"<name>"}`, so
  `alix profile list` can tell a running profile from a stopped one
  without sending the token; and `/img/<key>`, below.
- `/img/<key>` serves the bytes of a picture a card or a deck icon shows;
  a client gets each key inside an API response. It stays outside the
  token because an `<img>` element sends no header. A key is 64 bits (16
  lowercase hex characters): the first 8 bytes of SHA-256 over a 128-bit
  secret drawn at every start, followed directly by the picture's path as
  the operating system's bytes, with no delimiter. It therefore comes only
  from an API response and changes with every start. A key that is not
  current (from an earlier start, mistyped, or never issued) answers 410; a
  current key whose file is missing or unreadable answers 404.

## Consequences

- A rebound page cannot call the API: it never sees the token. It can
  still load the page shell and static assets, learn the profile name from
  `/health`, and fetch a picture only with a current key, which only an API
  response gives.
- A configuration file no longer carries a secret. A profile file that
  still contains a `token` line fails to load as an unknown key.
- A phone paired with a token from a profile file must be paired one more
  time, unless that value is copied into the token file by hand or by a
  one-off script outside the repository.
- Two first starts of one profile at the same instant can race on the new
  file: the loser may read it before it is written and fail its start. This
  is a named gap, not handled.
  `two_starts_of_one_profile_end_with_one_token_both_accept` covers two
  starts one after the other, the second reading the file the first
  minted; it does not cover two at the same instant.
- The connection is plain HTTP: on a shared network the token can be read
  off the wire. Transport encryption is not part of this decision and is
  not decided.

## Alternatives considered

- Host rule for a tokenless server: rejected; it breaks name-based reverse
  proxies and keeps two security modes (token-guarded servers and
  host-rule-guarded servers).
- A flag for a tokenless server (for development): rejected; it keeps two
  security modes (servers with a token and servers without one).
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
location, form and permissions, the failed start, and the tests below. On
`/api/*` the `Origin` check runs before the token check; `/health` has
neither.

## Orchestrator

The dual-agent orchestrator (one agent implements, another writes property
tests against a frozen interface) was used for the token file module, in
asymmetric mode; not for the guard and the launch wiring, which have no
frozen interface.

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
- `a_profile_file_with_a_token_line_is_an_unknown_key`,
  `profile_add_writes_no_token_line`,
  `rename_moves_the_token_file_and_the_token_still_works` and
  `remove_deletes_the_token_file` (`tests/cli.rs`);
- `the_launch_link_serves_the_page_and_an_api_request_with_only_a_query_token_is_refused`
  (`tests/api.rs`), and the Playwright specs `adult-token.spec.ts`,
  `kids-token.spec.ts` and `adult-downloads.spec.ts`;
- `pair_prints_the_address_the_server_accepts`,
  `pair_on_a_stopped_profile_says_it_is_not_running`,
  `pair_on_a_profile_never_started_fails_and_mints_nothing` and
  `the_listing_marks_a_running_profile_and_prints_no_token`
  (`tests/cli.rs`);
- `health_answers_app_and_profile_without_the_token_and_no_version` and
  `health_answers_200_to_a_foreign_origin` (`tests/api.rs`);
- `an_image_key_is_sixteen_lowercase_hex_and_changes_with_the_secret_and_the_path`
  (`src/serve/tests.rs`),
  `two_launches_give_one_picture_two_keys_and_a_path_hash_answers_410` and
  `a_current_picture_key_whose_file_is_missing_answers_404_and_an_unknown_key_410`
  (`tests/api.rs`), and the Playwright specs `adult-restart.spec.ts`,
  `kids-restart.spec.ts` and `adult-missing-picture.spec.ts`.

## Reversal

Revisit if alix has to run where its data directory is not kept from one
start to the next, so the token file would be lost at every start.
