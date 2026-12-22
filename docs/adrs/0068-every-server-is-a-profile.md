# 0068: Every alix server is a profile, and every deck lives in one

- Status: Accepted
- Recorded: 2026-12-14
- Retrospective: No
- Evidence: fn law_every_shared_key_layers_under_the_profile in src/config.rs
- Evidence: fn law_a_path_no_profile_owns_is_refused_and_nothing_is_written in tests/cli.rs
- Evidence: fn law_every_profile_flag_command_changes_only_requested_or_default_profile in tests/cli.rs
- Evidence: fn no_profile_and_no_terminal_names_profile_add_and_creates_nothing in tests/cli.rs
- Evidence: fn law_a_decks_root_is_never_itself_a_workspace in tests/cli.rs

## Context

alix serves decks through a local web server. Before this decision a
server could be started in four ways: from a named profile, from the
shared configuration file, on a folder given as an argument, or from any
configuration file named by a flag. The four kinds read their settings
from different places, named their logs and tutorial progress by four
schemes (two of which collided), and a profile's file replaced the
shared configuration entirely, so a setting common to all profiles was
repeated in each. Commands that run and exit, such as statistics or deck
generation, read the shared file even while the server ran from a
profile, so the two could disagree about one deck.

A token that is mandatory for every server and stored in a file per
server, which is under review separately, needs one identity per server.

## Decision

- A profile is the only kind of server. `alix` starts the default
  profile and `alix profile <name>` starts a named one. The folder
  argument of the launch is removed, and the configuration-file flag is
  removed from every command.
- A profile owns exactly one folder, its decks root, named by the
  `decks_root` key of its profile file. No two profiles' roots may
  contain one another.
- A decks root is never itself a workspace. A folder holding a workspace
  manifest is refused as a decks root when a profile is added and when
  it is loaded, and the commands that make a workspace refuse the decks
  root as their target. A profile for one workspace takes the folder
  above it as its root.
- Settings come from two files. The shared file holds what all profiles
  have in common and cannot name a decks root or server settings. A
  profile file holds its decks root, its server settings, and only the
  other settings that differ. Key by key the profile wins; a list in the
  profile replaces the shared list whole.
- A deck lives inside a profile's decks root. A command given a deck,
  workspace or folder to work on uses the profile whose root contains
  it. A path in no profile's root is refused; the one exception is
  checking and repairing a single deck file. Files a command only reads
  as input may lie anywhere. A command given no path uses the profile
  named by `--profile`, else the default profile.
- No profile is created without asking. `alix profile add` asks in the
  terminal for the answers its arguments leave out. When a command needs
  a profile and none exists, alix asks for the decks folder and creates
  a profile named `main`; without a terminal it fails and names
  `alix profile add`. `alix profile rename` renames a profile.
- Every server is reachable from the local network. `--local` restricts
  one launch to the computer it runs on.
- `alix profile add` gives each profile a port no other profile uses.
- A running server reads no setting again; a change takes effect at the
  next start.
- The server's name is its profile's name, in the log file's name, the
  tutorial progress folder and the version endpoint, which now always
  reports one.

## Consequences

- One rule tells every command and every server where its settings are,
  and the two agree on any deck.
- A deck kept outside every decks root can be checked and repaired, and
  read as input, and nothing else, until it is copied in or a profile is
  added over its folder.
- A new installation is reachable from the network it is on, guarded by
  the token, over an unencrypted connection.
- A profile file written before this decision fails to load as an
  unknown key. Nothing reads or converts the earlier layout.
- A profile inherits the shared file's AI permissions unless it sets its
  own, which matters for a children's profile.
- A profile whose root has become a workspace does not load, and
  commands that compare a path against every profile's root fail with
  it until that profile is repaired.
- Scripts and test suites that ran alix against a throwaway
  configuration file point the whole configuration folder elsewhere and
  add a profile there.

## Alternatives considered

- Keeping the folder argument as a shorthand for the default profile:
  rejected; it leaves a second way to start a server whose settings and
  token would need their own rule.
- Decks allowed anywhere, running on the default profile's settings:
  rejected; such a deck can never be reviewed, so it only adds a second
  kind of state.
- Paths on the command line read relative to the decks root: rejected;
  it breaks the shell's path completion and gives one argument two
  readings.
- A first profile created silently on a fixed folder: rejected; the
  folder a person keeps their material in cannot be assumed.
- A separate setup command, or a terminal interface for profiles:
  not taken; the prompt of `alix profile add` covers the first run.
- Network reach off unless a profile asks for it: rejected; a phone or
  tablet connecting is the normal use.
- A profile file that stays a complete configuration: rejected; shared
  settings were then repeated in every profile.

## Security

`docs/security/README.md` records that every server binds the local
network unless `--local` is given and that a profile inherits the shared
file's AI permissions.

## Verification

The Evidence lines name the tests: a sweep over every shared setting
(inherited, overridden, list replaced); a sweep over every command that
works on a path (a path outside every decks root is refused and nothing
is written); a sweep over the commands that take `--profile` (chosen by
flag and by default, each acts on that profile's decks root); the first
run without a terminal; and a sweep over the places a decks root is set
or a workspace is made (a workspace is refused as a root, the root as a
workspace).

## Reversal

Revisit if a supported use needs a server over a folder that must not
belong to any profile.
