// Nigina's tulips: the WebGL front end.
//
// The scene is computed in Rust (tulips.wasm, built from ../src/lib.rs). Every frame it hands back
// one RGBA cell per character (colour + glyph index). The shaders here draw those cells as glyphs at
// the screen's real pixel size and add a soft glow.
//
// The page opens on a greeting; a click, a tap or a key press swaps it for the bouquet.

const canvas = document.getElementById("view");
const hint = document.getElementById("open");
const again = document.getElementById("again");
const welcome = document.getElementById("welcome");
const query = new URLSearchParams(location.search);
// For checking and screenshots: ?t=9 skips the greeting and starts 9 s into the bouquet,
// ?hi=2 starts 2 s into the greeting, and adding &freeze holds that moment.
const SKIP = query.has("t");
const START = parseFloat(query.get("t") ?? query.get("hi")) || 0;
const FROZEN = query.has("freeze");
// The colours change with the day (the local calendar day, so it turns over at her midnight), so each
// visit shows a slightly different bouquet. ?seed=3 pins one for checking; ?seed=0 is the original.
const today = new Date();
const DAY = Math.floor(Date.UTC(today.getFullYear(), today.getMonth(), today.getDate()) / 86400000);
const SEED = query.has("seed") ? (parseInt(query.get("seed"), 10) || 0) : DAY;
// Which flower she gets is random on every visit: tulips, maroon roses or coral peonies.
// ?flower=tulips|maroon|peony picks one for checking. "Something new" jumps to a different one.
const KINDS = { tulips: 0, maroon: 1, peony: 2 };
const KIND_COUNT = Object.keys(KINDS).length;
const store = {
  get(k) { try { return localStorage.getItem(k); } catch { return null; } },
  set(k, v) { try { localStorage.setItem(k, v); } catch {} },
};
const PINNED = query.has("flower") || query.has("t") || query.has("freeze");   // checking, not visiting
const visits = parseInt(store.get("nt-visits"), 10) || 0;
if (!PINNED) store.set("nt-visits", String(visits + 1));
const RETURNING = query.has("again") || (!PINNED && visits > 0);
let flower = KINDS[query.get("flower")] ?? (PINNED ? 0 : Math.floor(Math.random() * KIND_COUNT));
let flowerSet = false;
const FONT = 'Menlo, Consolas, "DejaVu Sans Mono", "Roboto Mono", "Courier New", monospace';
const GLOW = 0.6;

const VERTEX = `#version 300 es
void main() {                                       // one triangle that covers the screen
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}`;

// Cells -> glyphs. Works in whole device pixels, so every glyph lands exactly on its atlas texels.
const GLYPHS = `#version 300 es
precision highp float; precision highp int;
uniform sampler2D uCells, uAtlas;
uniform ivec2 uCell;                                // size of one character cell in pixels
uniform int uHeight;
out vec4 o;
void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  p.y = uHeight - 1 - p.y;                          // rows count from the top
  ivec2 cell = p / uCell;
  vec4 d = texelFetch(uCells, cell, 0);
  int glyph = int(d.a * 255.0 + 0.5);
  if (glyph == 0) { o = vec4(0.0); return; }
  ivec2 at = p - cell * uCell;
  float ink = texelFetch(uAtlas, ivec2(glyph * uCell.x + at.x, at.y), 0).a;
  o = vec4(d.rgb * ink, ink);
}`;

// Halve the picture, averaging a 4x4 block per pixel. Repeated, it makes the glow.
const HALVE = `#version 300 es
precision highp float;
uniform sampler2D uSrc;
uniform vec2 uTexel, uInv;
out vec4 o;
void main() {
  vec2 uv = gl_FragCoord.xy * uInv;
  o = 0.25 * (texture(uSrc, uv + uTexel * vec2(-1.0, -1.0)) + texture(uSrc, uv + uTexel * vec2(1.0, -1.0))
            + texture(uSrc, uv + uTexel * vec2(-1.0, 1.0)) + texture(uSrc, uv + uTexel * vec2(1.0, 1.0)));
}`;

