---
name: tulips-build-deploy
description: Build Nigina's tulips and roses (Rust to wasm), check them in a browser, and ship them. Pushing to main deploys to Cloudflare. Use after any change to src/lib.rs or web/.
---

# Build, verify, ship the tulips

- (`.agents/skills/tulips-build-deploy` is a symlink to this folder: edit only the `.claude` copy.)
- `src/lib.rs`: the scene engine (Rust, no dependencies). Paints character cells; knows nothing about the browser.
- `web/index.html`, `web/main.js`: the page and its WebGL front end. `web/tulips.wasm` is build output (gitignored). `web/og.jpg` is the 1200x630 link-preview card (tulips plus "for nigina"); regenerate it if the look of the default bouquet changes.
- `wrangler.toml`, `worker.js`, `.github/workflows/deploy.yml`: Cloudflare Worker `nigina-tulips`, deployed by GitHub Actions. It serves `web/` as static files; `worker.js` only redirects http to https. Live at https://nigina.org (also `www.nigina.org` and https://nigina-tulips.site-export.workers.dev).
- `ios/`: an iPhone app that shows the same `web/` folder full screen (WKWebView, files served from the app bundle through a `nigina://` scheme so the module script and the wasm load like on the web). `ios/project.yml` is the source: `cd ios && xcodegen generate` makes `Nigina.xcodeproj` (not committed; `brew install xcodegen`). Bundle id `org.nigina.tulips`. A pre-build step runs `build.sh`, so the app always carries the current wasm. Simulator check: `xcodebuild -project Nigina.xcodeproj -scheme Nigina -destination 'platform=iOS Simulator,name=iPhone 18 Pro' -derivedDataPath <tmp> CODE_SIGNING_ALLOWED=NO build`, then launch the `.app` with the iOS Simulator tool. For TestFlight: set `DEVELOPMENT_TEAM` (Apple team id) in `project.yml`, sign into Xcode with the developer Apple ID, Product > Archive, Distribute > App Store Connect. TestFlight builds expire after 90 days, so a new build must be uploaded before then. The site and the app share one codebase: after changing `web/`, rebuild the app to ship it there too.
- `term/`: the terminal front end (crate `tulips-term`, binary `tulips`, crossterm). It compiles `src/lib.rs` in as a module (`#[path]`), calls the same exports the page does, and prints the cells as coloured text, sending only the cells that changed. Not deployed.
- `originals/lily_bouquet.html`, `originals/knight.html`: the originals. The tulips copy the lily's look (glyph ramp, 10 Hz shimmer, glow); check against it when changing the look.

The page opens on a greeting ("for nigina"); a click, tap or key press swaps it for the bouquet.

Flowers: tulips, maroon roses and coral peonies (kinds 0..2, `set_flower`). Each visit picks one at random; nothing is remembered. No red, violet or blue roses. Colours shift daily from the date (`?seed=0` is the original palette). A return visit (localStorage `nt-visits`, or `?again`) shows "welcome back." under the greeting. The hint, "welcome back." and the "something new" button are not HTML: `drawUI` in `web/main.js` writes them into the same character grid in a 3x5 block font (`BLOCK`), so they glow like the flowers; the real `<button>`s are visually hidden, for keyboard and screen readers only. The button is hit-tested on the canvas (`onButton`). It appears about 3 s after opening; pressing it, or flicking sideways anywhere on the bouquet (a swipe, `pointerup` in `web/main.js`), starts the change (`wilt` in the engine, 5.5 s): the bow comes undone, then each stem swings about the tie and falls out of sight, one by one at random moments, and a different random flower grows from bare stems. On phones there is no button and no hint: only a long, straight pull down (at least 70% of the screen height, in one go; the touch commits to vertical or not within its first 14 px, so a sideways swipe can never become a pull) starts it, on purpose; the bouquet stretches like rubber while pulled (the canvas is translated, max 14% of the height) and springs back if let go early. In the iOS app, CoreMotion (`ios/App/SiteView.swift`) calls `window.nginaMotion(gx, ax)`; `applyMotion` in `web/main.js` turns tilt and shake into a pointer drifting over the flowers when no finger is down (the simulator has no sensors: test by calling `nginaMotion` in a browser). To show the user the phone, record with `xcrun simctl io <udid> recordVideo`, shrink with ffmpeg, and SendUserFile it. There is no violet dust and there are no fireflies behind the flowers any more; `CONTRAST` (1.2), `SHADOW` and `FLOOR` in `src/lib.rs` set how defined the shapes look. The greeting uses its own clock (`opened0`) so it never returns. The greeting uses its own clock (`opened0`) so it never returns.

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
- `?flower=maroon|peony|tulips` (add `&t=9&freeze`): with no parameter the kind is random (pinned runs use tulips). All are 17 flowers. Peonies are one coral pink (a dark base or eye reads as dirt) with lighter shadows between layers, and have their own broad three-lobed leaflets (`Leaf.peony`). Peony heads are wide, so they are drawn smaller (0.70) to stay separate; wider than that they blur into one mass. To look at a moment of the wilt: load with `?t=12&flower=maroon&freeze`, then in the console `tulips.hold(); tulips.at(12); tulips.wasm.wilt(12,2); tulips.at(14)` (the change lasts 5.5 s: try 15, 16.5, 18). Check speed for each kind with `wasm.set_flower(k)` before timing `frame`. Each should read as an open rose, none half-bloomed.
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


