# Add a bug

1. Read the fix and its test. Check for duplicates with `python3 bugs.py search 'stop history'`. Add evidence to an existing bug. Give a regression caused by the fix its own entry.
2. Create `entries/<id>.json` locally. Use the synthetic record in `test_bugs.py` as a field reference. Match `id` to the filename and use `owner/name` for `repo`.
3. Explain what triggered the failure and how the patch fixed it. State what must keep working (`invariant`) and how someone could have caught the bug earlier (`counterfactual`).
4. Link PRs, issues and commits in `evidence`. Use `introduced-by` only if you traced the cause. Quote consecutive lines at a full commit SHA, without diff markers.
5. Run `python3 bugs.py tags`. Reuse a `family:` and specify a `mechanism:`. Add `domain:`, `trigger:` and `manifestation:` when known. Reserve `change:` for the introducing edit.

## What did you verify?

Set `quality`. Describe the check in `reproduction`.

| Value | Evidence |
|---|---|
| `reported` | Someone described the failure. |
| `corroborated` | The code supports the report. |
| `demonstrated` | An upstream test or trace distinguishes the failure. |
| `reproduced` | You ran the failing case locally. |
| `verified` | You ran it before and after the repair. Record revisions, command, environment and results. |

Link a regression from the original bug: `"related": [{"relation":"fix-introduced","other":"another-id"}]`.

```sh
python3 bugs.py check    # Validate records and links between bugs
python3 bugs.py audit    # Compare excerpts with GitHub (needs network)
python3 bugs.py build    # Replace the SQLite catalog
```

Reopen the browser and check the links. Rebuilding replaces direct SQL edits.
