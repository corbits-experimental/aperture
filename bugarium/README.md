# Bugarium

Browse documented bugs and trace a failure to the code that changed it. Each entry links to its evidence and states which checks ran.

Catalog entries, reviews and research snapshots stay local. A fresh checkout opens an empty catalog. For sample cases run `just gallery`. To use your own data, copy reviewed JSON files into `entries/` and run `just browse`. Without entries, the build preserves any existing `bugarium.sqlite`. The search examples below assume a populated catalog.

```sh
cd ~/src/aperture/bugarium
just browse
```

`just browse` builds `bugarium.sqlite` and starts the optimized native Rust/Rune browser. The first release build takes longer. Use Python 3 with SQLite FTS5 and JSON support, and Rust 1.100.1. Without `just`, run `python3 bugs.py build` followed by `cargo +1.100.1 run --release --locked --manifest-path browser/Cargo.toml`.

Run **`just stories`** to open the [Rune gallery](browser/README.md) with hot reload. `just hot` opens the real database with hot reload. `just gallery` skips the watcher. `just probe` checks a live edit headlessly.

```sh
just search family:framing
just show claude-trio-startup
just tags
just check
just audit
```

`just audit` compares each excerpt with the pinned GitHub file. It needs network access. See [Add a bug](ADDING.md) to contribute.

## Where to start

| Search | What happened |
|---|---|
| `Trio` | One failure disappeared and another appeared. The pass count stayed flat. |
| `webhook reconnect` | Reconnecting worked after a fix. Removing and re-adding the same server still failed. |
| `spec-kit stdin` | A size limit broke piped CLI input and missed the generated dispatcher used by installed hooks. |
| `shared HQ` | A read fix broke writes. Reverting it required retaining a helper that had gained another caller. |

## Find leads

The following research commands require local inventories and a `research/repos.json` manifest. The browser works without them.

```sh
just hunt --repo t3code --signal predecessor --limit 5
just hunt --kind commit --signal churn
just hunt --kind pr --signal regression
just verify
```

The local research databases stay out of Git. `just verify` checks the snapshot against the catalog. Run `just scan` to rebuild the ranked leads and revert pairs from the two inventories.

`research/repos.json` records default-branch tips, GitHub counts and public agent attributions from each project’s latest 60 commits at selection. Stars and forks are rough indicators of adoption. A co-author trailer tells us an agent contributed somewhere in the project. It cannot establish who caused a bug.

`research/coverage.csv` compares the inventory with the initial GitHub counts. Commit scope includes all ancestors of each pinned tip. PR scope includes merged PRs across target branches. A PR and its merge commit can describe the same change. `research/hunt.py` checks titles and bodies for overlapping textual signals and groups identical merge SHAs in search results. The counts measure matching records. Inspect the diff before treating a hit as a regression.

`research/reverts.csv` pairs explicit “This reverts commit …” messages with a unique SHA in the same repository. Elapsed hours use committer dates. Reverts include routine rollbacks and reapplications.

### Rebuild the inventories

Use Git and an authenticated GitHub CLI. The original run fetched 911 GraphQL pages. Use a fresh directory for a new snapshot; the scripts resume saved work.

```sh
python3 research/git_history.py --manifest research/repos.json
python3 research/pr_history.py $(python3 -c 'import json; print(*json.load(open("research/repos.json")))')
just scan
just verify
```

The 29 December 2026 snapshot covers 474,870 commits and 246,218 merged PRs across 42 repositories. The ten additions in `research/expansion.json` each had at least three explicit agent credits in 60 commits. All 42 final PR counts matched GitHub. The initial 483 revert pairs are preserved in `research/first-reverts.csv`. The expanded scan found 1,676 pairs across 1,565 revert commits.

## Review queue

```sh
just queue status
just queue export    # research/dispositions.csv
```

`research/queue.sqlite` keeps decisions across rescans. The queue combines PRs and commits with the same repository and SHA. It stores one decision per original commit in a multi-change revert. An unavailable diff stays pending. Use `insufficient-evidence` when the available evidence leaves the failure unclear. `reviews/` records the sources and reasoning for each decision.

See [the batch instructions](research/BATCH.md). Claiming reserves work for two hours. `python3 research/finish_batch.py NAME` checks the claimed work and its excerpts, imports the decisions, and rebuilds the catalog. Reopen the browser to see new entries.

To restore the queue from review files on a fresh checkout, rebuild the inventories and run `python3 research/reverts.py`, `python3 research/hunt.py --scan`, `just queue index`, `just queue import`, then `just queue sync`. Reopening a decision requires the repository, SHA, reviewer and reason. The `history` table retains the prior decision.
