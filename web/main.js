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
// The iPhone app shows a potted orchid that grows with the calendar instead of a bouquet (the app's web view sets
// window.nginaApp). The website never does; only on localhost, for checking, ?flower=orchid forces it. ?day=N shows it
// as it will be on day N (0 = the first morning, 65 = the day the last flower opens); ?orchid=white|pink|purple.
const LOCAL = location.hostname === "localhost" || location.hostname === "127.0.0.1";
const ORCHID = window.nginaApp === true || (LOCAL && query.get("flower") === "orchid");
const PLANTED = new Date(2026, 11, 11).getTime();   // the first day: 11 December 2026, so day 65 is 14 February 2027
let orchidDay = query.has("day") ? parseFloat(query.get("day")) || 0 : (Date.now() - PLANTED) / 86400000;
// ?lapse (with the orchid): a time-lapse. The plant grows from day 0 to day 65 over ?lapse=SECONDS (default 66, a day a
// second) once it is opened, and the day is written at the top. With ?day=N the lapse stands still at that day, for stills.
const LAPSE = ORCHID && query.has("lapse");
const LAPSE_SECS = parseFloat(query.get("lapse")) || 66;
let lapseDay = 0;
// The app draws the orchid as chunky 80s pixels instead of letters (?letters brings the letters back, on localhost).
const RETRO = ORCHID && !(LOCAL && query.has("letters"));
// The sky behind the app's plant follows New York: its weather (fetched from open-meteo, no key needed, nothing about
// her is sent) and its hour. ?weather=clear|cloudy|rain|snow|fog|storm and ?hour=14.5 try it on localhost.
const KEY = RETRO && LOCAL && query.has("key");     // widget pictures: plant and pot on flat magenta
const SKY = RETRO && (window.nginaApp === true || (LOCAL && (query.has("weather") || query.has("hour"))));
// Holidays come from the phone's own calendar, so none of them needs an app update. ?holiday=christmas|newyear|valentine tries one.
// Preview (only in the debug build on the sender's phone: the app sets window.nginaPreview): a tap steps through every look.
const preview = { on: false, hour: null, hol: null, plane: false, moon: null };
const HOLIDAYS = { none: 0, christmas: 1, newyear: 2, valentine: 3 };
function holiday() {
  if (preview.on) return preview.hol || 0;
  if (LOCAL && query.has("holiday")) return HOLIDAYS[query.get("holiday")] || 0;
  const d = new Date(), m = d.getMonth() + 1, day = d.getDate();
  if (m === 12 && day >= 18 && day <= 26) return 1;
  if ((m === 12 && day >= 30) || (m === 1 && day <= 2)) return 2;
  if (m === 2 && day >= 10 && day <= 14) return 3;
  return 0;
}
const sky = { code: 0, cloud: 0, wind: 0, flash: 0, bolt: 0.4 };
const WEATHER_CODES = { clear: 0, cloudy: 3, rain: 63, snow: 73, fog: 45, storm: 95 };
const orchidColour = { white: 0, pink: 1, purple: 2 }[query.get("orchid")] ?? 0;
let flower = ORCHID ? 3 : (KINDS[query.get("flower")] ?? (PINNED ? 0 : Math.floor(Math.random() * KIND_COUNT)));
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

