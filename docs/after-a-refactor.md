# After a refactor

Five questions, in the order in which they usually come up. All of them compare what is in the working directory with `main`; any revision will do.

**1. What did it do, and what may be broken?**

```bash
aperture review main -f text
```

It shows the numbers before and after, what users of the public surface can no longer do, copies and complexity that came or went, imports that made files reach further, and what a rewritten function no longer does: an `await`, a `catch`, a clean-up or a check that is gone. `--only PART` shows one part. Read a finding about lost behaviour as "check where this is handled now": when all error handling moved elsewhere on purpose, it is reported too.

**2. Where did a function go?**

```bash
aperture diff main -f text
```

Moved and renamed functions are paired with their old selves.

**3. Are two parts really apart now?**

```bash
aperture deps src/server src/db -f text
```

It lists every name that still ties them, with who uses it and how often, and prints a rule that keeps the number from growing. With one directory it lists all that the directory leans on.

**4. Which circles are left, and what is the least to cut?**

```bash
aperture analyze cycles view=cuts -f text
```

To try a cut before making it: `aperture analyze cycles without="a.rs -> b.rs"`.

**5. How does it stay that way?** By a budget in `aperture.toml`:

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

In a review, a budget speaks up only if the change broke it or made it worse.
