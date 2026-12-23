# 0069: The desktop server is an axum router and every handler runs to completion

- Status: Accepted
- Evidence: pub const ROUTES in src/serve/router.rs
- Evidence: law_a_refusal_carries_nothing_the_routing_adds in tests/api.rs
- Recorded: 2026-12-22
- Retrospective: No

## Context

The desktop process serves the web app and the JSON API used by the web
page and the paired Android app. It ran on the `tiny_http` crate (version
0.12) behind two large `match` statements over method and path.
`tiny_http` reads each open connection on a thread of its own pool, which
grows when no thread is free, so a server with many idle connections held
about one thread for each. alix added 16 worker threads that took parsed
requests from `tiny_http`'s queue and ran the handlers. `tiny_http` can
leave an accepted connection unread until another one arrives; a pump
thread opened a loopback connection once a second to bound that stall,
and a relay woke the workers on shutdown.

ADR 0027 keeps each piece of mutable server state (study session, deck
catalog, background jobs) on its own owner thread: a thread that alone
holds that state and serves commands from a queue. Handlers send a command
and wait for the reply. An owner has failed when its thread panicked; at
shutdown the owners are joined (waited for until their threads end) in the
order Study, Jobs, Catalog, each flushing what it holds. That ADR and ADR
0028 name `tiny_http` as the production server until a replacement had
evidence; this record is that replacement for the transport only.

## Decision

- The server is one `axum::Router` on a Tokio multi-thread runtime with
  two worker threads. A table of routes (`ROUTES`: method, path, body cap,
  handler) is the only place routes are declared, and the router is built
  from it.
- Every handler except the page shell, the static assets and `/health`
  calls an owner or touches the disk, and runs to completion on a blocking
  thread (`spawn_blocking`, its result awaited), with the owner calls
  unchanged and still blocking. Those three are answered on the runtime.
  Connection handling (accept, idle keep-alive, reading the request,
  writing and streaming the answer) is asynchronous.
- One layer in front of the routing, the guard, makes three checks in this
  order: 503 once an owner has failed; then `Origin` (the header a browser
  sends naming the site a request comes from) on `/api/*`, 403 when it is
  not the server's own; then the token (the profile's pairing secret, ADR
  0070) on `/api/*`, 401 without it. It runs before any body byte is read,
  and because it runs before routing, its refusals carry nothing the
  routing adds (no `Allow` header). Then the body cap, then the handler.
- A known path called with a method it does not take answers 405 with an
  `Allow` header. A GET route answers HEAD like GET without a body only when
  its handler changes nothing, spends nothing and starts nothing; the other
  seventeen (they write a file, start or land background work, take a
  one-time status, spend a sequence number, start a backend check, or move
  a session) answer HEAD with 405. Query values are decoded by axum's `Query` as a form, so `+` is a
  space.
- A request body is collected by one capped type before the handler's
  blocking thread starts. A declared length over the cap is refused (413)
  without reading, and a body that ends before its declared length is
  refused (400).
- A second, outer layer wraps every request body. When the server drops a
  body it did not read to its end (a route that takes none, a wrong method,
  an unknown path, a 401, 403 or 503, a body refused for its size), that
  layer starts a background task that reads and discards it, from that
  moment (which can be before the answer is built) until whichever comes
  first: the body ends, the data discarded so far reaches 128 MiB in total
  (counted per frame, the chunk in which the body arrives), or 30 seconds
  pass. When the body ended, the server keeps the connection for the next
  request; when a bound stopped the discard, the server closes it. Each
  discard is its own task, so several run side by side.
- Route-specific checks are distinct from the guard's: sync push checks its
  own headers before collecting its body, and the routes that check the
  `X-Alix-Study-Revision` header or the kids audience (a server whose
  profile serves the kids page refuses adult-only routes) read their body,
  when they take one, first and check after.
- The sync pull streams from the staged archive file with an exact
  `Content-Length`; the response body owns the archive's temporary folder
  and file and removes them when it is dropped, whether the transfer
  finished or was abandoned (for Windows see Consequences).
- An owner failure stops the server accepting connections at once and
  drains it. A panic in a handler answers 500, is kept even when its client
  has gone, and is re-raised after the runtime has stopped and the owners
  have been joined.