## Widget and the note
The app and widget are named "Nigina" (`CFBundleDisplayName` in `ios/project.yml`, `configurationDisplayName` in the widget); the app icon is a warm glow on black, not a flower (made by a CoreGraphics script, like the earlier icon).
`ios/Widget/` is a WidgetKit extension (small and medium): a still picture of a bouquet (`Assets.xcassets/bouquet-*.imageset`, rendered with headless Chrome: `Google Chrome --headless=new --window-size=700,900 --virtual-time-budget=8000 --screenshot=... 'http://localhost:8765/?t=14&flower=tulips&seed=0&freeze'`, then cropped) and one line. The line comes from the site: `GET https://nigina.org/api/now` returns `{line, flower, updated}`; with nothing set, or offline, it shows a line from `hints` in `NiginaWidget.swift` (Uzbek: just "siz uchun.", always). The timeline has 8 half-hour entries that rotate the picture, unless the note names a flower.
The note is kept by the `Notes` Durable Object in `worker.js` (declared in `wrangler.toml`; the first deploy creates it, no ids needed). `POST /api/now` needs `Authorization: Bearer <WRITE_TOKEN>`; set the secret once with `npx wrangler secret put WRITE_TOKEN`. `/write` (`web/write.html`) is the phone-friendly form to send it. Anyone who knows the URL can READ the note, so keep it to things fine to be seen. Test locally with `npx wrangler dev --local --local-protocol https --port 8790 --var WRITE_TOKEN:x` and `curl -k` (plain http redirects in dev because of the custom-domain route). iOS decides when a widget actually refreshes (roughly every 15-30 min); an instant update would need a push, which needs the paid account and an APNs setup.
To see the widget in the simulator: long-press the home screen, Add Widget. Redo the pictures if the look of the flowers changes.

## The orchid (flower kind 3)
The iPhone app only: `SiteView.swift` injects `window.nginaApp = true` and `web/main.js` then shows a potted moth orchid (Phalaenopsis amabilis) instead of a bouquet; the public website never does (on localhost only, `?flower=orchid&day=N`, also `&orchid=white|pink|purple`, forces it for checking); `set_flower(3)`, `set_day(f32)`, `set_orchid(k)` in `src/lib.rs` (section "the orchid": `plant`, `orchid_flower`, `PARTS`, `pot`, `SPIKE`, `BUDS`, `DAYS`). Day 0 is 11 Dec 2026 (`PLANTED` in `web/main.js`), day 65 is 14 Feb 2027 and the last flower opens then; with no `?day` it uses the real date. No button or pull-down in this mode.
Botanical proportions (checked against Flora of China, AOS, Wikipedia): flower ~7 cm across (1 cm ~ 3 design units), very broad round petals, narrow dorsal sepal, two lanceolate lateral sepals pointing down and out, 3-lobed lip (erect red-striped side lobes, arrowhead mid-lobe with two auricles and two curling tendrils, yellow crest dotted red), short column with a white anther cap; leaves ~4:1, widest above the middle, two ranks alternating, bases clasping a hidden stem; flower stem from a leaf axil, arching, flowers on short stalks alternating sides, small tip buds; flat silvery roots with green tips. Edit the flower in `PARTS` (units of the flower radius; each piece is a start point, direction, length, half-width and two shape exponents), not with ellipses.
Growth is a pure function of the day. Two flower stems (`SPIKES`: main, tall, arching right, 6 flowers + a tip bud; second, shorter, arching left, 4 flowers + a tip bud), flowers spaced by arc length (`arc_table`, `u_at`) and leaning away from the other stem. Leaves: 4 from day 0 at 35% size growing to 100%, more at days 12, 28, 46. Stems rise days 6-34 and 14-38; buds form from `born`, swell for 22 days as pearls; each flower then BLOOMS over 3.5 days from `open[k]` (41..62): it is never scaled up: the sepals part first, the petals swing out from upright like wings, the lip unfolds last (`orchid_flower`: per-part openness `o_sep`, `o_pet`, `o_lip`, angle from -90 degrees to the final angle by the shortest way). The roots are drawn last so they sit behind the pot and leaves and never cross them. Check with headless Chrome stills (phone window 430x900, `row=3.2`, `&lapse&day=N`); frame cost about 0.5 ms.
Time-lapse: `?flower=orchid&lapse` (localhost) grows the plant from day 0 to 65 over `lapse=SECONDS` (default 66) after it opens, with "day N" drawn at the top in the block font (`BLOCK` has digits, `d`, `y`); `&day=N&freeze&t=14` pins one day for a still. To make a video: render a still per half day with headless Chrome (4 in parallel, `xargs -P4`, each with its own `--user-data-dir`), then `ffmpeg -framerate 12 -i f%03d.png -pix_fmt yuv420p -vf scale=360:-2 out.mp4`, and send it with SendUserFile.

