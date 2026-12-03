---
name: tulips-build-deploy
description: Build Nigina's tulips (Rust to wasm), check them in a browser, and deploy to Cloudflare. Use after any change to src/lib.rs or web/.
---

# Build, verify, deploy the tulips

- `src/lib.rs`: the scene engine (Rust, no dependencies). Paints character cells; knows nothing about the browser.
- `web/index.html`, `web/main.js`: the page and its WebGL front end. `web/tulips.wasm` is build output (gitignored).
- `wrangler.toml`, `worker.js`: Cloudflare Worker `nigina-tulips`. It serves `web/` as static files; `worker.js` only redirects http to https. Live at https://nigina.org (also `www.nigina.org` and https://nigina-tulips.site-export.workers.dev).
- `lily_bouquet.html`, `knight.html`: the originals. The tulips copy the lily's look (glyph ramp, 10 Hz shimmer, dust, fireflies, glow); check against it when changing the look.

The page opens on a greeting ("hi nigina"); a click, tap or key press swaps it for the bouquet.

## 1. Build

```sh
./build.sh        # once per machine first: rustup target add wasm32-unknown-unknown
```

Gate: no warnings from `./build.sh` or from `cargo clippy --release --target wasm32-unknown-unknown`.

## 2. Verify in a browser

The page does not run from `file://`. Serve the repo root:

```sh
python3 -m http.server 8765 --bind 127.0.0.1
```

Open these at 1600x900 and at 390x844 (`freeze` holds the moment):

- `http://127.0.0.1:8765/web/index.html?hi=4&freeze`: the greeting, 4 s in.
- `http://127.0.0.1:8765/web/index.html?t=9&freeze`: the bouquet, 9 s after opening (skips the greeting).
- `http://127.0.0.1:8765/web/index.html`: the real thing. Wait for the hint, click, watch it grow.

Gates:
- No console errors.
- Greeting: "hi nigina" fits the view (two lines on a narrow screen) and the "click to open" hint sits below it.
- Wide view: flowers fill the height, stems run off the bottom. Narrow view: the whole bouquet with its bow.
- The bouquet reads as separate tulips. When it turned into one blob it had too many flowers, opened too wide.
- Speed, from the page console, stays under 10 ms on a laptop:
  ```js
  (() => { const w = tulips.wasm, n = 60, a = performance.now(); for (let k = 0; k < n; k++) w.frame(50 + k / 60, 0, 0, 0); return (performance.now() - a) / n })()
  ```
- After opening, drag the pointer across the flowers: the bouquet leans after it and settles in about two seconds. The pointer must not change anything else.

To try an arrangement without rebuilding, move flowers from the console with `tulips.wasm.pose(i, x, y, len, lean, open, palette, form)`, then copy what works into `SPECS`.

## 3. Deploy

```sh
CLOUDFLARE_ACCOUNT_ID=<personal account id> npx wrangler deploy
```

The account id is not in the repo. The login reaches several accounts, so set it in your shell or the deploy goes to the wrong one or prompts.

Gate: only after steps 1 and 2 pass. Then open https://nigina.org and repeat the 390x844 check, and confirm `curl -sI http://nigina.org` answers 301 to https. A new version can take up to a minute to reach every edge; until then some requests still get the old files.

## Traps

- Keep `#[inline(never)]` on the painters and on `brush` in `src/lib.rs`. Inlined into `frame` they ran about 50% slower in Chrome.
- Painting is front to back: a shape must skip cells whose `lum` is already >= 0, or it paints over nearer shapes.
- With Playwright, size the page with `page.setViewportSize`. A CDP device-metrics override sticks to the session and breaks later screenshots.
