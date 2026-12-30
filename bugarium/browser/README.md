# Rune browser

Run from `~/src/aperture/bugarium` on macOS. Install Rust with `rustup toolchain install 1.100.1` if needed. Cargo pins Rune to `60692252`.

| Command | Opens |
|---|---|
| `just browse` | The local SQLite collection, read-only |
| `just hot` | The same browser with live edits |
| `just gallery` | Rune Playground with seven browser states and the Terrarium |
| `just stories` | Playground with live edits |
| `just probe` | A headless live-edit check |

Click the search field to browse. Picking a repository or tag adds a filter and returns to Cases. Results match any chosen repository and all chosen tags. Older filters slide left as the field fills. Click × to remove a filter, or press Backspace in an empty field to remove the last one. Open a case to move results into the sidebar. Use ↑ and ↓ to browse cases and Escape to return to results.

**Terrarium → Meet the bugs** previews all eight critters. The browser remembers **Hide critters** across launches by creating `~/Library/Application Support/Bugarium/hide-critters`. **Show critters** removes that file. Set `BUGARIUM_SETTINGS_DIR` to use a separate settings directory. Reduce Motion keeps them still. Artwork lives in `art/` and Rune sequences in `src/terrarium.rs`. After editing an SVG, run `uv run scripts/paint.py` from `browser/` with `rsvg-convert` installed. Include the updated `art/paint/` textures and rebuild. The script softens shapes marked `class="wash"` separately from the ink.

On the home screen, a single visitor can duck behind the wordmark or scurry away when the pointer moves after a pause. Pressing the search field sends a bug out from under the field. In the detail view, one or two critters visit for 6–12 seconds, followed by 14–28 seconds of quiet. Move the pointer over a visitor to shoo it offscreen.

To profile motion with the current catalog, run these commands from `browser/`:

```sh
cargo +1.100.1 build --locked --release --features rune/tooling
python3 scripts/profile_motion.py target/release/bugarium-browser
```

Pass `--fps 120` for an 8.33 ms frame budget. Use `--lists` for scrolling, filtering, navigation, divider and window resizing checks. Add `--dark` for dark mode. Replays use a temporary settings directory and a fresh process at 1080 × 760 points (720 × 400 for the Terrarium) and 2× scale. The results show Rune’s headless CPU frame times in milliseconds. The over-budget count excludes the first frame. Search, typing, scroll and detail runs include the preceding navigation. The sustained run moves the pointer for 18 seconds. Compare runs with the same catalog and build profile; these numbers don't measure GPU presentation or display latency.

Use **⌘⇧D** to open Playground in a running window. The stories use `browser_view` with sample data: detail, search results, no matches, empty catalog, load error, repository picker and tag picker. To capture a single story:

```sh
cargo +1.100.1 run --locked --manifest-path browser/Cargo.toml -- \
  '--playground=Browser/Search results' --snap browser/target/search.png
```

Edit a view function in `browser/src/main.rs` and save. Rune checks the edit, patches the open window and logs the outcome. Changes to types, signatures or dependencies can restart the app. Reopen after rebuilding the database.

`scripts/hot` invokes Rune’s `rune-hot` runner. On Apple Silicon it fetches Dioxus CLI 0.7.10 into `browser/.deps/` and checks the archive’s SHA-256. Set `RUNE_DX` to use an existing executable. Override port 18745 with `BUGARIUM_PORT`. `just probe` uses port 18749, edits an isolated copy of the browser, checks the rendered catalog and changed PNG, then stops the runner.
