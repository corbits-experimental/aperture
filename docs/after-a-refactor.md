# After a refactor

These commands compare your working directory with `main`. Any other revision works too.

**What changed, and what may be broken?**

```bash
aperture review main -f text
```

The review shows numbers before and after, broken public API, new copies and complexity, and lost behaviour: an `await`, `catch`, clean-up or check that a rewritten function no longer has. Check where a lost one is handled now, because it is also reported when you moved all error handling elsewhere on purpose. `--only PART` shows one part.

**Where did a function go?** Moved and renamed functions are paired with their old versions:

```bash
aperture diff main -f text
```

**Are two parts really separate now?** This lists every name that still connects them, and prints a rule that keeps the number from growing:

```bash
aperture deps src/server src/db -f text
```

**Which import cycles are left, and what is the least to cut?**

```bash
aperture analyze cycles view=cuts -f text
```

To try a cut before you make it, run `aperture analyze cycles without="a.rs -> b.rs"`.

**How does it stay that way?** Set a budget in `aperture.toml`:

```toml
[[rule]]
id = "server-uses-db"
query = 'find files h where h in "src/db" and (files f where f in "src/server" and not f.is_test) uses h'
at_most = 5
message = "the server may use at most 5 files of the database layer"
severity = "error"
```

```bash
aperture analyze budgets --check
```

A review reports a budget only if the change broke it or made it worse.