## The app shows only the orchid, plus the letter

- `window.nginaApp` (set by `ios/App/SiteView.swift`) makes `ORCHID` true in `web/main.js`: no greeting, no "something new", the plant opens at once. The website never sets it, so nigina.org shows only bouquets. On localhost, `?flower=orchid` does the same for checking.
- The letter for Valentine's Day: `GET /api/letter` (worker.js) returns the text only once its unlock time has passed (default 2027-02-14T00:00Z), so it can be rewritten until then. `POST /api/letter` with `Authorization: Bearer <WRITE_TOKEN>` sets `{text, unlock}`; `/write` has a form for it. The app fetches it, keeps it in localStorage, dims the plant 6 s after opening and writes it out one letter at a time; a tap puts it away or brings it back. Check on localhost with `?flower=orchid&day=65&letter=words`.
- Test the Worker: `npx wrangler dev --local --local-protocol https --port 8799 --var WRITE_TOKEN:testkey`, then `curl -k`. Stop it by port afterwards.
- Phone install (team is the personal team in Xcode; do not commit the team id): `xcodegen generate`, then `xcodebuild -project Nigina.xcodeproj -scheme Nigina -destination 'id=<device udid>' -derivedDataPath <dir> -allowProvisioningUpdates DEVELOPMENT_TEAM=<team> build` (run it twice if the first fails on a missing .mobileprovision), then `xcrun devicectl device install app --device <udid> <dir>/Build/Products/Debug-iphoneos/Nigina.app` and `xcrun devicectl device process launch --device <udid> org.nigina.tulips`. List devices with `xcrun xctrace list devices`.

## The widget shows the orchid of the day

`ios/Widget/NiginaWidget.swift` picks `Widget/orchid/orchid-NN.jpg` by the day since 11 Dec 2026 (local, clamped 0 to 65) and queues the next 7 midnights, so the picture changes by itself; it re-fetches the sender's line (`/api/now`) every few hours. The 66 pictures come from `ios/render-widget.sh` (needs `python3 -m http.server 8765` in `web/`, Chrome, ffmpeg; about 2 minutes). Re-run it after any change to the orchid drawing in `src/lib.rs`, then rebuild (`./build.sh` first). Early days are framed closer so the plant fills the widget. The old bouquet imagesets in `Widget/Assets.xcassets` are unused.

## App look: 80s pixels and the New York sky
- In the app (orchid mode) `RETRO` in `web/main.js` replaces the letter glyphs with the `PIXELS` shader: solid blocks, a 22-colour palette, Bayer dither, scanlines. `?letters` (localhost) brings the letters back.
- Empty cells draw a sky (`skyAt` in the shader, `skyUniforms()` in JS): New York hour (`America/New_York`) and weather from open-meteo (no key). Try on localhost: `?weather=clear|cloudy|rain|snow|fog|storm&hour=14.5`.
- Widget pictures: `ios/render-widget.sh` (black background, no sky); icon: `preview/icon/raw06.png` cropped and scaled with `neighbor`.
- zsh does not word-split `$var`: loop over `w:h` pairs and cut with `${x%%:*}` when passing several params to Chrome.
- TestFlight: app record "Nigina" (`org.nigina.tulips`, SKU `nigina-orchid-1`) exists in App Store Connect; archive and upload not done yet.
- Window scene (app): frame + deep sill drawn in the PIXELS shader; `SILL` (0.86) is shared by `src/lib.rs` and `web/main.js`. Skyline, plane (`&plane`), sun sized to the pot, words under the sill (`sayLines()`). A street view was tried and removed (user disliked it).
- Holidays come from the phone's date (`holiday()` in `web/main.js`, same dates in `Words` in the widget): Christmas 18-26 Dec (Santa, lights), New Year 30 Dec-2 Jan (fireworks), Valentine 10-14 Feb (drifting rose petals and pink lights). Try with `?holiday=christmas|newyear|valentine`. Add new ones in both places; no app update needed for dates already in the build.
- Never put age or countdown ("n days to bloom") in any words: she must not know when it blooms.
- Widget: sizes are small and large only. Plant pictures are transparent PNGs (`render-widget.sh`, `&key` mode); sky, sill and words are drawn in SwiftUI.
- No "siz uchun" anywhere: the user does not want it.