// Glyphs on black, plus the blurred copy laid over them as a glow.
const FINAL = `#version 300 es
precision highp float;
uniform sampler2D uScene, uBloom;
uniform vec2 uSize;
uniform float uGlow;
uniform vec4 uWarm;                                 // the warm light: middle x, middle y (from the top), half width, half height, as fractions of the screen
uniform float uWarmAmt;                             // 0 = off, 1 = full
out vec4 o;
void main() {
  vec4 s = texelFetch(uScene, ivec2(gl_FragCoord.xy), 0);
  vec3 c = s.rgb + texture(uBloom, gl_FragCoord.xy / uSize).rgb * uGlow;
  if (uWarmAmt > 0.0) {                             // a soft candle-coloured light behind the bouquet
    vec2 uv = vec2(gl_FragCoord.x / uSize.x, 1.0 - gl_FragCoord.y / uSize.y);
    vec2 d = (uv - uWarm.xy) / uWarm.zw;
    float lit = exp(-1.4 * dot(d, d));
    float grain = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453) - 0.5;   // a little noise, so the dark gradient does not band
    c += vec3(1.0, 0.56, 0.24) * (0.20 * uWarmAmt * lit) + grain / 255.0 * uWarmAmt;
  }
  o = vec4(c, 1.0);
}`;

async function loadWasm(url) {
  try {
    return (await WebAssembly.instantiateStreaming(fetch(url), {})).instance.exports;
  } catch {                                         // e.g. a server that sends the wrong MIME type
    return (await WebAssembly.instantiate(await (await fetch(url)).arrayBuffer(), {})).instance.exports;
  }
}

const gl = canvas.getContext("webgl2", { alpha: false, antialias: false, depth: false, stencil: false, powerPreference: "high-performance" });
let wasm = null;
try { wasm = await loadWasm("tulips.wasm"); } catch (e) { console.error(e); }
if (!gl || !wasm) {
  canvas.style.display = hint.style.display = "none";
  document.getElementById("note").style.display = "grid";
  throw new Error("WebGL 2 or WebAssembly unavailable");
}

// ---------------------------------------------------------------- GL plumbing
let progs = null, cellTex = null, atlasTex = null, scene = null, blooms = [];
let W = 0, H = 0, cw = 0, ch = 0, cols = 0, rows = 0, atlasFor = "";

function program(fragment) {
  const id = gl.createProgram();
  for (const [type, src] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, fragment]]) {
    const sh = gl.createShader(type);
    gl.shaderSource(sh, src); gl.compileShader(sh);
    if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(sh));
    gl.attachShader(id, sh);
  }
  gl.linkProgram(id);
  if (!gl.getProgramParameter(id, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(id));
  const u = {};
  for (let k = 0, n = gl.getProgramParameter(id, gl.ACTIVE_UNIFORMS); k < n; k++) {
    const name = gl.getActiveUniform(id, k).name;
    u[name] = gl.getUniformLocation(id, name);
  }
  return { id, u };
}

function texture(filter) {
  const t = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, t);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filter);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, filter);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  return t;
}

function target(w, h) {                             // a texture we can draw into
  const tex = texture(gl.LINEAR);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, w, h, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
  const fb = gl.createFramebuffer();
  gl.bindFramebuffer(gl.FRAMEBUFFER, fb);
  gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, 0);
  return { tex, fb, w, h };
}

function setupGL() {                                // also runs again after the browser drops the context
  progs = { glyphs: program(GLYPHS), halve: program(HALVE), final: program(FINAL) };
  gl.bindVertexArray(gl.createVertexArray());
  gl.disable(gl.BLEND); gl.disable(gl.DEPTH_TEST);
  gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
  cellTex = atlasTex = scene = null; blooms = []; atlasFor = ""; W = H = 0;
}

// Draw every glyph once into a strip, sized so one glyph is exactly one cell of device pixels.
function buildAtlas() {
  const n = wasm.glyph_count();
  const chars = Array.from(new Uint8Array(wasm.memory.buffer, wasm.glyphs(), n), (b) => String.fromCharCode(b));
  const strip = document.createElement("canvas");
  strip.width = n * cw; strip.height = ch;
  const g = strip.getContext("2d");
  g.font = `100px ${FONT}`;
  const size = cw / (g.measureText("M").width / 100);            // font size whose advance is one cell
  g.font = `${size}px ${FONT}`;
  const m = g.measureText("Mg|@$jQ");
  const base = Math.round((ch + m.actualBoundingBoxAscent - m.actualBoundingBoxDescent) / 2);   // centre the text in the cell
  g.fillStyle = "#fff"; g.textBaseline = "alphabetic";
  chars.forEach((c, k) => {
    g.save(); g.beginPath(); g.rect(k * cw, 0, cw, ch); g.clip();
    g.fillText(c, k * cw, base);
    g.restore();
  });
  if (atlasTex) gl.deleteTexture(atlasTex);
  atlasTex = texture(gl.NEAREST);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, strip);
  atlasFor = `${cw}x${ch}`;
}

