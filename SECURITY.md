# Security Policy

## Supported versions

Alix is pre-1.0 and changes quickly. Security fixes target the latest published
release on each maintained track: the desktop CLI and Android mobile app. Older
releases are not maintained as security-support branches. Reports against
`main` are welcome when the issue has not reached a release yet.

## Report a vulnerability privately

Email [contact@alix.study](mailto:contact@alix.study) with the subject
`[security]`. Do not open a public issue for a suspected vulnerability.

Include what you can without sending sensitive deck content:

- the affected Alix version, platform, and installation method;
- the security impact and who could trigger it;
- minimal reproduction steps or a small redacted reproducer;
- the affected command, route, file format, or trust boundary; and
- whether you believe the issue is already being exploited or publicly known.

If an attachment must contain private source material, ask how to transfer it
before sending it. Ordinary bugs still belong in the
[public issue form](https://github.com/Alex6323/alix/issues/new/choose).
For an ordinary bug, `alix bug-report` can prepare a local ZIP with redacted
diagnostics and no deck text by default. `--include-deck <path>` deliberately
adds that complete deck, including its card text and authored notes. It never
sends the file. Review its plain-text contents before attaching it. For a
suspected vulnerability, ask before attaching even that archive because stable
hashes and operational history can still be identifying.

## What happens next

The maintainer will acknowledge the report as soon as practical, validate it,
and coordinate a fix and disclosure with the reporter. Timing depends on impact
and maintainer availability; Alix does not promise a response-time SLA. A
confirmed issue may result in a release, release-note entry, and GitHub security
advisory when those are appropriate.

Alix does not currently operate a bug-bounty program.

## Good-faith research

Use your own accounts, devices, decks, and development instances. Avoid privacy
violations, service disruption, destructive testing, persistence on another
person's device, or access beyond what is needed to demonstrate the issue. Stop
and report if you encounter another person's data.

## Security boundaries

Alix is local-first, but some optional features cross trust boundaries:

- the web server binds to the local network by default (`--local` keeps it on
  loopback), is meant for a trusted local network, and uses plain HTTP; every
  server requires its profile's pairing token, kept in a file of its own;
- AI features run a separately installed provider CLI and may send prompts,
  card content, cited excerpts, fetched public sources, or explicitly granted
  local source context to that provider;
- a `source` citation identifies evidence but does not activate Alix's
  live-source grant; that grant is `[ask] source_access = true`, and a
  workspace's `alix.toml` can set `source_access` for its own decks in
  either direction, so inspect a received workspace's manifest before
  using AI on it;
- each per-deck progress document supports one active writer; independently
  owned decks may be written on different devices, but synchronization conflict
  warnings are not authentication or a same-deck merge protocol; and
- received decks, archives, workspace manifests, frozen source and image
  assets, and generated
  Markdown are untrusted input and may disclose their authored contents when
  reviewed, shared, or sent to an AI provider.

The tracked [threat model](docs/security/README.md) documents the current
deployment assumptions, implemented controls, and known gaps.