// The retro look, for the app: no letters. Each cell becomes a solid block of a limited 80s palette, dithered with a
// fixed pattern, with a faint gap under every row like the lines of an old monitor.
const PIXELS = `#version 300 es
precision highp float; precision highp int;
uniform sampler2D uCells;
uniform ivec2 uCell;
uniform int uHeight;
uniform ivec2 uGrid;                                // cells across and down
const float SILL = 0.86;                            // as in src/lib.rs: where the pot stands
uniform float uKey;                                 // 1: pictures for the widget, with the background a flat magenta to cut out
uniform float uBolt;
uniform float uHoliday;                             // 0 none, 1 christmas, 2 new year, 3 valentine
uniform float uPlane, uPlaneDir, uPlaneY;           // a plane crossing: how far across (0..1, or -1 for none), which way, how high                                // where the lightning strikes (fraction of the width)
uniform float uSkyOn, uTime, uStars, uCloud, uRain, uSnow, uFog, uFlash, uWind, uMoonP, uDim;
uniform vec3 uTop, uHor, uSun, uMoon;               // sky colours; sun and moon: x, y (fractions of the screen), 1 if shown
out vec4 o;
const vec3 PAL[22] = vec3[22](
  vec3(0.02, 0.015, 0.03), vec3(0.12, 0.07, 0.05), vec3(0.29, 0.16, 0.09), vec3(0.55, 0.30, 0.16), vec3(0.78, 0.47, 0.24),
  vec3(0.93, 0.69, 0.41), vec3(0.99, 0.88, 0.66), vec3(0.94, 0.93, 0.91), vec3(0.67, 0.63, 0.63), vec3(0.41, 0.38, 0.42),
  vec3(0.05, 0.20, 0.11), vec3(0.09, 0.41, 0.19), vec3(0.20, 0.66, 0.28), vec3(0.55, 0.88, 0.41), vec3(0.75, 0.81, 0.31),
  vec3(0.91, 0.78, 0.19), vec3(0.78, 0.16, 0.19), vec3(0.94, 0.47, 0.59), vec3(0.55, 0.24, 0.55), vec3(0.24, 0.12, 0.31),
  vec3(0.35, 0.50, 0.25), vec3(0.62, 0.35, 0.28));
float bayer(ivec2 c) {
  int x = c.x & 3, y = c.y & 3;
  int m[16] = int[16](0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5);
  return (float(m[y * 4 + x]) + 0.5) / 16.0 - 0.5;
}
float hash(vec2 v) { return fract(sin(dot(v, vec2(127.1, 311.7))) * 43758.5453); }
// The sky behind the plant: New York's weather and hour, in chunky pixels.
vec3 skyAt(ivec2 cell) {
  vec2 q = (vec2(cell) + 0.5) / vec2(uGrid);        // 0..1 from the top left
  vec3 sky = mix(uTop, uHor, pow(q.y, 1.3));
  float lum = dot(sky, vec3(0.33));
  vec2 cf = vec2(cell);
  // stars
  float hs = hash(cf * 1.37);
  if (hs > 0.988) {
    float tw = 1.0;                                     // most stars shine steadily; a third of them blink out for under a second, every ten seconds or so, each in its own time
    if (hash(cf * 0.71 + 3.1) > 0.67) {
      float ph = fract(uTime / (7.0 + 8.0 * hash(cf * 1.9 + 5.0)) + hs * 90.0);
      tw = 1.0 - 0.75 * smoothstep(0.0, 0.03, ph) * (1.0 - smoothstep(0.03, 0.07, ph));
    }
    sky = mix(sky, vec3(0.95, 0.95, 1.0), uStars * 0.85 * tw);
  }
  // fog dims and greys the sky; the sun and the moon are drawn over it, so they still show through
  sky = mix(sky, vec3(lum * 0.6 + 0.22), uFog * 0.75);
  vec3 bare = sky;
  // the moon, with its real phase, the same size as the sun and drawn first so the sun is in front of it.
  // uMoon.z and uSun.z: how strongly each shows, 1 in a clear sky, paler behind clouds, but never gone
  if (uMoon.z > 0.0) {
    float R = 42.0 * min(float(uGrid.y) * SILL / 206.0, float(uGrid.x) * 0.5 / 146.0);
    vec2 mq = vec2((q.x - uMoon.x) * float(uGrid.x), (q.y - uMoon.y) * float(uGrid.y) * 2.0) / R;
    if (dot(mq, mq) < 1.0) {
      // a drawn moon: the disc, minus a slightly smaller disc that hides the dark side (a little tilted, like a drawing)
      float k = cos(6.2831853 * uMoonP), d = max(0.2, 0.95 - k);          // even at new moon, a thin crescent
      vec2 shade = vec2((uMoonP < 0.5 ? -1.0 : 1.0) * d, -0.2 * d);       // waxing: the right side shines; waning: the left
      bool lit = length(mq - shade) > 0.95;
      if (lit) {
        vec3 m = hash(floor(mq * 7.0) + 31.0) > 0.82 ? vec3(0.80, 0.80, 0.70) : vec3(0.93, 0.92, 0.80);  // a few grey seas
        sky = mix(bare, m, uMoon.z);
      } else sky = mix(mix(uTop, uHor, pow(q.y, 1.3)), vec3(lum * 0.6 + 0.22), uFog * 0.75);   // the dark side is not drawn: just the bare sky, so it hides the stars behind it
    }
  }
  // sun and moon: round discs in cell units (a cell is twice as tall as wide)
  vec2 dv = vec2((q.x - uSun.x) * float(uGrid.x), (q.y - uSun.y) * float(uGrid.y) * 2.0);
  float r = length(dv);
  if (uSun.z > 0.0) {
    float pot = 42.0 * min(float(uGrid.y) * SILL / 206.0, float(uGrid.x) * 0.5 / 146.0);   // half the pot's rim, in cells: the sun is as wide as the pot
    if (r < pot) sky = mix(sky, mix(vec3(0.92, 0.92, 0.88), vec3(1.0, 0.92, 0.45), uSun.z), uSun.z);   // behind thick cloud: whiter, like a sun through overcast
    else if (r < pot + 5.0) sky = mix(sky, vec3(1.0, 0.75, 0.3), 0.55 * uSun.z * uSun.z);   // the halo fades fastest behind cloud
  }
  // Christmas: Santa's sleigh crosses instead of a plane
  if (uPlane >= 0.0 && uHoliday == 1.0) {
    float px = (uPlaneDir > 0.0 ? uPlane : 1.0 - uPlane) * 1.3 - 0.15;
    float sc = max(1.0, float(uGrid.x) / 90.0);
    float u = (q.x - px) * float(uGrid.x) * uPlaneDir / sc, v = (q.y - uPlaneY) * float(uGrid.y) / sc;
    if (u > -17.0 && u < -6.0 && v > -0.2 && v < 1.0) sky = vec3(0.85, 0.12, 0.14);               // the sleigh
    if (u > -16.0 && u < -5.0 && v >= 1.0 && v < 1.5) sky = vec3(0.95, 0.78, 0.25);               // its runner
    if (u > -13.0 && u < -10.0 && v > -1.2 && v <= -0.2) sky = u > -11.5 ? vec3(0.96, 0.82, 0.7) : vec3(0.85, 0.12, 0.14);   // Santa
    if (u > -6.0 && u < 0.0 && v > 0.1 && v < 0.5) sky = vec3(0.95, 0.78, 0.25);                  // the reins
    for (int k = 0; k < 3; k++) {
      float x0 = float(k) * 5.5;
      if (u > x0 && u < x0 + 4.0 && v > -0.2 && v < 0.9) sky = vec3(0.42, 0.25, 0.14);            // a reindeer
      if (u > x0 + 3.0 && u < x0 + 5.0 && v > -1.0 && v <= -0.2 && fract(u * 1.5) < 0.6) sky = vec3(0.42, 0.25, 0.14);   // its antlers
    }
    if (u > 16.0 && u < 17.5 && v > -0.2 && v < 0.6) sky = vec3(1.0, 0.1, 0.1);                   // a red nose
    if (u < -18.0 && u > -60.0 && v > 0.2 && v < 0.9 && fract(u * 0.4 + uTime * 3.0) < 0.5) sky = mix(sky, vec3(1.0, 0.9, 0.5), 0.8);   // sparkles behind
  } else
  if (uPlane >= 0.0) {
    float px = (uPlaneDir > 0.0 ? uPlane : 1.0 - uPlane) * 1.3 - 0.15;
    vec2 d = vec2((q.x - px) * float(uGrid.x), (q.y - uPlaneY) * float(uGrid.y)) * vec2(1.0, 1.0);
    float k = uPlaneDir;                                  // k: the way it faces
    float scale = max(1.0, float(uGrid.x) / 150.0);       // a tiny, faraway plane: about nine cells long
    float u = d.x * k / scale, v = d.y / scale;           // along the body, nose at +u
    bool body = u > -4.5 && u < 4.5 && v > -0.5 && v < 0.5;
    bool wing = u > -1.5 && u < 1.5 && v >= 0.5 && v < 1.5;
    bool fin = u > -4.5 && u < -3.0 && v > -1.5 && v <= -0.5;
    if (uStars > 0.0) {
      if (body || wing || fin) sky = mix(sky, vec3(0.34, 0.38, 0.56), 0.9);                            // dim in the moonlight
      if (body && fract(uTime * 1.5) < 0.5 && u < -1.5) sky = vec3(1.0, 0.2, 0.2);                       // a blinking red light
      else if (wing && fract(uTime * 1.1 + 0.4) < 0.5) sky = vec3(0.4, 1.0, 0.5);
    } else {
      if (body || wing || fin) sky = vec3(0.97, 0.97, 1.0);
      else if (u < -5.0 && u > -22.0 && v > -0.5 && v < 0.5 && uCloud < 0.9) sky = mix(sky, vec3(1.0), 0.5 * (1.0 + (u + 5.0) / 17.0));   // a short trail
    }
  }
  if (uHoliday == 2.0) {                            // New Year: fireworks, one burst after another
    float sc = max(1.0, float(uGrid.x) / 100.0);
    for (int k = 0; k < 3; k++) {
      float cyc = uTime / 3.4 + float(k) * 0.37, id = floor(cyc), ph = fract(cyc);
      vec2 ce = vec2(0.18 + 0.64 * hash(vec2(id, float(k))), 0.10 + 0.30 * hash(vec2(id, float(k) + 9.0)));
      vec2 dd = vec2((q.x - ce.x) * float(uGrid.x), (q.y - ce.y) * float(uGrid.y) * 2.0) / sc;
      float rr = length(dd), r0 = ph * 26.0;
      float ang = atan(dd.y, dd.x);
      if (ph < 0.95 && abs(rr - r0) < 1.1 && fract(ang * 2.2) < 0.45) {
        float hue = hash(vec2(id, 3.0 + float(k)));
        sky = hue < 0.33 ? vec3(1.0, 0.85, 0.3) : hue < 0.66 ? vec3(1.0, 0.4, 0.6) : vec3(0.5, 0.9, 1.0);
        sky *= 1.0 - ph * 0.6;
      }
      if (ph < 0.12 && rr < 3.0) sky = vec3(1.0);
    }
  }
  if (uHoliday == 3.0) {                            // Valentine's: rose petals drifting down
    vec2 f = vec2(cf.x + floor(3.0 * sin(uTime * 0.5 + cf.y * 0.08)), cf.y - floor(uTime * 4.0));
    vec2 g = floor(f * vec2(0.5, 0.4));
    if (hash(g) > 0.955) sky = mix(vec3(1.0, 0.5, 0.65), vec3(0.8, 0.1, 0.28), hash(g + 2.0));
  }
  // the New York skyline across the water: far towers (the Empire State and One World Trade among them) and a nearer, lower row
  if (uSkyOn > 0.5) {
    float x = q.x, y = q.y, cols = float(uGrid.x);
    float bi = floor(x * cols / 6.0);
    float far = 0.075 + 0.11 * hash(vec2(bi, 1.0)) + 0.05 * step(0.8, hash(vec2(bi, 2.0)));
    float dxe = abs(x - 0.27), dxw = abs(x - 0.74);
    far = max(far, dxe < 0.055 ? 0.20 : 0.0);  far = max(far, dxe < 0.036 ? 0.25 : 0.0);  far = max(far, dxe < 0.018 ? 0.29 : 0.0);  far = max(far, dxe < 0.004 ? 0.37 : 0.0);
    far = max(far, dxw < 0.020 ? 0.30 : 0.0);  far = max(far, dxw < 0.0045 ? 0.42 : 0.0);
    float ni = floor(x * cols / 9.0);
    float near = 0.035 + 0.045 * hash(vec2(ni, 5.0));
    float base = SILL;
    vec3 hazeC = mix(uHor, vec3(lum), 0.35);
    float nightK = step(0.01, uStars);
    if (y > base - far && y < base) {
      vec3 b = mix(hazeC, vec3(0.05, 0.06, 0.12), 0.62) * (1.0 - 0.7 * nightK);
      ivec2 g3 = cell / 3;                                                             // windows: a lit one now and then, at night
      if (nightK > 0.0 && hash(vec2(g3)) > 0.78 && (cell.x % 3) != 2 && (cell.y % 3) != 2) b = vec3(1.0, 0.82, 0.42);
      sky = b;
    }
    if (y > base - near && y < base) sky = mix(hazeC, vec3(0.03, 0.03, 0.07), 0.82) * (1.0 - 0.8 * nightK);
  }
  // rain: two layers of thin slanted streaks, a faint slow one far away and a brighter, longer, faster one near
  if (uRain > 0.0) {
    // the wind pushes the whole shower to the right and the left, slowly, with a quicker flutter on top
    float sway = (9.0 * sin(uTime * 0.35) + 3.5 * sin(uTime * 0.9 + 1.7)) * (0.4 + uWind);
    float lean = 0.18 + 0.2 * uWind;                                                  // how far the drops slant
    for (int L = 0; L < 2; L++) {
      float near = float(L);
      float col = floor(float(cell.x) + sway * (0.6 + 0.4 * near) + cf.y * lean) + 57.0 * near;
      if (hash(vec2(col, 3.0)) < uRain * mix(0.26, 0.11, near)) {
        float freq = mix(0.08, 0.035, near);
        float ph = fract(cf.y * freq - uTime * mix(2.0, 1.8, near) * (1.0 + 0.4 * hash(vec2(col, 9.0))) + hash(vec2(col, 5.0)));
        if (ph < mix(0.34, 0.28, near)) sky = mix(sky, mix(vec3(0.5, 0.6, 0.92), vec3(0.78, 0.86, 1.0), near), mix(0.5, 0.9, near));
      }
    }
  }
  // snow: flakes that fall and sway, one cell at a time
  if (uSnow > 0.0) {
    vec2 f = floor(vec2(cf.x + floor(2.0 * sin(uTime * 0.7 + cf.y * 0.1)), cf.y - floor(uTime * 3.0)) * vec2(0.5, 0.34));
    if (hash(f) > 1.0 - 0.03 * uSnow) sky = vec3(0.96, 0.97, 1.0);
  }
  if (uFlash > 0.45) {                              // the bolt: a jagged line down from the clouds, brightest at the first flash
    float bx = uBolt * float(uGrid.x) + floor((hash(vec2(floor(cf.y / 4.0), 7.0)) - 0.5) * 7.0) + cf.y * 0.25;
    if (abs(cf.x - bx) < 1.6 && q.y < 0.62) sky = vec3(1.0, 1.0, 0.85);
  }
  sky += uFlash * 0.45;
  return sky;
}

void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  p.y = uHeight - 1 - p.y;
  ivec2 cell = p / uCell;
  vec4 d = texelFetch(uCells, cell, 0);
  float fy = (float(cell.y) + 0.5) / float(uGrid.y), fx = (float(cell.x) + 0.5) / float(uGrid.x);
  bool plant = int(d.a * 255.0 + 0.5) != 0;
  float line = float(p.y - cell.y * uCell.y) / float(uCell.y) > 0.84 ? 0.85 : 1.0;
  float cellH = 1.0 / float(uGrid.y);
  if (uKey > 0.5 && !plant) { o = vec4(1.0, 0.0, 1.0, 1.0); return; }
  vec3 back;                                        // what is behind a plant cell, or the whole cell if empty
  bool glow = false;                                // sky glass and fairy lights shine by themselves; wood, sill and wall are lit by the room (uDim)
  if (uSkyOn < 0.5) back = vec3(0.0);
  else if (fy < SILL - cellH * 3.0) {               // the window: sky, in a painted wooden frame with a bevel
    float cw1 = 1.0 / float(uGrid.x);
    float side = min(fx, 1.0 - fx), topd = fy;
    float fw = 0.07, ft = 0.045;                    // frame: 7% of the width at the sides, 4.5% of the height on top
    float inner = min(side - fw, topd - ft);        // distance inside the frame's inner edge (negative: on the frame)
    if (inner < 0.0) {
      vec3 wood = vec3(0.62, 0.43, 0.26) * (0.92 + 0.08 * hash(vec2(cell.y / 2, 3.0)));
      if (min(side, topd) < cw1 * 2.5) wood = vec3(0.82, 0.62, 0.40);          // the lit outer edge
      else if (inner > -cw1 * 3.0) wood = vec3(0.30, 0.18, 0.10);              // the shadowed lip where the glass sits
      else if (inner > -cw1 * 4.5) wood = vec3(0.45, 0.30, 0.18);
      if ((uHoliday == 1.0 || uHoliday == 3.0) && inner > -cw1 * 3.0 && (cell.x + cell.y) % 7 == 0) {                     // fairy lights along the glass
        float k = mod(float(cell.x / 7 + cell.y / 7), 4.0);
        vec3 bulb = uHoliday == 3.0 ? (k < 2.0 ? vec3(1.0, 0.25, 0.4) : k < 3.0 ? vec3(1.0, 0.7, 0.8) : vec3(1.0, 0.95, 0.9)) : k < 1.0 ? vec3(1.0, 0.2, 0.2) : k < 2.0 ? vec3(0.3, 1.0, 0.4) : k < 3.0 ? vec3(1.0, 0.85, 0.3) : vec3(0.4, 0.6, 1.0);
        wood = bulb * (0.55 + 0.45 * step(0.5, fract(uTime * 0.8 + k * 0.25)));
        glow = true;
      }
      back = wood;
    } else { back = skyAt(cell) * (inner < cw1 * 3.0 ? 0.85 : 1.0); glow = true; }
  } else if (fy < SILL + cellH * 2.0) {             // the top of the sill: a deep ledge, lit by the sky, jutting out past the frame
    float depth = (fy - (SILL - cellH * 3.0)) / (cellH * 5.0);
    back = mix(vec3(0.93, 0.80, 0.60), vec3(0.78, 0.63, 0.43), depth) * (0.80 + 0.20 * skyAt(ivec2(cell.x, 2)).b);
  } else if (fy < SILL + cellH * 4.0) back = vec3(0.90, 0.76, 0.54);                                                   // its lit front lip
  else if (fy < SILL + cellH * 9.0) back = mix(vec3(0.66, 0.50, 0.32), vec3(0.50, 0.36, 0.22), (fy - SILL - cellH * 4.0) / (cellH * 5.0));   // its front face
  else if (fy < SILL + cellH * 11.0) back = vec3(0.09, 0.05, 0.04);                                                    // the shadow under it
  else if (fy < SILL + cellH * 14.0) back = vec3(0.40, 0.28, 0.18);                                                    // the apron board under the ledge
  else back = mix(vec3(0.17, 0.11, 0.12), vec3(0.07, 0.05, 0.07), (fy - SILL) / (1.0 - SILL)) + vec3(0.0, 0.0, 0.0) * hash(vec2(cell));   // the wall below
  if (!glow) back *= uDim;
  if (!plant) {
    if (uSkyOn < 0.5) { o = vec4(0.0); return; }
    vec3 sk = floor(back * 7.0 + bayer(cell) + 0.5) / 7.0;      // posterised, dithered: bands like an old screen
    o = vec4(clamp(sk, 0.0, 1.0) * line, 1.0);
    return;
  }
  vec3 c = d.rgb * 0.86 + bayer(cell) * 0.14;
  if (uSkyOn > 0.5 && uKey < 0.5) c *= mix(0.78, 1.0, clamp((uDim - 0.3) / 0.6, 0.0, 1.0));   // the plant is a little darker in a dark room
  vec3 best = PAL[0]; float bd = 9.0;
  for (int i = 0; i < 22; i++) {
    vec3 e = c - PAL[i];
    float dd = dot(e, e);
    if (dd < bd) { bd = dd; best = PAL[i]; }
  }
  float lum = dot(d.rgb, vec3(0.33, 0.5, 0.17));
  float see = uSkyOn > 0.5 && uKey < 0.5 ? mix(0.62, 1.0, smoothstep(0.05, 0.55, lum)) : 1.0;   // dim parts are a little see-through, bright petals solid
  o = vec4(mix(back, best, see) * line, 1.0);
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
uniform float uFilm;                                // the retro app look: vignette and film grain
out vec4 o;
void main() {
  vec2 frag = gl_FragCoord.xy;
  if (uFilm > 0.0) frag = clamp(frag, vec2(0.0), uSize - 1.0);
  vec4 s = texelFetch(uScene, ivec2(frag), 0);
  vec3 c = s.rgb + texture(uBloom, frag / uSize).rgb * uGlow;
  if (uFilm > 0.0) {
    vec3 soft = texture(uBloom, frag / uSize).rgb;
    c = mix(c, soft * 1.6, 0.16 * uFilm);           // the glow blends neighbouring pixels together
    float tri = mod(floor(frag.x), 3.0);            // phosphor stripes: red, green, blue
    c *= vec3(0.90) + 0.10 * vec3(tri < 1.0 ? 1.6 : 0.7, (tri >= 1.0 && tri < 2.0) ? 1.6 : 0.7, tri >= 2.0 ? 1.6 : 0.7) * 0.9;
  }
  if (uWarmAmt > 0.0) {                             // a soft candle-coloured light behind the bouquet
    vec2 uv = vec2(gl_FragCoord.x / uSize.x, 1.0 - gl_FragCoord.y / uSize.y);
    vec2 d = (uv - uWarm.xy) / uWarm.zw;
    float lit = exp(-1.4 * dot(d, d));
    float grain = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453) - 0.5;   // a little noise, so the dark gradient does not band
    c += vec3(1.0, 0.56, 0.24) * (0.20 * uWarmAmt * lit) + grain / 255.0 * uWarmAmt;
  }
  if (uFilm > 0.0) {
    vec2 uv = gl_FragCoord.xy / uSize - 0.5;
    c *= (1.0 - uFilm * 0.12 * dot(uv, uv));
    c += (fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453) - 0.5) * 0.05 * uFilm;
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
let W = 0, H = 0, cw = 0, ch = 0, cols = 0, rows = 0, atlasFor = "", glyphChars = [];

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
  progs = { glyphs: program(RETRO ? PIXELS : GLYPHS), halve: program(HALVE), final: program(FINAL) };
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
  glyphChars = chars;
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
  const small = cssW < 600;                         // a phone: smaller characters, or the flowers blur into one mass
  const row = query.has("row") ? +query.get("row") : RETRO ? Math.max(3.4, Math.min(5, cssH / 250)) : Math.min(8, Math.max(small ? 3.2 : scale >= 2 ? 3.6 : 5, fit));   // ?row=N sets the character height in CSS px, to compare
  cw = Math.max(2, Math.round(row * scale / 2));
  while (Math.ceil(W / cw) * Math.ceil(H / (cw * 2)) > 150000) cw++;   // keep huge screens affordable
  ch = cw * 2;
  cols = Math.ceil(W / cw); rows = Math.ceil(H / ch);
  wasm.init(cols, rows, SEED);
  if (!flowerSet) { wasm.set_flower(flower); if (ORCHID) { wasm.set_orchid(orchidColour); wasm.set_day(orchidDay); } flowerSet = true; }   // once, after the first layout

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
  gl.uniform1f(p.u.uKey, KEY ? 1 : 0);
  if (SKY) skyUniforms(p, skyT);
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
  gl.uniform1f(p.u.uGlow, KEY ? 0 : RETRO ? 0.5 : GLOW);
  gl.uniform1f(p.u.uFilm, RETRO && !KEY ? 1 : 0);
  gl.uniform4f(p.u.uWarm, 0.5, wasm.glow_geom(0), wasm.glow_geom(1), wasm.glow_geom(2));
  gl.uniform1f(p.u.uWarmAmt, warm);
  gl.drawArrays(gl.TRIANGLES, 0, 3);
}


// ---------------------------------------------------------------- the interface, drawn as characters
// The hint, "welcome back." and the button are not HTML: they are written into the same grid of
// character cells as the flowers (in a 3x5 block font), so they glow, bloom and scale like everything
// else. The real <button>s stay in the page, hidden, for the keyboard and screen readers.
const BLOCK = {
  a: [".#.", "#.#", "###", "#.#", "#.#"], b: ["##.", "#.#", "##.", "#.#", "##."], c: [".##", "#..", "#..", "#..", ".##"],
  e: ["###", "#..", "##.", "#..", "###"], f: ["###", "#..", "##.", "#..", "#.."], g: [".##", "#..", "#.#", "#.#", ".##"],
  h: ["#.#", "#.#", "###", "#.#", "#.#"], i: ["###", ".#.", ".#.", ".#.", "###"], k: ["#.#", "#.#", "##.", "#.#", "#.#"],
  l: ["#..", "#..", "#..", "#..", "###"], m: ["#...#", "##.##", "#.#.#", "#...#", "#...#"], n: ["##.", "#.#", "#.#", "#.#", "#.#"],
  o: [".#.", "#.#", "#.#", "#.#", ".#."], p: ["##.", "#.#", "##.", "#..", "#.."], r: ["##.", "#.#", "##.", "#.#", "#.#"],
  s: [".##", "#..", ".#.", "..#", "##."], t: ["###", ".#.", ".#.", ".#.", ".#."], w: ["#...#", "#...#", "#.#.#", "##.##", "#...#"],
  d: ["##.", "#.#", "#.#", "#.#", "##."], y: ["#.#", "#.#", ".#.", ".#.", ".#."],
  0: ["###", "#.#", "#.#", "#.#", "###"], 1: [".#.", "##.", ".#.", ".#.", "###"], 2: ["###", "..#", "###", "#..", "###"],
  3: ["###", "..#", "###", "..#", "###"], 4: ["#.#", "#.#", "###", "..#", "..#"], 5: ["###", "#..", "###", "..#", "###"],
  6: ["###", "#..", "###", "#.#", "###"], 7: ["###", "..#", "..#", ".#.", ".#."], 8: ["###", "#.#", "###", "#.#", "###"],
  9: ["###", "#.#", "###", "..#", "###"],
  ".": [".", ".", ".", ".", "#"], " ": ["..", "..", "..", "..", ".."],
};
// one block pixel is k rows tall and 2k columns wide (cells are twice as tall as wide), so letters keep their proportions
let k = 1;
const textWidth = (text) => [...text].reduce((w, c) => w + (BLOCK[c][0].length + 1) * 2 * k, -2 * k);
const CREAM = [1.0, 0.93, 0.78];
const probe = document.createElement("div");       // reads the home-bar inset in pixels
probe.style.cssText = "position:fixed;visibility:hidden;padding-bottom:env(safe-area-inset-bottom)";
document.body.append(probe);
const ui = { hint: 0, welcome: 0, again: 0, button: null, last: 0 };

function put(cells, c, r, glyph, col, a) {
  if (c < 0 || r < 0 || c >= cols || r >= rows) return;
  const o = (r * cols + c) * 4;
  cells[o] = Math.min(255, col[0] * 255 * a); cells[o + 1] = Math.min(255, col[1] * 255 * a); cells[o + 2] = Math.min(255, col[2] * 255 * a);
  cells[o + 3] = glyph;
}
function text(cells, str, c0, r0, a, beat) {       // block letters, each lit cell a dense glyph that shimmers like the flowers
  const dense = glyphChars.length - 9;
  let c = c0;
  for (const ch of str) {
    const g = BLOCK[ch];
    for (let y = 0; y < 5 * k; y++) for (let x = 0; x < g[0].length * 2 * k; x++) {
      if (g[(y / k) | 0][(x / (2 * k)) | 0] === "#") put(cells, c + x, r0 + y, dense + ((r0 + y) * 31 + (c + x) * 17 + beat) % 9, CREAM, a);
    }
    c += (g[0].length + 1) * 2 * k;
  }
}
function box(cells, c0, r0, w, h, a) {             // a clear, outlined panel: the cells behind it are blanked
  for (let r = r0; r < r0 + h; r++) for (let c = c0; c < c0 + w; c++) {
    const edge = r === r0 || r === r0 + h - 1, side = c === c0 || c === c0 + w - 1;
    const g = edge && side ? "+" : edge ? "-" : side ? "|" : null;
    if (g) put(cells, c, r, glyphChars.indexOf(g), CREAM, a * 0.8);
    else if (c >= 0 && r >= 0 && c < cols && r < rows) cells[(r * cols + c) * 4 + 3] = 0;
  }
}
function drawUI(cells, t, dt) {
  const beat = Math.floor(t * 10), rate = Math.min(1, dt * 3);
  const css = (canvas.clientHeight || innerHeight) / rows;     // CSS pixels per cell row
  k = Math.max(1, Math.round((coarse ? 14 : 13) / css / 5));   // letters about 15-17 CSS pixels tall
  const want = (a, to) => a + (to - a) * rate;
  // the hint under the greeting; "welcome back." above it on a return visit
  ui.hint = want(ui.hint, !opened && t > 3 ? 0.55 + 0.25 * Math.sin(t * 2.4) : 0);
  ui.welcome = want(ui.welcome, !opened && RETURNING && !SKIP && t > 3.2 ? 0.9 : 0);
  const portrait = innerHeight > innerWidth;
  if (ui.welcome > 0.02) { const s = "welcome back."; text(cells, s, (cols - textWidth(s)) >> 1, Math.round(rows * (portrait ? 0.735 : 0.68)), ui.welcome, beat); }
  if (ui.hint > 0.02) { const s = coarse ? "tap to open" : "click to open"; text(cells, s, (cols - textWidth(s)) >> 1, Math.round(rows * (portrait ? 0.79 : 0.75)), ui.hint, beat); }
  if (LAPSE && opened) { const s = "day " + Math.floor(lapseDay + 1e-6); text(cells, s, (cols - textWidth(s)) >> 1, Math.round(rows * 0.05), 0.85, beat); }
  // the button
  ui.again = want(ui.again, again.classList.contains("show") ? 1 : 0);
  ui.button = null;
  if (ui.again > 0.02 && !coarse) {                 // phones get no button: the flick is meant to be found
    const s = "something new", w = textWidth(s) + 10 * k, h = 9 * k;
    const inset = parseFloat(getComputedStyle(probe).paddingBottom) || 0;
    const c0 = (cols - w) >> 1, r0 = rows - h - Math.ceil((22 + inset) / css);
    box(cells, c0, r0, w, h, document.activeElement === again ? 1.4 : ui.again);
    text(cells, s, c0 + 5 * k, r0 + 2 * k, ui.again * (0.85 + 0.15 * Math.sin(t * 2.4)), beat);
    ui.button = { c0: c0 - 6, r0: r0 - 2, c1: c0 + w + 6, r1: r0 + h + 2 };   // a generous target for a thumb
  }
}

// ---------------------------------------------------------------- run
const t0 = performance.now();
const clock = (now) => (FROZEN ? START : START + (now - t0) / 1000);
const pointer = { col: 0, row: 0, on: 0 };
let skyT = 0;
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
  if (SKIP || ORCHID) open(0);                       // the app has no greeting: the plant is simply there
  const t = clock(now);
  applyMotion();
  applyWind(t);
  if (ORCHID) letterTick(t);
  if (LAPSE && opened) {
    lapseDay = query.has("day") ? orchidDay : Math.min(65, Math.max(0, (t - openAt - 1.5) / LAPSE_SECS * 65));
    wasm.set_day(lapseDay);
  }
  const at = wasm.frame(t, pointer.col, pointer.row, pointer.on);
  if (switching && !wasm.busy()) {                  // the new bouquet has started to grow: the button returns shortly
    switching = false;
    askAt = t - openAt + 3;
  }
  if (!ORCHID && opened && !again.classList.contains("show") && !switching && t - openAt > askAt) {
    again.classList.add("show");
  }
  // the warm light behind the bouquet rises slowly once it is opened, then breathes with the tulips (about 10 s)
  const warm = RETRO ? 0 : opened ? ease((t - openAt) / 6) * (0.94 + 0.06 * Math.sin(t * 0.63)) : 0;
  if (at) {
    const cells = new Uint8Array(wasm.memory.buffer, at, cols * rows * 4);
    const dt = ui.last ? Math.min(0.1, (now - ui.last) / 1000) : 0.016;
    ui.last = now;
    drawUI(cells, t, dt);
    skyT = t;
    render(cells, warm);
  }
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
  canvas.style.cursor = onButton(e) ? "pointer" : "";
}
canvas.addEventListener("pointermove", track);
// The pull: a finger dragging the bouquet down. It stretches like rubber, never leaving the screen, and only a pull
// of most of the screen's height counts.
const pull = { y: 0, axis: "" };   // axis: which way this touch has committed to, "v" (a pull) or "h" (anything else)
canvas.addEventListener("pointermove", (e) => {
  if (!down || e.pointerType === "mouse" || !opened || switching || !again.classList.contains("show")) return;
  const dy = e.clientY - down.y, dx = e.clientX - down.x;
  if (!pull.axis && Math.hypot(dx, dy) > 14) pull.axis = dy > 0 && dy > 2.5 * Math.abs(dx) ? "v" : "h";   // decided once, in the first few pixels
  if (pull.axis !== "v") return;                       // a sideways or upward start never becomes a pull, however the finger wanders after
  if (dy < 0) { pull.y = 0; return; }
  pull.y = dy;
  const give = innerHeight * 0.14 * (1 - Math.exp(-dy / (innerHeight * 0.28)));   // the harder it goes, the less it moves
  canvas.style.transition = "none";
  canvas.style.transform = `translateY(${give}px)`;
});
// The iPhone app reports how the phone leans and moves (see ios/App/SiteView.swift). Without a finger on
// the screen, that becomes a pointer drifting across the flowers: tilting leans the bouquet, a shake is a gust.
const motion = { at: 0, gx: 0, ax: 0, col: 0, touching: false };
window.nginaMotion = (gx, ax) => { if (!motion.at) motion.col = cols / 2; motion.at = performance.now(); motion.gx = gx; motion.ax = ax; };
// Windy weather in New York makes the plant sway on its own: a slow gust that comes and goes.
let windy = false;
function applyWind(t) {
  if (!SKY || motion.touching || performance.now() - motion.at < 800 || !cols) return;
  const code = sky.code, strong = (code >= 95 ? 0.9 : 0) + (code >= 61 ? 0.2 : 0);
  const w = Math.min(1.6, sky.wind + strong);
  if (w < 0.2) { if (windy) { windy = false; pointer.on = 0; } return; }
  windy = true;
  const gust = Math.sin(t * 0.9) + 0.6 * Math.sin(t * 2.3 + 1) + 0.3 * Math.sin(t * 0.31);
  pointer.col = cols / 2 + gust * cols * 0.10 * w;
  pointer.row = rows * 0.35;
  pointer.on = 1;
}
function applyMotion() {
  if (performance.now() - motion.at > 400 || motion.touching || !cols) return;
  const want = cols / 2 + motion.gx * cols * 0.1 + motion.ax * cols * 0.25;   // a gentle sway: only a firm tilt or shake moves it much
  motion.col += (want - motion.col) * 0.15;
  pointer.col = motion.col;
  pointer.row = rows * 0.35;
  pointer.on = 1;
}
let down = null;                                      // where the press began, to tell a swipe from a tap
canvas.addEventListener("pointerdown", (e) => {
  down = { x: e.clientX, y: e.clientY, t: performance.now() };
  motion.touching = true;
  track(e);
  try { canvas.setPointerCapture(e.pointerId); } catch {}
});
const onButton = (e) => {                            // is the pointer over the drawn button?
  const b = ui.button;
  if (!b || ui.again < 0.5) return false;
  const box = canvas.getBoundingClientRect();
  const c = (e.clientX - box.left) / box.width * cols, r = (e.clientY - box.top) / box.height * rows;
  return c >= b.c0 && c <= b.c1 && r >= b.r0 && r <= b.r1;
};
canvas.addEventListener("pointerup", (e) => {
  const d = down; down = null;
  motion.touching = false;
  // Not advertised, and not easy: the bouquet has to be pulled down the whole way, firmly, in one go.
  // Let go early and it springs back; a casual drag or tap never does it.
  const pulled = pull.axis === "v" && pull.y >= innerHeight * 0.7;
  const wasPulling = pull.y > 12;
  pull.y = 0; pull.axis = "";
  canvas.style.transition = "transform .55s cubic-bezier(.2,1.4,.4,1), opacity 1.6s";
  canvas.style.transform = "";
  if (pulled) somethingNew();                        // all the way down: let this bouquet go and find another
  else if (wasPulling) { /* it just springs back */ }
  else if (onButton(e)) somethingNew();
  else {
    open(clock(performance.now()));
    if (window.nginaPreview) cycleVariant();
    else if (ORCHID && letter.text) setLetter(!letter.on, clock(performance.now()));   // a tap puts the letter away, or brings it back
  }
  if (e.pointerType !== "mouse") pointer.on = 0;     // a lifted finger is gone; a mouse still hovers
});
canvas.addEventListener("pointerleave", () => { pointer.on = 0; });
canvas.addEventListener("pointercancel", () => { pointer.on = 0; motion.touching = false; pull.y = 0; pull.axis = ""; canvas.style.transform = ""; });
canvas.addEventListener("contextmenu", (e) => e.preventDefault());
hint.addEventListener("click", () => open(clock(performance.now())));   // also reached with Enter or Space
if (matchMedia("(pointer: coarse)").matches) hint.textContent = "tap to open";
if (SKIP) hint.classList.add("gone");

// "Welcome back.": on a return visit it appears under the greeting, above the hint.
if (RETURNING && !SKIP && !ORCHID) welcome.classList.add("show");

// The "something new" button: always there once the bouquet has grown, on every visit. A click makes the
// bouquet droop and fall away, then a different flower (tulips, maroon roses, peonies) grows from bare
// stems. Nothing is remembered: each visit starts on a random one.
const coarse = matchMedia("(pointer: coarse)").matches;
const ASK = coarse ? "tap for something new" : "click for something new";
again.textContent = ASK;
const somethingNew = () => {
  if (switching || !again.classList.contains("show")) return;
  switching = true;
  again.classList.remove("show");
  flower = (flower + 1 + Math.floor(Math.random() * (KIND_COUNT - 1))) % KIND_COUNT;   // any other one
  wasm.wilt(clock(performance.now()), flower);
};
again.addEventListener("click", somethingNew);   // keyboard, screen readers; a pointer press on the drawn button lands in pointerup below

canvas.addEventListener("webglcontextlost", (e) => { e.preventDefault(); live = false; });
canvas.addEventListener("webglcontextrestored", () => { setupGL(); live = true; });
if (window.ResizeObserver) {
  const watch = new ResizeObserver(([entry]) => {
    const box = entry.devicePixelContentBoxSize && entry.devicePixelContentBoxSize[0];
    pixelSize = box ? [box.inlineSize, box.blockSize] : null;
  });
  try { watch.observe(canvas, { box: "device-pixel-content-box" }); } catch { watch.observe(canvas); }
}

// ---------------------------------------------------------------- the letter (the app only)
// At the end of the growing, on Valentine's Day, the app shows a letter: the plant dims and the words are written out
// one by one. The words live on the server (see worker.js), set from /write, which only hands them out once their
// unlock time has passed, so they can change until then. Kept on the phone afterwards, so it reads offline. A tap
// puts it away and brings it back. ?letter=words shows a letter on localhost, for checking.
const letterBox = document.getElementById("letter"), letterText = document.getElementById("letter-text");
const letter = { text: "", on: false, auto: false, from: 0, shown: -1 };
const seenText = store.get("nt-letter-seen");
async function loadLetter() {
  if (LOCAL && query.has("letter")) { letter.text = query.get("letter"); return; }
  letter.text = store.get("nt-letter") || "";
  try {
    const r = await fetch("https://nigina.org/api/letter", { cache: "no-store" });
    if (!r.ok) return;
    const j = await r.json();
    letter.text = typeof j.text === "string" ? j.text : "";
    store.set("nt-letter", letter.text);
  } catch { /* offline: whatever was kept stays */ }
}
// ---------------------------------------------------------------- the sky
/// Where the moon is in its month: 0 new, 0.25 first quarter, 0.5 full, 0.75 last quarter. ?moon=0.5 tries one on localhost.
function moonPhase() {
  if (preview.on && preview.moon !== null) return preview.moon;
  if (query.has("moon")) return (parseFloat(query.get("moon")) || 0) % 1;
  const jd = Date.now() / 86400000 + 2440587.5;
  return ((((jd - 2451550.26) / 29.530588853) % 1) + 1) % 1;
}
const NY_CLOCK = new Intl.DateTimeFormat("en-US", { timeZone: "America/New_York", hour: "numeric", minute: "numeric", hour12: false });
function nyClock() {
  const parts = NY_CLOCK.formatToParts(new Date());
  const get = (t) => parseInt(parts.find((x) => x.type === t).value, 10);
  return (get("hour") % 24) + get("minute") / 60;
}
function nyHour() {
  if (preview.on && preview.hour !== null) return preview.hour;
  if (query.has("hour")) return parseFloat(query.get("hour")) || 0;
  return nyClock();
}
// Sunrise and sunset in New York today, as clock hours (NOAA's simple solar formulas: good to a few minutes).
function sunTimes() {
  const now = new Date(), rad = Math.PI / 180, lat = 40.7128 * rad, lon = -74.006;
  const day = Math.floor((now - Date.UTC(now.getUTCFullYear(), 0, 0)) / 86400000);
  const B = (360 / 365) * (day - 81) * rad;
  const eot = 9.87 * Math.sin(2 * B) - 7.53 * Math.cos(B) - 1.5 * Math.sin(B);                  // minutes
  const decl = 23.44 * rad * Math.sin((360 / 365) * (day + 284) * rad);
  const cosH = (Math.sin(-0.833 * rad) - Math.sin(lat) * Math.sin(decl)) / (Math.cos(lat) * Math.cos(decl));
  const half = (Math.acos(Math.min(1, Math.max(-1, cosH))) / rad) / 15;                          // hours from solar noon to sunrise
  const utcNoon = 12 - lon / 15 - eot / 60;
  const utc = now.getUTCHours() + now.getUTCMinutes() / 60, ny = nyClock();
  const off = ((ny - utc + 36) % 24) - 12;                                                       // New York's offset from UTC, with daylight time
  return [utcNoon + off - half, utcNoon + off + half];
}
// The sky is drawn for a day that runs from 6:30 (sunrise) to 18:30 (sunset); the real clock is stretched to fit, so the sunset always
// lands where the sky is gold and short winter days stay short. ?hour= and the preview scenes give the drawn hour directly.
function skyHour() {
  if ((preview.on && preview.hour !== null) || query.has("hour")) return nyHour();
  const h = nyClock(), [sr, ss] = sunTimes();
  return h < sr ? (h * 6.5) / sr : h < ss ? 6.5 + ((h - sr) * 12) / (ss - sr) : 18.5 + ((h - ss) * 5.5) / (24 - ss);
}
async function loadWeather() {
  if (preview.on) return;
  if (LOCAL && query.has("weather")) {
    sky.code = WEATHER_CODES[query.get("weather")] ?? 0;
    sky.cloud = sky.code >= 3 ? 0.9 : 0.15; sky.wind = 0.3;
    return;
  }
  try { Object.assign(sky, JSON.parse(store.get("nt-weather") || "{}")); } catch {}
  try {
    const r = await fetch("https://api.open-meteo.com/v1/forecast?latitude=40.7128&longitude=-74.006&current=weather_code,cloud_cover,wind_speed_10m&timezone=America%2FNew_York", { cache: "no-store" });
    const c = (await r.json()).current;
    Object.assign(sky, { code: c.weather_code, cloud: c.cloud_cover / 100, wind: Math.min(1.5, c.wind_speed_10m / 25) });
    store.set("nt-weather", JSON.stringify({ code: sky.code, cloud: sky.cloud, wind: sky.wind }));
  } catch { /* offline: the last weather, or a clear sky */ }
}
let senderLine = "";
async function loadSenderLine() {
  try { senderLine = ((await (await fetch("https://nigina.org/api/now", { cache: "no-store" })).json()).line || "").trim(); } catch {}
}
// [hour, top colour, horizon colour]
const SKY_KEYS = [
  [0, [0.03, 0.04, 0.13], [0.07, 0.08, 0.22]], [5, [0.04, 0.05, 0.16], [0.14, 0.12, 0.30]], [6.5, [0.22, 0.30, 0.58], [0.98, 0.55, 0.36]],
  [8.5, [0.28, 0.52, 0.92], [0.66, 0.82, 1.0]], [16.5, [0.26, 0.50, 0.90], [0.64, 0.80, 1.0]], [18.5, [0.30, 0.26, 0.55], [1.0, 0.52, 0.26]],
  [20, [0.08, 0.08, 0.24], [0.34, 0.16, 0.34]], [21.5, [0.03, 0.04, 0.13], [0.07, 0.08, 0.22]], [24, [0.03, 0.04, 0.13], [0.07, 0.08, 0.22]],
];
const lerp3 = (a, b, k) => a.map((v, i) => v + (b[i] - v) * k);
function skyUniforms(p, t) {
  const h = skyHour();
  let k = 1; while (k < SKY_KEYS.length - 1 && SKY_KEYS[k][0] < h) k++;
  const [h0, t0, g0] = SKY_KEYS[k - 1], [h1, t1, g1] = SKY_KEYS[k];
  const f = Math.min(1, Math.max(0, (h - h0) / (h1 - h0)));
  let top = lerp3(t0, t1, f), hor = lerp3(g0, g1, f);
  const code = sky.code;
  const storm = code >= 95, snow = (code >= 71 && code <= 77) || code === 85 || code === 86;
  const rain = (code >= 51 && code <= 67) || (code >= 80 && code <= 82) || storm;
  const fog = code === 45 || code === 48;
  const cloud = Math.max(sky.cloud, code === 3 ? 0.85 : 0, rain || snow || storm ? 0.9 : 0, code === 2 ? 0.5 : 0, code === 1 ? 0.2 : 0);
  // the sunrise and the sunset come first: weather greys and darkens the sky, but never takes the gold out of it
  const gold = Math.max(0, 1 - Math.abs(h - 18.5) / 1.7, 1 - Math.abs(h - 6.5) / 1.3);
  const grey = Math.min(0.75, cloud * 0.55 + (rain ? 0.2 : 0)) * (1 - 0.8 * gold);
  const dim0 = storm ? 0.55 : rain ? 0.72 : 1, dim = dim0 + (1 - dim0) * 0.7 * gold;
  const lum = (c) => (c[0] + c[1] + c[2]) / 3;
  top = lerp3(top, Array(3).fill(lum(top)), grey).map((v) => v * dim);
  hor = lerp3(hor, Array(3).fill(lum(hor)), grey).map((v) => v * dim);
  const night = h < 6 || h >= 19.5;
  if (LOCAL && query.has("flash")) sky.flash = 0.9;
  else if (storm && sky.flash <= 0 && Math.random() < 0.004) sky.flash = 1, sky.bolt = 0.2 + 0.6 * Math.random();
  sky.flash = Math.max(0, sky.flash - 0.07);
  const sunU = Math.min(1, Math.max(0, (h - 6.5) / 12));   // 0 at sunrise, 1 at sunset
  // there is always one of them: the sun from sunrise to just after sunset, the moon the rest of the night, crossing the sky by morning
  const mp = moonPhase(), sunUp = h >= 6.5 && h <= 19, moonU = (((h - 19) % 24) + 24) % 24 / 11.5;
  const clear = cloud < 0.75 && !fog;
  // how strongly they show, never 0: full in a clear sky, softer behind cloud, a faint pale disc through rain, snow or a storm
  const veil = clear ? 1 : storm ? 0.2 : rain || snow ? 0.28 : fog ? 0.45 : 0.6;
  gl.uniform1f(p.u.uSkyOn, 1);
  gl.uniform1f(p.u.uTime, t);
  gl.uniform2i(p.u.uGrid, cols, rows);
  gl.uniform3f(p.u.uTop, ...top); gl.uniform3f(p.u.uHor, ...hor);
  gl.uniform1f(p.u.uStars, night && clear ? 1 : night ? 0.25 : 0);
  gl.uniform1f(p.u.uCloud, cloud);
  gl.uniform1f(p.u.uRain, rain ? (storm || code >= 63 ? 1 : 0.5) : 0);
  gl.uniform1f(p.u.uSnow, snow ? (code >= 75 ? 1 : 0.6) : 0);
  gl.uniform1f(p.u.uFog, fog ? 1 : 0);
  gl.uniform1f(p.u.uFlash, sky.flash);
  gl.uniform1f(p.u.uBolt, sky.bolt);
  const hol = holiday(), period = hol === 1 ? 40 : 85;
  gl.uniform1f(p.u.uHoliday, hol);
  const cyc = (t + 25) / period, ph = (cyc % 1) * period / 16;      // a plane every 85 s (Santa every 40 s at Christmas), taking 16 s to cross
  const planeOn = query.has("plane") || preview.plane ? true : ph < 1 && !(code >= 95);
  gl.uniform1f(p.u.uPlane, planeOn ? (query.has("plane") || preview.plane ? 0.3 + 0.4 * ((t * 0.08) % 1) : ph) : -1);
  gl.uniform1f(p.u.uPlaneDir, Math.floor(cyc) % 2 ? -1 : 1);
  gl.uniform1f(p.u.uPlaneY, 0.30 + 0.12 * (Math.sin(Math.floor(cyc) * 12.9898) * 0.5 + 0.5));
  gl.uniform1f(p.u.uWind, sky.wind);
  // the window faces west, over Manhattan from Queens: the sun stays to the south (the left), climbing across the window and setting behind the skyline
  gl.uniform3f(p.u.uSun, 0.1 + 0.4 * sunU, 0.64 - 0.44 * Math.sin(Math.PI * sunU * 0.98), sunUp ? (rain || snow ? veil : Math.max(veil, gold)) : 0);
  gl.uniform3f(p.u.uMoon, 0.1 + 0.8 * moonU, 0.64 - 0.5 * Math.sin(Math.PI * moonU), sunUp ? 0 : veil);
  gl.uniform1f(p.u.uMoonP, mp);
  gl.uniform1f(p.u.uDim, 0.26 + 0.64 * Math.min(1, Math.max(0, ((lum(top) + lum(hor)) / 2 - 0.05) / 0.55)));   // how bright the room is: full by day, dim at night
}
if (SKY) {
  loadWeather(); setInterval(loadWeather, 20 * 60 * 1000);
  // the app calls this each time it comes to the front: the web view can stay alive for days, so everything that changes is read again
  const refresh = () => {
    loadWeather();
    if (!ORCHID) return;
    loadLetter(); loadSenderLine();
    if (!query.has("day")) { orchidDay = (Date.now() - PLANTED) / 86400000; if (flowerSet && !LAPSE) wasm.set_day(orchidDay); }
  };
  window.nginaRefresh = refresh;
  document.addEventListener("visibilitychange", () => { if (!document.hidden) refresh(); });
}

function setLetter(on, t) {
  letter.on = on;
  if (on && !letter.from) letter.from = t;
  letterBox.classList.toggle("show", on);
  canvas.style.opacity = on ? ".3" : "";
}
const CALM = matchMedia("(prefers-reduced-motion: reduce)");
function letterTick(t) {
  if (!letter.text || !opened) return;
  if (!letter.auto && t - openAt > 6) { letter.auto = true; setLetter(true, t); }   // the plant first, then the words
  if (!letter.from) return;
  const all = [...letter.text];
  const n = seenText === letter.text || CALM.matches ? all.length : Math.min(all.length, Math.floor((t - letter.from) * 26));
  if (n === letter.shown) return;
  letter.shown = n;
  letterText.textContent = all.slice(0, n).join("");
  if (n === all.length) store.set("nt-letter-seen", letter.text);
}
if (ORCHID) loadLetter();

// ---------------------------------------------------------------- the words under the sill
// A line of quiet words cycles on the wall under the windowsill: a greeting, how far along the plant is, New York's weather,
// and the sender's own line (from /write). Only in the app.
const say = document.getElementById("say");
function sayLines() {
  const h = new Date().getHours();
  const hello = h < 5 ? "still up, nigina?" : h < 12 ? "good morning, nigina." : h < 18 ? "hello, nigina." : "good evening, nigina.";
  const first = !store.get("nt-visited");
  const code = sky.code;
  const wx = code >= 95 ? "a storm over new york." : (code >= 71 && code <= 77) || code === 85 || code === 86 ? "snow in new york." : (code >= 51 && code <= 67) || (code >= 80 && code <= 82) ? "rain in new york." : code === 45 || code === 48 ? "fog over new york." : code === 3 ? "grey over new york." : "clear skies over new york.";
  const hol = holiday();
  const out = [hol === 1 ? "merry christmas, nigina." : hol === 2 ? "happy new year, nigina." : hol === 3 ? "happy valentine's day, nigina." : first ? hello : "welcome back."];
  if (hol === 1) out.push("santa is somewhere out there.");
  if (hol === 2) out.push("here's to the year ahead.");
  if (hol === 3) out.push("this one is for you.");
  out.push(wx);
  if (senderLine) out.push(senderLine);
  if (!first) out.push(hello);                       // the first visit has already been greeted
  return out;
}
const VARIANTS = [
  ["day, clear", 13, 0, 0, 0.2], ["dusk", 18.4, 0, 0, 0.2], ["night", 22, 0, 0, 0.2], ["cloudy", 14, 3, 0, 0.9], ["rain", 15, 63, 0, 0.9],
  ["snow", 11, 73, 0, 0.9], ["fog", 9, 45, 0, 0.9], ["storm", 20, 95, 0, 0.9], ["plane", 14, 0, 0, 0.2, true],
  ["waxing crescent", 20, 0, 0, 0.2, false, 0.1], ["first quarter", 20.5, 0, 0, 0.2, false, 0.25], ["full moon", 22.5, 0, 0, 0.2, false, 0.5], ["last quarter", 3, 0, 0, 0.2, false, 0.75], ["christmas", 20.5, 0, 1, 0.2], ["new year", 23.5, 0, 2, 0.2], ["valentine's", 16.5, 0, 3, 0.2], ["live again", null, null, null, null],
];
let variant = -1;
function cycleVariant() {
  variant = (variant + 1) % VARIANTS.length;
  const [label, hour, code, hol, cloud, plane, moon] = VARIANTS[variant];
  const live = hour === null;
  preview.on = !live;
  preview.hour = hour; preview.hol = hol; preview.plane = !!plane; preview.moon = moon ?? null;
  if (live) loadWeather(); else { sky.code = code; sky.cloud = cloud; sky.wind = code >= 63 ? 0.9 : 0.3; }
  if (say) { say.textContent = label; say.classList.add("on"); }
}
if (window.nginaPreview) window.cycleVariant = cycleVariant;
if (ORCHID && say) {
  loadSenderLine();
  let i = 0, lines = sayLines();
  const show = () => {
    if (document.getElementById("letter")?.classList.contains("show") || preview.on) return;
    if (i >= lines.length) { i = 1; lines = sayLines(); }
    say.textContent = lines[i++];
    say.classList.add("on");
    setTimeout(() => { if (!preview.on) say.classList.remove("on"); }, 4200);
  };
  setTimeout(() => { show(); store.set("nt-visited", "1"); setInterval(show, 6000); }, 1200);
}

setupGL();
// Handy from the console: tulips.hold() stops the clock, then tulips.at(t) draws the scene at engine time t.
window.tulips = {
  wasm, step, ui, grid: () => ({ cols, rows, cw, ch, W, H }),
  hold() { live = false; },
  at(t) { resize(); if (SKIP || ORCHID) open(0); const at = wasm.frame(t, 0, 0, 0); render(new Uint8Array(wasm.memory.buffer, at, cols * rows * 4), 1); },
};
requestAnimationFrame(loop);
