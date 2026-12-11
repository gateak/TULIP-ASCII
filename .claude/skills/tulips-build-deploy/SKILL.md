---
name: tulips-build-deploy
description: Build Nigina's tulips and roses (Rust to wasm), check them in a browser, and ship them. Pushing to main deploys to Cloudflare. Use after any change to src/lib.rs or web/.
---

# Build, verify, ship the tulips

- (`.agents/skills/tulips-build-deploy` is a symlink to this folder: edit only the `.claude` copy.)
- `src/lib.rs`: the scene engine (Rust, no dependencies). Paints character cells; knows nothing about the browser.
- `web/index.html`, `web/main.js`: the page and its WebGL front end. `web/tulips.wasm` is build output (gitignored). `web/og.jpg` is the 1200x630 link-preview card (tulips plus "for nigina"); regenerate it if the look of the default bouquet changes.
- `wrangler.toml`, `worker.js`, `.github/workflows/deploy.yml`: Cloudflare Worker `nigina-tulips`, deployed by GitHub Actions. It serves `web/` as static files; `worker.js` only redirects http to https. Live at https://nigina.org (also `www.nigina.org` and https://nigina-tulips.site-export.workers.dev).
- `term/`: the terminal front end (crate `tulips-term`, binary `tulips`, crossterm). It compiles `src/lib.rs` in as a module (`#[path]`), calls the same exports the page does, and prints the cells as coloured text, sending only the cells that changed. Not deployed.
- `originals/lily_bouquet.html`, `originals/knight.html`: the originals. The tulips copy the lily's look (glyph ramp, 10 Hz shimmer, dust, glow); check against it when changing the look.

The page opens on a greeting ("for nigina"); a click, tap or key press swaps it for the bouquet.

Flowers: tulips, maroon roses and coral peonies (kinds 0..2, `set_flower`). Each visit picks one at random; nothing is remembered. No red, violet or blue roses. Colours shift daily from the date (`?seed=0` is the original palette). A return visit (localStorage `nt-visits`, or `?again`) shows "welcome back." under the greeting. On every visit a solid outlined "tap/click for something new" button sits at the bottom centre from about 3 s after opening; each click jumps to a different random flower.

## 1. Build

```sh
./build.sh        # once per machine first: rustup target add wasm32-unknown-unknown
```

Gate: no warnings from `./build.sh` or from `cargo clippy --release --target wasm32-unknown-unknown`.

Gate: the page's wasm must not change because of `term/`. A change that only touches `term/` leaves `shasum web/tulips.wasm` the same as before. (Adding `rlib` to the engine's `crate-type` changes the wasm bytes. That is why `term/` uses `#[path]`.)

Terminal front end:

```sh
cargo build --release -p tulips-term                       # -> target/release/tulips
target/release/tulips                                      # live: any key or click opens, n = new flower, q quits
target/release/tulips --dump --size 160x48 --t 9 --seed 0  # one frame to stdout, no raw mode
```

Gate: no new warnings from `cargo clippy --release -p tulips-term`. To check the raw-mode path, capture it in a pty with `~/src/rsmatrix/tools/ptyrun.py` and replay it with `vt.py`. It must exit 0 on `q`, and its last bytes must turn mouse reporting off and leave the alternate screen.

## 2. Verify in a browser

The page does not run from `file://`. Serve the repo root:

```sh
python3 -m http.server 8765 --bind 127.0.0.1
```

Open these at 1600x900 and at 390x844 (`freeze` holds the moment):

- `http://127.0.0.1:8765/web/index.html?hi=4&freeze`: the greeting, 4 s in.
- `http://127.0.0.1:8765/web/index.html?t=9&freeze`: the bouquet, 9 s after opening (skips the greeting).
- `http://127.0.0.1:8765/web/index.html`: the real thing. Wait for the hint, click, watch it grow.
- `?flower=maroon|peony|tulips` (add `&t=9&freeze`): with no parameter the kind is random (pinned runs use tulips). All are 17 flowers. Peony heads are wide, so they are drawn smaller (0.70) to stay separate; wider than that they blur into one mass. Check speed for each kind with `wasm.set_flower(k)` before timing `frame`. Each should read as an open rose, none half-bloomed.
- `?again`: "welcome back." shows on the greeting. After opening, the "something new" line appears (about 3 s) and a click fades to the next flower; it returns a few seconds later at the bottom centre.

The Python server and the browser cache `tulips.wasm` and `main.js`. If a change does not show, add `?v=N` or hard-reload before debugging.

Gates:
- No console errors.
- Greeting: "for nigina" fits the view (two lines on a narrow screen) and the "click to open" hint sits below it.
- Wide view: flowers fill the height, stems run off the bottom. Narrow view: the whole bouquet with its bow.
- Roses stay 17 and consistent; the spiral-centre approach was tried and abandoned (it painted outside the silhouette).
- The bouquet reads as separate tulips. When it turned into one blob it had too many flowers, opened too wide.
- Speed, from the page console, stays under 10 ms on a laptop:
  ```js
  (() => { const w = tulips.wasm, n = 60, a = performance.now(); for (let k = 0; k < n; k++) w.frame(50 + k / 60, 0, 0, 0); return (performance.now() - a) / n })()
  ```
- After opening, drag the pointer across the flowers: the bouquet leans after it and settles in about two seconds. The pointer must not change anything else.

To try an arrangement without rebuilding, move flowers from the console with `tulips.wasm.pose(i, x, y, len, lean, open, palette, form)`, then copy what works into `SPECS`.

## 3. Ship

```sh
git add -A && git commit -m "<what changed>" && git push origin main
```

Pushing to `main` deploys: `.github/workflows/deploy.yml` builds the wasm and runs `wrangler deploy` using the repo secrets `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID`. The account id is not in the repo. Do not run `wrangler deploy` by hand unless the workflow is broken (then `CLOUDFLARE_ACCOUNT_ID=<personal account id> npx wrangler deploy`; the login reaches several accounts).

Gate: push only after steps 1 and 2 pass, and only when the user says to ship. Then:
- `gh run list --limit 1`, then `gh run watch <id> --exit-status` until it succeeds.
- Open https://nigina.org and repeat the 390x844 check. Confirm `curl -sI http://nigina.org` answers 301 to https and `curl -sI https://nigina.org/og.jpg` answers 200. A new version can take up to a minute to reach every edge.
- Messaging apps cache link previews. Send the link to yourself first.

## Traps

- Keep `#[inline(never)]` on the painters and on `brush` in `src/lib.rs`. Inlined into `frame` they ran about 50% slower in Chrome.
- Painting is front to back: a shape must skip cells whose `lum` is already >= 0, or it paints over nearer shapes.
- The exports carry `#[cfg_attr(target_arch = "wasm32", no_mangle)]`, not `#[no_mangle]`. In a native build a C symbol named `open` replaces libc's `open`, and the compiler refuses it.
- With Playwright, size the page with `page.setViewportSize`. A CDP device-metrics override sticks to the session and breaks later screenshots.