// Pick a character grid for the current canvas size and tell the engine about it.
let pixelSize = null;                               // exact device pixels of the canvas, when the browser reports them
function resize() {
  const cssW = canvas.clientWidth || innerWidth, cssH = canvas.clientHeight || innerHeight;
  const dpr = window.devicePixelRatio || 1;
  const w = Math.max(16, pixelSize ? pixelSize[0] : Math.round(cssW * dpr));
  const h = Math.max(16, pixelSize ? pixelSize[1] : Math.round(cssH * dpr));
  if (w === W && h === H) return;
  W = canvas.width = w; H = canvas.height = h;
  const scale = W / cssW;                           // device pixels per CSS pixel
  // Row height in CSS pixels: big enough that the bouquet fills the view, never so small the glyphs turn to dust.
  const fit = Math.min(cssH / 160, cssW / 150);
  const small = cssW < 600;                         // a phone: fewer, bigger characters read better and cost less
  const row = Math.min(8, Math.max(small ? 4.6 : scale >= 2 ? 3.6 : 5, fit));
  cw = Math.max(2, Math.round(row * scale / 2));
  while (Math.ceil(W / cw) * Math.ceil(H / (cw * 2)) > 150000) cw++;   // keep huge screens affordable
  ch = cw * 2;
  cols = Math.ceil(W / cw); rows = Math.ceil(H / ch);
  wasm.init(cols, rows, SEED);
  if (!flowerSet) { wasm.set_flower(flower); flowerSet = true; }   // once, after the first layout

  if (atlasFor !== `${cw}x${ch}`) buildAtlas();
  if (cellTex) gl.deleteTexture(cellTex);
  cellTex = texture(gl.NEAREST);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, cols, rows, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
  for (const t of [scene, ...blooms]) if (t) { gl.deleteTexture(t.tex); gl.deleteFramebuffer(t.fb); }
  scene = target(W, H);
  // the glow is the picture shrunk to about one pixel per character, then stretched back over itself
  blooms = (cw >= 5 ? [2, 4, 8] : [2, 4]).map((k) => target(Math.max(1, Math.ceil(W / k)), Math.max(1, Math.ceil(H / k))));
}

function bind(unit, tex, location) {
  gl.activeTexture(gl.TEXTURE0 + unit);
  gl.bindTexture(gl.TEXTURE_2D, tex);
  gl.uniform1i(location, unit);
}

function render(cells, warm) {
  gl.bindTexture(gl.TEXTURE_2D, cellTex);
  gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, cols, rows, gl.RGBA, gl.UNSIGNED_BYTE, cells);

  let p = progs.glyphs;                             // 1. characters
  gl.useProgram(p.id);
  gl.bindFramebuffer(gl.FRAMEBUFFER, scene.fb); gl.viewport(0, 0, W, H);
  bind(0, cellTex, p.u.uCells); bind(1, atlasTex, p.u.uAtlas);
  gl.uniform2i(p.u.uCell, cw, ch); gl.uniform1i(p.u.uHeight, H);
  gl.drawArrays(gl.TRIANGLES, 0, 3);

  p = progs.halve;                                  // 2. glow: keep halving
  gl.useProgram(p.id);
  let src = scene;
  for (const dst of blooms) {
    gl.bindFramebuffer(gl.FRAMEBUFFER, dst.fb); gl.viewport(0, 0, dst.w, dst.h);
    bind(0, src.tex, p.u.uSrc);
    gl.uniform2f(p.u.uTexel, 1 / src.w, 1 / src.h); gl.uniform2f(p.u.uInv, 1 / dst.w, 1 / dst.h);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    src = dst;
  }

  p = progs.final;                                  // 3. put it together on screen
  gl.useProgram(p.id);
  gl.bindFramebuffer(gl.FRAMEBUFFER, null); gl.viewport(0, 0, W, H);
  bind(0, scene.tex, p.u.uScene); bind(1, blooms[blooms.length - 1].tex, p.u.uBloom);
  gl.uniform2f(p.u.uSize, W, H);
  gl.uniform1f(p.u.uGlow, GLOW);
  gl.uniform4f(p.u.uWarm, 0.5, wasm.glow_geom(0), wasm.glow_geom(1), wasm.glow_geom(2));
  gl.uniform1f(p.u.uWarmAmt, warm);
  gl.drawArrays(gl.TRIANGLES, 0, 3);
}

// ---------------------------------------------------------------- run
const t0 = performance.now();
const clock = (now) => (FROZEN ? START : START + (now - t0) / 1000);
const pointer = { col: 0, row: 0, on: 0 };
let live = true, last = 0, cost = 4, slow = false;   // cost: milliseconds a frame takes to compute, smoothed
let opened = false, openAt = 0;
let switching = false, askAt = 3;   // askAt: seconds after opening before the "something new" line appears
const ease = (x) => { x = Math.min(1, Math.max(0, x)); return x * x * (3 - 2 * x); };