- SIGINT, SIGTERM and SIGHUP (the console events on Windows) stop the
  server through a stop handle registered by the launch before the address
  is printed. The owners are then joined in the order above and flush
  progress.
- The pump thread, the 16 worker threads, the wake-up relay, `tiny_http`
  and `ctrlc` are removed. `axum`, `tokio` and `http-body` are optional
  dependencies of the `full` feature, so the lean core embedded in the
  Android app builds without them.

## Consequences

- An idle or slow client no longer holds an operating-system thread, and a
  fresh connection is no longer waiting for another connection to arrive.
- A request in flight on a route other than the page shell, the static
  assets and `/health` holds one blocking thread while its handler runs.
  Tokio's default limit of 512 blocking threads applies, and requests
  beyond it queue.
- Shutdown waits for open connections and running handlers without a bound,
  as before, so stopping the runtime, joining the owners and re-raising a
  kept panic can wait as long as a handler runs. A discard of an unread
  body adds at most 30 seconds, and a connection that never finishes its
  request head holds shutdown open.
- Changes to the HTTP contract, all listed in `docs/API.md` section 3.1 and
  the CHANGELOG:
  - a known path called with a method it does not take answers 405 with an
    `Allow` header instead of 404;
  - HEAD is answered as above (405 on the seventeen state-changing GET
    routes);
  - a body past its route's cap answers 413 on every route, and a body
    shorter than its declared length answers 400;
  - unread bodies are discarded within the bounds above;
  - on the twelve routes `docs/API.md` §3.1 names (eight that need
    `X-Alix-Study-Revision`, four that refuse the kids audience) the header
    or audience check follows the body read;
  - query values are decoded as a form: `+` is a space, a key the route
    reads named twice answers 400, a key it does not read is ignored;
  - every fixed-size response carries `Content-Length` and none is
    chunked, and there is no `Server` header;
  - `--log http` (per-request timing lines in the server log) loses `w=`
    (which of the 16 worker threads handled the request), and `took=` (the
    time a request took) ends
    when the response head is built;
  - an absolute-form request target is routed by its path, and some
    request-target bytes are refused with 400;
  - guard refusals carry no `Allow` header.
- `tiny_http`'s own log records, which went nowhere, are gone with it.
- On Windows the removal on drop can leave the temporary folder of an
  abandoned pull behind. This is a roadmap item (an abandoned pull can
  leave its temporary folder on Windows), not handled.

## Alternatives considered

- Keep `tiny_http` and the pump thread: rejected; the pump only bounds the
  stall, and the two-`match` structure stays.
- Async handlers that await owner replies over channels: rejected. A hyper
  handler future is dropped when its client disconnects, which would cut
  `POST /api/library/remove` between its two owner calls against ADR 0027.
  The runtime has two worker threads, so one blocking call missed in an
  async handler would occupy one of the two and stall half the server.
  Running each handler body to completion on a blocking thread keeps the
  owner handles and their reply sites untouched. The cost is a blocking
  thread per request in flight.
- axum as a thin layer around the existing `match` statements: rejected;
  it keeps both statements.
- hyper without axum: rejected; routing and middleware would be written by
  hand.
- axum's `Json` extractor: not taken; it answers 415 without a
  `Content-Type` header, which existing clients do not always send. JSON
  bodies keep alix's own parse over the collected bytes.

## Compatibility

No persisted data changes. The HTTP contract changes only as listed under
Consequences. The web page, the Android app and the server ship from one
repository, and pre-1.0 alix keeps no earlier behaviour.

## Security

The checks keep the order given under Decision (owner failure, `Origin`,
token, body cap, handler), and the guard's checks run before any body byte
is read. A body the server does not read is discarded within the bounds
above, which `docs/security/README.md` records as a resource limit. New
dependencies pass `make deps-check`.

## Orchestrator

The dual-agent orchestrator (one agent implements, another writes property
tests against a frozen interface) was not used. The change is a transport
rewrite judged by the existing API suite, with signatures decided during
the work, so there is no frozen interface for a property-test writer to
work against.

## Verification

Tests naming the decision:

