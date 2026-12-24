# Team integration and agent handoff

Owner-directed workflow for https://github.com/blockdev2/Mirage-Private.

## Two branches

`main` is the single source that changes. `archive` keeps old work and backups.
Do not create other branches, locally or on GitHub. This replaces the earlier
pull-requests-only rule (owner direction, December 2026).

- Fetch first and build on the current `origin/main`; never force-push.
- Run the checks before pushing: CI runs after the push, and a release is built
  from a tag on main.
- Pushing, tagging and releasing need the owner's authorization.
- Do not delete `archive` or rewrite its history.

## Discover work before changing it

Fetch without merging and enumerate remote branches, open/draft/closed PRs,
base/head SHAs, changed files, reviews and checks. Record pagination and query
failures. Inspect workflows and executable changes before running branch code.
A fetch does not reveal unpushed work. Team members may be working on overlapping
areas locally; absence of a remote branch is not evidence that an area is free.
Do not discard or overwrite a dirty checkout to make integration convenient.

## What each outside pull request should supply

- Scope, base/head revisions, affected public/wire interfaces, and overlaps.
- Actual test commands, environment/server versions, results, failures, and
  unverified behavior; include independent receiver evidence for delivery claims.
- Security and licensing impact, dependency changes, and third-party provenance.
- Migration/compatibility implications, rollback method, and documentation.
- A sanitized handoff identifying follow-up work and assumptions needing proof.

Keep local priorities, workstation configuration, raw captures and identities
out of team documentation. `AGENTS.local.md` is an optional ignored local
orientation file. It may specialize a particular checkout's assignment without
imposing that assignment on other contributors. Shared documentation should
explain contracts, verified behavior, research evidence and integration risks.