// Swap the greeting for the bouquet. `at` is the engine time the bouquet starts growing from.
function open(at) {
  if (opened || !cols) return;
  opened = true;
  openAt = at;
  wasm.open(at);
  hint.classList.add("gone");
  welcome.classList.add("gone");
  hint.blur();
}

function step(now) {                                 // compute and draw one frame
  resize();
  if (SKIP) open(0);
  const t = clock(now);
  const at = wasm.frame(t, pointer.col, pointer.row, pointer.on);
  if (opened && !again.classList.contains("show") && !switching && t - openAt > askAt) {
    again.classList.add("show");
  }
  // the warm light behind the bouquet rises slowly once it is opened, then breathes with the tulips (about 10 s)
  const warm = opened ? ease((t - openAt) / 6) * (0.94 + 0.06 * Math.sin(t * 0.63)) : 0;
  if (at) render(new Uint8Array(wasm.memory.buffer, at, cols * rows * 4), warm);
}
function loop(now) {
  requestAnimationFrame(loop);
  if (!live || now - last < (slow ? 30 : 12)) return;   // ~60 frames a second, ~30 on devices that need longer
  last = now;
  const began = performance.now();
  step(now);
  cost += (performance.now() - began - cost) * 0.1;
  slow = slow ? cost > 6 : cost > 10;
}

// ---------------------------------------------------------------- pointer: mouse, pen or finger
// The first click or tap opens the bouquet. After that the engine only wants to know where the
// pointer is: moving it across the flowers makes them sway, and nothing else.
function track(e) {
  const box = canvas.getBoundingClientRect();
  pointer.col = (e.clientX - box.left) / box.width * W / cw;
  pointer.row = (e.clientY - box.top) / box.height * H / ch;
  pointer.on = 1;
}
canvas.addEventListener("pointermove", track);
canvas.addEventListener("pointerdown", (e) => {
  track(e);
  try { canvas.setPointerCapture(e.pointerId); } catch {}
});
canvas.addEventListener("pointerup", (e) => {
  open(clock(performance.now()));
  if (e.pointerType !== "mouse") pointer.on = 0;     // a lifted finger is gone; a mouse still hovers
});
canvas.addEventListener("pointerleave", () => { pointer.on = 0; });
canvas.addEventListener("pointercancel", () => { pointer.on = 0; });
canvas.addEventListener("contextmenu", (e) => e.preventDefault());
hint.addEventListener("click", () => open(clock(performance.now())));   // also reached with Enter or Space
if (matchMedia("(pointer: coarse)").matches) hint.textContent = "tap to open";
if (SKIP) hint.classList.add("gone");

// "Welcome back.": on a return visit it appears under the greeting, above the hint.
if (RETURNING && !SKIP) welcome.classList.add("show");

// The "something new" line: always there once the bouquet has grown, on every visit. A click fades the
// picture out, swaps the flower (tulips, maroon, peonies), fades back in, and nothing is remembered: each visit starts on a random one.
const coarse = matchMedia("(pointer: coarse)").matches;
const ASK = coarse ? "tap for something new" : "click for something new";
again.textContent = ASK;
again.addEventListener("click", () => {
  if (switching) return;
  switching = true;
  again.classList.remove("show");
  canvas.style.opacity = "0";
  setTimeout(() => {
    flower = (flower + 1 + Math.floor(Math.random() * (KIND_COUNT - 1))) % KIND_COUNT;   // any other one
    wasm.set_flower(flower);
    canvas.style.opacity = "1";
    askAt = (clock(performance.now()) - openAt) + 2.5;   // the line comes back shortly
    switching = false;
  }, 700);
});

canvas.addEventListener("webglcontextlost", (e) => { e.preventDefault(); live = false; });
canvas.addEventListener("webglcontextrestored", () => { setupGL(); live = true; });
if (window.ResizeObserver) {
  const watch = new ResizeObserver(([entry]) => {
    const box = entry.devicePixelContentBoxSize && entry.devicePixelContentBoxSize[0];
    pixelSize = box ? [box.inlineSize, box.blockSize] : null;
  });
  try { watch.observe(canvas, { box: "device-pixel-content-box" }); } catch { watch.observe(canvas); }
}
setupGL();
window.tulips = { wasm, step, grid: () => ({ cols, rows, cw, ch, W, H }) };   // handy from the console
requestAnimationFrame(loop);