## TestFlight (done 13 Dec 2026)
- App record id 6846827517. Keep version 1.0 and bump only `CURRENT_PROJECT_VERSION` in `ios/project.yml`, then `xcodegen generate`.
- Archive: `xcodebuild -project Nigina.xcodeproj -scheme Nigina -configuration Release -destination 'generic/platform=iOS' -archivePath $S/Nigina.xcarchive -allowProvisioningUpdates DEVELOPMENT_TEAM=72HPL9QS4Y archive` (run twice if the first fails), then `-exportArchive` with an options plist (`method app-store-connect`, `destination upload`, team 72HPL9QS4Y). Release builds have no tap-to-preview (that is `#if DEBUG` in `SiteView.swift`).
- First external build of a version needs Apple beta review (about a day) and the Test Information form. Later builds of the same version usually skip it.
- Widget has no text at all. Small: window to 66% of height, pot on a deep ledge, plant drawn AFTER the sill (else the sill hides the pot). Large: window to 86%.
- Simulator widget gotcha: after removing a widget family, chronod keeps the stale instance and fails batches. Uninstall the app, shutdown and boot the simulator, reinstall.
- Internal testing (no Apple review): invite her under Users and Access (role Marketing, access to Nigina only), she accepts the email, then add her to the internal group "Nigina" (auto distribution on) in TestFlight. Her email must be her Apple ID. Build 5 of 1.0 is the current one (15 Dec 2026: the sun and the moon never vanish); plane is now a tiny one (shader `uPlane` block in `web/main.js`).
- Sun and moon never vanish: the sun from sunrise to just after sunset (path starts inside the window), the moon the rest of the night, whatever the weather. `veil` sets how strongly they show: 1 clear, 0.6 cloudy, 0.45 fog, 0.28 rain or snow (a faint pale disc, no halo, no sunset gold), 0.2 storm. Moon phase is real (`moonPhase()` in `web/main.js`, `moonPhase(_:)` in `ios/Widget/NiginaWidget.swift`, `?moon=0..1` on localhost), drawn as a disc minus a tilted disc, never thinner than a crescent. The widget and app must stay in step: change both.
- Widget previews without a phone: compile `ios/Widget/NiginaWidget.swift` (minus `@main`) with a tiny main that renders `NiginaWidgetView` with SwiftUI `ImageRenderer`, run it with `xcrun simctl spawn <sim>`; give `Entry` any date to see any hour or moon phase.
- Rain drifts left and right with the wind (`sway` in the PIXELS shader); the widget is a still, so it does not.
- Room light: the window frame, sill and wall are multiplied by a brightness from the sky colours (`uDim` in the app shader, `Sky.roomLight` in the widget): full by day, dim at night. Keep the two formulas the same.
- Audit checklist that found real bugs: the write page must not be able to save an empty letter before it has loaded as the sender (worker returns `sender: true`); the widget's Info.plist versions must come from `$(MARKETING_VERSION)` / `$(CURRENT_PROJECT_VERSION)`; the widget has a PrivacyInfo.xcprivacy (UserDefaults, CA92.1).
- No cloud shapes (tried three styles, none fit the pixel look): weather shows as a greyed sky, no sun/moon/stars, plus rain/snow/fog/storm. No weather server either: app and widget ask open-meteo.com directly; `/api/now` stays only for the sender's note. Don't re-add either without being asked.
- The user often asks "what do you think?": answer with an opinion first and don't edit code until they say to.
- The sky's day is stretched to the real sunrise/sunset (`sunTimes()` + `skyHour()` in main.js, the same two functions in the widget): drawn 6:30 = sunrise, 18:30 = sunset, so winter evenings are short and the sunset is always gold. The window faces west (view from Queens): the sun comes in from the left in the afternoon and sets behind the skyline; the moon keeps the full arc. Weather never hides the sunset glow (`gold` in skyUniforms / Sky.init). `?hour=` and the preview scenes pass the drawn hour straight through (no stretch).
- To compare app and widget: widget harness renders (`$S/wh`), app stills via headless Chrome; the widget adds a small colour lift (end of `Sky.colour`) to match the app's glow.
- The faint violet dust and the gold climbing fireflies behind the website flowers live in `Scene::resize`/`render` in src/lib.rs (not on the orchid: it has its own sky). They were dropped by accident in the orchid commit and restored; don't remove them again.
