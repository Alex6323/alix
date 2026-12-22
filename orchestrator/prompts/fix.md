# Verified-defect fix phase

Fix the verified regression tests already applied in `{worktree_path}`.
The frozen specification is at `{spec_path}`.

The tests are evidence supplied verbatim. Do not edit, move, or delete them.
Fix the production defect without restructuring toward another implementation.
Do not inspect another agent's code. Do not commit. Run `make check` while
iterating and before stopping. Do not run `make gate` or any mutation testing:
the orchestrator runs the gate itself after this phase.

Verified failures:
{failure_summary}