- `a_slow_owner_does_not_stall_other_routes`,
  `a_client_that_disconnects_does_not_cut_a_handler_short`,
  `law_a_parked_handler_on_any_route_leaves_the_others_answering` and
  `more_requests_than_blocking_threads_queue_and_all_answer`
  (`src/serve/tests.rs`);
- `the_router_serves_exactly_the_routes_of_the_table` and
  `a_panicking_handler_answers_500_and_its_panic_ends_the_server_run`
  (`src/serve/tests.rs`);
- `a_panicked_owner_trips_the_failure_and_stops_an_idle_server` and
  `law_review_server_lives_until_it_is_stopped` (`src/serve/tests.rs`);
- `a_refused_body_is_discarded_until_its_byte_bound_or_its_time_bound`,
  `a_disconnected_handlers_panic_survives_until_shutdown`
  (`src/serve/tests.rs`) and
  `law_a_request_body_the_server_never_reads_leaves_the_connection_usable`
  (`tests/api.rs`);
- `the_server_flushes_progress_on_each_stop_signal` (`tests/cli.rs`);
- `a_burst_of_connections_to_a_fresh_server_is_answered_within_two_seconds`
  and `slow_idle_connections_do_not_prevent_a_fresh_request`
  (`tests/api.rs`);
- `law_review_server_sync_push_cap_accepts_its_boundary_and_refuses_one_more`,
  `law_every_request_body_read_in_the_server_goes_through_the_capped_reader`,
  `law_every_post_route_answers_a_body_past_its_cap_without_reading_on`
  and `every_pull_carries_its_content_length_whatever_its_size`
  (`tests/api.rs`), and
  `law_a_leased_download_states_its_exact_length_and_is_never_chunked`
  (`src/serve/tests.rs`);
- `law_a_refusal_carries_nothing_the_routing_adds`,
  `law_every_known_path_answers_a_method_it_does_not_take_with_405_and_its_allow`,
  `law_a_read_only_get_route_answers_head_like_get_and_a_state_changing_one_refuses_it`
  and
  `law_head_on_every_read_only_get_route_neither_writes_nor_takes_a_pending_tutor_note`
  (`tests/api.rs`), and
  `a_wrong_method_answers_503_without_allow_once_an_owner_has_failed`
  (`src/serve/tests.rs`);
- `law_a_plus_and_a_percent_twenty_both_decode_to_a_space`,
  `law_a_malformed_query_answers_its_pinned_status` and
  `a_repeated_query_key_is_refused_only_when_the_route_reads_it`
  (`tests/api.rs`).

## Evidence

Measured on commit `f11af18f`, 2026-12-22, debug build, on one 32-core
Linux machine with a load average of about 1.6 to 1.7 at the time. These
are single runs, not a benchmark distribution.

- Idle connections: a server for a one-deck profile in a temporary home,
  then a Python process holding 500 open TCP connections to it that send
  nothing; two seconds later the server process had 8 threads (also 8
  before the connections were opened), and one `GET /api/decks` with the
  token answered 200 in 2 to 3 ms. Three runs, the same thread count each
  time. The 8, by thread name in a separate run of the same build after one
  request: the main thread, the three owners, the signal thread, the two
  runtime workers, and one blocking thread Tokio kept from that request.
- Burst: `cargo test --test api` running
  `a_burst_of_connections_to_a_fresh_server_is_answered_within_two_seconds`
  (five rounds of eight simultaneous connections to a freshly started
  server, a 2 s bound) together with
  `slow_idle_connections_do_not_prevent_a_fresh_request` finished in 0.07
  to 0.11 s over three runs.

For comparison, the `tiny_http` server this replaces was measured on
2026-12-09, a debug build of that day's main branch, with the same
idle-connection method: 511 threads with 500 idle connections. The record's
paths are this machine's; its load was not recorded. Its burst test had a
10 s bound, not today's 2 s, and passed only with the pump thread in place,
so the two burst results are not like for like.

## Reversal

Revisit if axum or Tokio stop being maintained, or if the thread per request
in flight becomes a measured limit. A replacement transport would keep the
owner threads of ADR 0027 and the order of the checks above.
