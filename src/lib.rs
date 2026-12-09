//! Nigina's tulips: the scene engine (Rust -> WebAssembly, no dependencies).
//!
//! Every frame the scene is painted into a grid of character cells with tapered brush strokes
//! (one brightness and one colour per cell), then packed as RGBA8: the colour plus the index of the
//! glyph to draw. The page uploads that buffer as a texture and WebGL turns cells into characters.
//!
//! Painting goes front to back: the nearest shape claims its cells first and everything behind it
//! skips them, so a cell is shaded once however many flowers overlap there.
//!
//! Units: 1 = the height of one character row, and a cell is half as wide as it is tall.
//! x = 0 is the middle of the screen; y grows downward from the top row.
//! "Design units" are the same thing before the bouquet is scaled to fit the screen.

// `.max(a).min(b)` is used on purpose: unlike `clamp` it turns a NaN into a number.
#![allow(clippy::manual_clamp, clippy::manual_range_contains)]

use core::cell::UnsafeCell;
use core::f32::consts::{PI, TAU};

type V3 = [f32; 3];
type P2 = [f32; 2];

// ---------------------------------------------------------------- settings
const WAVE_PERIOD: f32 = 20.0; // every idle motion repeats within this many seconds
const BREATH: f32 = 10.0; // tulips slowly close and open again
const BREATH_DEPTH: f32 = 0.18;
const STEM_DUR: f32 = 1.8; // seconds for a stem to grow from the tie to its tip
const WIND: f32 = 2.4;

const DESIGN_W: f32 = 150.0; // width the bouquet needs, leaves included
const DESIGN_H: f32 = 160.0; // a wide screen shows this much and crops the stems
const FULL_H: f32 = 208.0; // the whole bouquet, down to the cut ends of the stems
const TIE_Y: f32 = 172.0; // where the stems are gathered and tied

/// Glyphs from faint to dense, as in the lily bouquet this grew out of. A cell picks one at random
/// from the bucket its brightness falls in, and picks again ten times a second: the picture shimmers.
const RAMP: [&[u8]; 8] = [b" ", b".'`", b":;,-~", b"!/\\|()[]{}<>?+=", b"tfjrxnuvczil", b"XYUJCLQ0OZmwqpdbkhao", b"#MW&8%B", b"@$"];
const LEVELS: [f32; 7] = [0.06, 0.15, 0.30, 0.45, 0.60, 0.75, 0.90];
const DUST: V3 = [0.45, 0.20, 0.55]; // faint violet specks behind the bouquet
const FIREFLY: V3 = [1.0, 0.8, 0.4];

// ---------------------------------------------------------------- maths
#[inline(always)]
fn sat(x: f32) -> f32 {
    x.max(0.0).min(1.0)
}
#[inline(always)]
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = sat((x - a) * (1.0 / (b - a))); // with constant edges the division is done at compile time
    t * t * (3.0 - 2.0 * t)
}
#[inline]
fn rad(d: f32) -> f32 {
    d * (PI / 180.0)
}
/// Repeatable noise: the same three numbers always give the same result.
#[inline(always)]
fn hash3(a: u32, b: u32, c: u32) -> u32 {
    let mut h = a.wrapping_mul(73_856_093) ^ b.wrapping_mul(19_349_663) ^ c.wrapping_mul(83_492_791);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^ (h >> 16)
}
#[inline]
fn rnd(k: u32) -> f32 {
    (hash3(k, 911, 37) >> 8) as f32 / 16_777_216.0
}
#[inline]
fn wave(t: f32, k: f32, ph: f32) -> f32 {
    (TAU * k * t / WAVE_PERIOD + ph).sin()
}
#[inline(always)]
fn scale(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
#[inline(always)]
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
#[inline]
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
#[inline]
fn norm(v: V3) -> V3 {
    scale(v, 1.0 / (dot(v, v).sqrt() + 1e-9))
}
#[inline(always)]
fn lerp3(a: V3, b: V3, k: f32) -> V3 {
    let k = sat(k);
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
}
/// Sine and cosine good to about three decimals. The exact ones are slow in WebAssembly, and shading
/// calls them for every cell; geometry still uses the exact ones.
#[inline(always)]
fn fsin(x: f32) -> f32 {
    let t = x * (1.0 / TAU);
    let t = t - (t + 0.5).floor(); // wrap to -0.5..0.5 turns
    let y = t * (8.0 - 16.0 * t.abs());
    y * (0.775 + 0.225 * y.abs())
}
#[inline(always)]
fn fcos(x: f32) -> f32 {
    fsin(x + PI * 0.5)
}
/// Blend a colour toward another in place.
#[inline(always)]
fn mix(c: &mut V3, to: V3, k: f32) {
    if k > 0.0 {
        let k = k.min(1.0);
        c[0] += (to[0] - c[0]) * k;
        c[1] += (to[1] - c[1]) * k;
        c[2] += (to[2] - c[2]) * k;
    }
}

// ---------------------------------------------------------------- canvas of cells
struct Grid {
    cols: usize,
    rows: usize,
    shift: Vec<f32>, // how far the wind has pushed each row sideways
}

struct Canvas {
    lum: Vec<f32>,   // brightness; negative while nothing has been painted in the cell
    rgb: Vec<f32>,
    veil: Vec<f32>,  // soft shadow that nearer shapes cast on whatever gets painted in the cell later
    stamp: Vec<u32>, // which petal last cast its shadow on a cell, so one petal does it only once
    id: u32,
}

impl Canvas {
    fn new(n: usize) -> Canvas {
        Canvas { lum: vec![-1.0; n], rgb: vec![0.0; n * 3], veil: vec![1.0; n], stamp: vec![0; n], id: 0 }
    }
    fn clear(&mut self) {
        self.lum.fill(-1.0);
        self.veil.fill(1.0);
    }
    /// Claim a cell for the shape being painted. Callers check first that nothing nearer has it.
    #[inline(always)]
    fn set(&mut self, i: usize, l: f32, c: V3) {
        self.lum[i] = l * self.veil[i];
        let j = i * 3;
        self.rgb[j] = c[0];
        self.rgb[j + 1] = c[1];
        self.rgb[j + 2] = c[2];
    }
}

const MAX_SEG: usize = 16;

/// Paint a tapered stroke along a polyline. For every cell inside it calls
/// `f(cell, a, q, half_width)`: `a` is the position along the stroke (interpolated from `av`),
/// `q` the signed distance across it (-1..1), `half_width` the stroke's half width at that point.
// `brush` and the painters below are `inline(never)` on purpose: folded into `frame` they made one
// huge function that browsers ran about half as fast.
#[inline(never)]
fn brush(g: &Grid, pts: &[P2], hws: &[f32], av: &[f32], mut f: impl FnMut(usize, f32, f32, f32)) {
    let n = pts.len().min(MAX_SEG + 1);
    if n < 2 {
        return;
    }
    let ns = n - 1;
    let mut seg = [[0.0f32; 9]; MAX_SEG];
    let (mut ymin, mut ymax, mut maxw) = (f32::MAX, f32::MIN, 0.0f32);
    for k in 0..n {
        ymin = ymin.min(pts[k][1]);
        ymax = ymax.max(pts[k][1]);
        maxw = maxw.max(hws[k]);
    }
    for s in 0..ns {
        let (ax, ay) = (pts[s][0], pts[s][1]);
        let (dx, dy) = (pts[s + 1][0] - ax, pts[s + 1][1] - ay);
        seg[s] = [ax, ay, dx, dy, 1.0 / (dx * dx + dy * dy + 1e-9), hws[s], hws[s + 1] - hws[s], av[s], av[s + 1] - av[s]];
    }
    let pad = maxw + 1.0;
    let r0 = (ymin - pad).floor().max(0.0) as usize;
    let r1 = ((ymax + pad).ceil().max(0.0) as usize).min(g.rows);
    let half = g.cols as f32 * 0.5;
    let mut near = [0usize; MAX_SEG]; // segments that pass close to the current row
    for r in r0..r1 {
        let py = r as f32 + 0.5;
        let sh = g.shift[r];
        let (mut x0, mut x1, mut nn) = (f32::MAX, f32::MIN, 0usize);
        for (s, sg) in seg.iter().enumerate().take(ns) {
            let pw = sg[5].max(sg[5] + sg[6]) + 1.0;
            let (ya, yb) = (sg[1], sg[1] + sg[3]);
            if py < ya.min(yb) - pw || py > ya.max(yb) + pw {
                continue;
            }
            near[nn] = s;
            nn += 1;
            let (xa, xb) = (sg[0], sg[0] + sg[2]);
            x0 = x0.min(xa.min(xb) - pw);
            x1 = x1.max(xa.max(xb) + pw);
        }
        if nn == 0 {
            continue;
        }
        let c0 = ((x0 + sh) * 2.0 + half).floor().max(0.0) as usize;
        let c1 = (((x1 + sh) * 2.0 + half).ceil().max(0.0) as usize).min(g.cols);
        for c in c0..c1 {
            let px = (c as f32 + 0.5 - half) * 0.5 - sh;
            // nearest segment, measured in half-widths; compared as d2/w2 without dividing
            let (mut bd, mut bw, mut bs, mut bu) = (1.0f32, 1.0f32, usize::MAX, 0.0f32);
            for &s in &near[..nn] {
                let sg = &seg[s];
                let (qx, qy) = (px - sg[0], py - sg[1]);
                let u = ((qx * sg[2] + qy * sg[3]) * sg[4]).max(0.0).min(1.0);
                let (ex, ey) = (qx - sg[2] * u, qy - sg[3] * u);
                let hw = (sg[5] + sg[6] * u).max(1e-3);
                let (d2, w2) = (ex * ex + ey * ey, hw * hw);
                if d2 * bw < bd * w2 {
                    bd = d2;
                    bw = w2;
                    bs = s;
                    bu = u;
                }
            }
            if bs == usize::MAX {
                continue;
            }
            let sg = &seg[bs];
            let cr = sg[2] * (py - sg[1]) - sg[3] * (px - sg[0]);
            let side = if cr > 0.0 {
                1.0
            } else if cr < 0.0 {
                -1.0
            } else {
                0.0
            };
            f(r * g.cols + c, sg[7] + sg[8] * bu, (bd / bw).sqrt() * side, sg[5] + sg[6] * bu);
        }
    }
}

// ---------------------------------------------------------------- stems, leaves, ribbon
const STEM_N: usize = 14;
const STEM: V3 = [0.44, 0.69, 0.30];
const LEAF_D: V3 = [0.07, 0.33, 0.21];
const LEAF_L: V3 = [0.38, 0.74, 0.45];
const UNDER: V3 = [0.50, 0.73, 0.60];
const OLD_TIP: V3 = [0.72, 0.68, 0.28];
const ROSE_LEAF_D: V3 = [0.04, 0.24, 0.13]; // rose leaflets: darker and glossier than a tulip's
const ROSE_LEAF_L: V3 = [0.20, 0.52, 0.26];
const RIBBON: V3 = [1.00, 0.91, 0.80];
const RIBBON_D: V3 = [0.78, 0.52, 0.46];

/// A gently bowed line from `p0` to `p1`; `grow` < 1 stops part way (a stem still growing).
fn curve(p0: P2, p1: P2, bulge: f32, grow: f32) -> [P2; STEM_N] {
    let (dx, dy) = (p1[0] - p0[0], p1[1] - p0[1]);
    let l = (dx * dx + dy * dy).sqrt() + 1e-9;
    let (nx, ny) = (-dy / l, dx / l);
    let mut out = [[0.0f32; 2]; STEM_N];
    for (k, o) in out.iter_mut().enumerate() {
        let s = k as f32 / (STEM_N - 1) as f32 * grow;
        let b = bulge * (PI * s).sin();
        *o = [p0[0] + dx * s + nx * b, p0[1] + dy * s + ny * b];
    }
    out
}

/// Point and direction of a path at `frac` of its length.
fn path_at(path: &[P2], frac: f32) -> (f32, f32, f32) {
    let f = frac * (path.len() - 1) as f32;
    let k = (f.floor().max(0.0) as usize).min(path.len() - 2);
    let u = f - k as f32;
    let (a, b) = (path[k], path[k + 1]);
    (a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u, (b[1] - a[1]).atan2(b[0] - a[0]))
}

/// A round stem. `rim` is the width of the soft shadow it casts on whatever is behind it,
/// `lx` says which side the light comes from (-1 right .. 1 left).
#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn tube(g: &Grid, cv: &mut Canvas, pts: &[P2], w0: f32, w1: f32, col: V3, rim: f32, lx: f32) {
    let n = pts.len().min(MAX_SEG);
    if n < 2 {
        return;
    }
    let (mut hws, mut av) = ([0.0f32; MAX_SEG], [0.0f32; MAX_SEG]);
    for k in 0..n {
        av[k] = k as f32 / (n - 1) as f32;
        hws[k] = w0 + (w1 - w0) * av[k] + rim;
    }
    let (dark, lite) = (scale(col, 0.6), scale(col, 1.25));
    brush(g, &pts[..n], &hws[..n], &av[..n], |i, _a, q, hw| {
        if cv.lum[i] >= 0.0 {
            return; // something nearer is already there
        }
        let q = q * hw / (hw - rim);
        if q > 1.0 || q < -1.0 {
            cv.veil[i] *= 0.72;
            return;
        }
        cv.set(i, 0.42 + 0.35 * (1.0 - q.abs()) - 0.18 * q * lx, lerp3(dark, lite, 0.5 - 0.5 * q * lx));
    });
}

struct Leaf {
    owner: usize, // which flower's stem it grows from
    frac: f32,    // how far up that stem
    dang: f32,    // angle between leaf and stem
    dir: f32,
    seed: f32,
    len: f32,
    wid: f32,
    droop: f32,
    kink: f32,
    kink_at: f32,
    twist: f32,
    phase: f32,
    old: bool,
    t_at: f32,  // when the growing stem passes the point this leaf springs from
    shade: f32, // leaves further back are darker
    front: bool,
    rose: bool, // a small oval toothed leaflet, not a long smooth blade
}

/// A tulip leaf: broad, pointed, folded along its midrib, with a wavy edge. It rises along the stem
/// and arches outward; some fold over near the tip and some twist enough to show their pale underside.
/// `at` is the point on the stem it springs from and the stem's direction there; `push` bends it
/// the way its stem is being pushed.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn leaf(g: &Grid, cv: &mut Canvas, l: &Leaf, at: (f32, f32, f32), push: f32, tw: f32, unfurl: f32, rim: f32) {
    if unfurl <= 0.01 {
        return;
    }
    const N: usize = 14;
    let len = l.len * (0.3 + 0.7 * unfurl);
    let wid = l.wid * (0.4 + 0.6 * unfurl);
    let ang0 = at.2 + l.dang * unfurl; // the leaf peels away from the stem
    let sway = rad(4.0) * wave(tw, 3.0, l.seed) + push;
    let (mut pts, mut hws, mut av) = ([[0.0f32; 2]; N], [0.0f32; N], [0.0f32; N]);
    let (mut x, mut y) = (at.0, at.1);
    for k in 0..N {
        let a = k as f32 / (N - 1) as f32;
        av[k] = a;
        pts[k] = [x, y];
        let turn = (l.twist * a + l.phase).cos(); // twisting changes how wide the blade looks
        let shape = if l.rose {
            (PI * a.powf(0.75)).sin().max(0.0).powf(0.8) * (1.0 - 0.2 * a) // oval: widest a third of the way up, then a point
        } else {
            (PI * a.powf(0.6)).sin().max(0.0).powf(0.75).max(0.42 * (1.0 - a * 5.0)) // the base clasps the stem
        };
        hws[k] = (wid * shape * (1.0 + 0.07 * (a * 16.0 + l.seed).sin()) * (0.25 + 0.75 * turn.abs())).max(0.06) + rim;
        let bend = l.droop * a.powf(2.2) + l.kink * smooth(l.kink_at - 0.05, l.kink_at + 0.05, a);
        let ang = ang0 + sway * a + l.dir * bend * unfurl;
        x += ang.cos() * len / (N - 1) as f32;
        y += ang.sin() * len / (N - 1) as f32;
    }
    let (twist, phase, old, shade, rose) = (l.twist, l.phase, l.old, l.shade, l.rose);
    let (leaf_d, leaf_l) = if rose { (ROSE_LEAF_D, ROSE_LEAF_L) } else { (LEAF_D, LEAF_L) };
    brush(g, &pts, &hws, &av, |i, a, q, hw| {
        if cv.lum[i] >= 0.0 {
            return;
        }
        let q = q * hw / (hw - rim);
        if q > 1.0 || q < -1.0 {
            cv.veil[i] *= 0.6; // shadow on whatever lies behind: keeps overlapping leaves apart
            return;
        }
        let aq = q.abs();
        if rose && aq > 0.87 + 0.13 * (a * 11.0 + if q > 0.0 { 0.5 } else { 0.0 }).fract() {
            return; // a finely toothed edge: eleven small saw teeth along each side
        }
        let back = fcos(twist * a + phase) < 0.0;
        let lit = if (q > 0.0) != back { 1.0 } else { 0.0 }; // folded like a gutter: one half faces the light
        let mut v = (0.44 + 0.30 * lit + 0.20 * (1.0 - aq).sqrt()) * (0.92 + 0.08 * fcos(q * PI * 5.0));
        if aq < 0.07 {
            v = if rose { 0.68 } else if back { 0.74 } else { 0.30 }; // midrib: a groove on top, a ridge underneath (a pale ridge on a rose leaflet)
        } else if aq > 0.88 {
            v += 0.10; // the thin edge catches light
        }
        v *= 0.70 + 0.36 * smooth(0.0, 0.5, a); // the base sits in the shade of the bouquet
        let mut c = if back {
            lerp3(scale(UNDER, 0.8), UNDER, 0.4 + 0.6 * (1.0 - aq))
        } else {
            lerp3(leaf_d, leaf_l, 0.3 + 0.45 * lit + 0.25 * (1.0 - aq))
        };
        if old {
            mix(&mut c, OLD_TIP, (a - 0.8) * 4.0);
        }
        cv.set(i, sat(v) * shade, c);
    });
}

/// The bow that ties the bouquet. Only on screen when the view is tall enough to show the whole
/// thing. `show` fades it in.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn ribbon(g: &Grid, cv: &mut Canvas, s: f32, oy: f32, tw: f32, rim: f32, show: f32) {
    let w = |x: f32, y: f32| -> P2 { [x * s, oy + y * s] };
    let flutter = 0.8 * wave(tw, 2.0, 0.6);
    let band = |cv: &mut Canvas, pts: &[P2], widths: &[f32], gloss: f32| {
        let n = pts.len();
        let (mut hws, mut av) = ([0.0f32; MAX_SEG], [0.0f32; MAX_SEG]);
        for k in 0..n {
            av[k] = k as f32 / (n - 1) as f32;
            hws[k] = widths[k] * s + rim;
        }
        brush(g, pts, &hws[..n], &av[..n], |i, a, q, hw| {
            if cv.lum[i] >= 0.0 {
                return;
            }
            let q = q * hw / (hw - rim);
            if q > 1.0 || q < -1.0 {
                cv.veil[i] *= 0.66;
                return;
            }
            // satin: a bright stripe that wanders across the band, darker toward the edges
            let v = 0.50 + 0.34 * (1.0 - q * q) + gloss * 0.16 * fsin(a * 9.0 + q * 2.0);
            cv.set(i, sat(v) * show, lerp3(RIBBON_D, RIBBON, 0.25 + 0.75 * (1.0 - q.abs()) + 0.2 * fsin(a * 9.0)));
        });
    };
    // nearest first: the knot, the two loops, the wrap around the stems, then the tails
    band(cv, &[w(-1.0, 174.0), w(1.2, 174.3)], &[2.2, 2.2], 0.3);
    for m in [1.0f32, -1.0] {
        band(
            cv,
            &[w(0.0, 174.0), w(m * 6.0, 169.6), w(m * 12.5, 168.4), w(m * 15.6, 171.8), w(m * 12.2, 175.6), w(m * 5.6, 175.2), w(0.0, 174.4)],
            &[0.9, 1.9, 2.3, 2.2, 2.1, 1.6, 0.9],
            1.0,
        );
    }
    band(cv, &[w(-9.0, 173.2), w(-3.0, 174.4), w(3.0, 174.6), w(9.0, 173.6)], &[2.3, 2.6, 2.6, 2.3], 0.6);
    band(cv, &[w(0.8, 175.0), w(4.0, 182.0), w(6.5 - flutter, 189.0), w(10.0 - flutter * 1.4, 196.0)], &[1.5, 2.0, 2.1, 1.7], 1.0);
    band(cv, &[w(-0.5, 175.0), w(-3.0, 181.0), w(-7.0 + flutter, 187.5), w(-8.5 + flutter * 1.6, 194.0)], &[1.5, 2.0, 2.1, 1.7], 1.0);
}

// ---------------------------------------------------------------- the greeting
// "for nigina", written with the same brush before the bouquet opens. A letter is a couple of pen
// strokes in a box where the baseline is y = 0, the top of a small letter is y = -1 and x runs to
// the right, all in units of that height.
type Stroke = &'static [P2];
const ARCH: Stroke = &[[0.0, -0.60], [0.10, -0.84], [0.29, -0.99], [0.48, -0.90], [0.60, -0.66], [0.62, 0.0]];
const BOWL: Stroke = &[[0.62, -0.70], [0.50, -0.93], [0.31, -1.0], [0.12, -0.93], [0.0, -0.70], [0.0, -0.30], [0.12, -0.07], [0.31, 0.0], [0.50, -0.07], [0.62, -0.30]];
const SHORT: Stroke = &[[0.0, -1.0], [0.0, 0.0]];
const DOT: Stroke = &[[0.0, -1.47], [0.0, -1.41]];
const LETTER_H: [Stroke; 2] = [&[[0.0, -1.75], [0.0, 0.0]], ARCH];
const LETTER_I: [Stroke; 2] = [SHORT, DOT];
const LETTER_N: [Stroke; 2] = [SHORT, ARCH];
const LETTER_G: [Stroke; 2] = [BOWL, &[[0.62, -1.0], [0.62, 0.36], [0.54, 0.62], [0.34, 0.76], [0.13, 0.70], [0.02, 0.52]]];
const LETTER_A: [Stroke; 2] = [BOWL, &[[0.62, -1.0], [0.62, 0.0]]];
const LETTER_O: [Stroke; 2] = [BOWL, &[[0.62, -0.70], [0.62, -0.30]]]; // the bowl, closed on the right
const LETTER_R: [Stroke; 2] = [SHORT, &[[0.0, -0.55], [0.10, -0.84], [0.26, -0.98], [0.44, -1.0]]];
const LETTER_F: [Stroke; 2] = [&[[0.30, 0.0], [0.30, -1.30], [0.34, -1.55], [0.46, -1.72], [0.62, -1.75]], &[[0.0, -1.0], [0.60, -1.0]]];
const LETTER_GAP: f32 = 0.31;
const WORD_GAP: f32 = 0.85;
const SLANT: f32 = 0.16;
const IVORY: V3 = [1.00, 0.97, 0.90];
const CREAM: V3 = [1.00, 0.90, 0.72];

fn letter(c: u8) -> (&'static [Stroke; 2], f32) {
    match c {
        b'h' => (&LETTER_H, 0.62),
        b'n' => (&LETTER_N, 0.62),
        b'g' => (&LETTER_G, 0.62),
        b'a' => (&LETTER_A, 0.62),
        b'f' => (&LETTER_F, 0.62),
        b'o' => (&LETTER_O, 0.62),
        b'r' => (&LETTER_R, 0.44),
        _ => (&LETTER_I, 0.0),
    }
}

fn word_width(word: &[u8]) -> f32 {
    word.iter().map(|&c| letter(c).1).sum::<f32>() + LETTER_GAP * (word.len() - 1) as f32
}

/// Write the greeting in the middle of the view. `t` is seconds since the page appeared (the letters
/// write themselves in over the first two), `gone` runs 0..1 as it fades once the bouquet opens.
#[inline(never)]
fn greeting(g: &Grid, cv: &mut Canvas, t: f32, gone: f32) {
    let (wide, rows) = (g.cols as f32 * 0.5, g.rows as f32);
    let (lead, name): (&[u8], &[u8]) = (b"for", b"nigina");
    let (w_lead, w_name) = (word_width(lead), word_width(name));
    let stacked = wide < rows * 1.1; // a narrow screen gets two lines
    let size = if stacked { (0.74 * wide / (w_name + 0.5)).min(rows * 0.115) } else { (0.60 * wide / (w_lead + WORD_GAP + w_name + 0.5)).min(rows * 0.16) };
    let mid = rows * 0.47 - 0.6 * size * gone; // it drifts up as it fades
    // each word: its letters, where its baseline starts, and how far along the whole greeting it begins
    let words: [(&[u8], f32, f32); 2] = if stacked {
        [(lead, -0.5 * w_lead * size, mid - 0.78 * size), (name, -0.5 * w_name * size, mid + 1.77 * size)]
    } else {
        let left = -0.5 * (w_lead + WORD_GAP + w_name) * size;
        [(lead, left, mid + 0.5 * size), (name, left + (w_lead + WORD_GAP) * size, mid + 0.5 * size)]
    };
    let span = (w_lead + w_name) * size;
    let pen = (0.125 * size).max(0.9);
    let glow = (1.0 - gone) * (0.93 + 0.07 * fsin(t * 1.3)); // it breathes a little while it waits
    let (mut nth, mut done) = (0u32, 0.0f32);
    for (word, x0, y0) in words {
        let mut x = x0;
        for &c in word {
            let (strokes, advance) = letter(c);
            for stroke in strokes {
                // the pen reaches each stroke a moment after the one before
                let written = sat((t - 0.35 - 0.12 * nth as f32) / 0.50);
                nth += 1;
                if written <= 0.0 {
                    continue;
                }
                let (mut pts, mut hws, mut av) = ([[0.0f32; 2]; MAX_SEG], [0.0f32; MAX_SEG], [0.0f32; MAX_SEG]);
                let total: f32 = stroke.windows(2).map(|p| ((p[1][0] - p[0][0]).powi(2) + (p[1][1] - p[0][1]).powi(2)).sqrt()).sum();
                let (mut n, mut walked) = (0usize, 0.0f32);
                for (k, p) in stroke.iter().enumerate() {
                    let mut p = *p;
                    if k > 0 {
                        let q = stroke[k - 1];
                        let step = ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
                        let left = written * total - walked;
                        if left <= 0.0 {
                            break;
                        }
                        if step > left {
                            p = [q[0] + (p[0] - q[0]) * left / step, q[1] + (p[1] - q[1]) * left / step]; // the pen is part way along
                        }
                        walked += step;
                    }
                    pts[n] = [x + (p[0] - SLANT * p[1]) * size, y0 + p[1] * size];
                    hws[n] = if stroke.len() == 2 && advance == 0.0 && p[1] < -1.2 { pen * 1.2 } else { pen }; // the dot is a little fatter
                    av[n] = (done + p[0] * size) / span; // how far along the whole greeting: sets the colour
                    n += 1;
                }
                brush(g, &pts[..n], &hws[..n], &av[..n], |i, a, q, _hw| {
                    if cv.lum[i] >= 0.0 {
                        return;
                    }
                    let core = 1.0 - q * q;
                    let glint = fsin(a * 5.0 - t * 1.1).max(0.0).powi(6); // a highlight that slides along the words
                    let mut c = lerp3(IVORY, CREAM, a);
                    mix(&mut c, [1.0, 1.0, 1.0], 0.10 * core * core + 0.5 * glint);
                    cv.set(i, sat((0.50 + 0.50 * core) * (0.90 + 0.25 * glint)) * glow, c);
                });
            }
            x += (advance + LETTER_GAP) * size;
            done += advance * size;
        }
    }
}

// ---------------------------------------------------------------- tulip colours
struct Pal {
    base: V3,          // where the petal meets the stem
    mid: V3,           // body of the petal
    tip: V3,           // tips and edges
    sheen: V3,         // highlight
    eye: V3,           // the blotch at the bottom of the cup, seen from inside
    halo: Option<V3>,  // ring around the eye
    edge: Option<V3>,  // contrasting petal margin
    flame: Option<V3>, // streak up the middle of the petal
    anther: V3,
}

const BUD: V3 = [0.50, 0.67, 0.32];
const GOLD: V3 = [0.98, 0.80, 0.22];
const INK: V3 = [0.30, 0.18, 0.42];
const PISTIL: V3 = [0.62, 0.80, 0.42];
const STIGMA: V3 = [0.96, 0.92, 0.60];
const FILAMENT: V3 = [0.86, 0.84, 0.62];

const RED: usize = 0;
const PINK: usize = 1;
const WHITE: usize = 2;
const YELLOW: usize = 3;
const ORANGE: usize = 4; // orange with a plum flame
const PURPLE: usize = 5;
const FLAME: usize = 6; // red with a yellow edge
const CORAL: usize = 7;
const MAGENTA: usize = 8;
const LILAC: usize = 9;
const PEACH: usize = 10;
const NAVY: usize = 11; // the colourways of the roses (navy, maroon) and peonies (coral); tulips use 0..TULIP_PALS
const NAVY2: usize = 12;
const MAROON: usize = 13;
const MAROON2: usize = 14;
const PEONY1: usize = 15;
const PEONY2: usize = 16;
const TULIP_PALS: usize = 11; // the tulip palettes; the daily colour shift cycles through these only

#[rustfmt::skip]
static PALS: [Pal; 17] = [
    Pal { base: [0.50, 0.10, 0.04], mid: [0.90, 0.06, 0.09], tip: [1.00, 0.24, 0.20], sheen: [1.00, 0.62, 0.55], eye: [0.10, 0.05, 0.14], halo: Some([1.00, 0.82, 0.18]), edge: None, flame: None, anther: INK },
    Pal { base: [1.00, 0.90, 0.84], mid: [0.98, 0.40, 0.62], tip: [1.00, 0.72, 0.84], sheen: [1.00, 0.88, 0.94], eye: [0.98, 0.90, 0.55], halo: None, edge: None, flame: None, anther: GOLD },
    Pal { base: [0.74, 0.86, 0.52], mid: [0.96, 0.96, 0.90], tip: [1.00, 1.00, 0.98], sheen: [1.00, 1.00, 1.00], eye: [0.90, 0.84, 0.30], halo: None, edge: None, flame: None, anther: GOLD },
    Pal { base: [0.86, 0.60, 0.06], mid: [1.00, 0.82, 0.12], tip: [1.00, 0.94, 0.50], sheen: [1.00, 1.00, 0.80], eye: [0.70, 0.45, 0.04], halo: None, edge: None, flame: None, anther: GOLD },
    Pal { base: [0.78, 0.28, 0.04], mid: [1.00, 0.48, 0.06], tip: [1.00, 0.68, 0.24], sheen: [1.00, 0.84, 0.56], eye: [0.30, 0.16, 0.04], halo: Some([1.00, 0.86, 0.25]), edge: None, flame: Some([0.62, 0.14, 0.30]), anther: INK },
    Pal { base: [0.28, 0.10, 0.40], mid: [0.58, 0.24, 0.86], tip: [0.80, 0.54, 1.00], sheen: [0.94, 0.82, 1.00], eye: [0.92, 0.92, 0.80], halo: None, edge: None, flame: None, anther: GOLD },
    Pal { base: [0.70, 0.16, 0.04], mid: [0.92, 0.10, 0.08], tip: [1.00, 0.36, 0.14], sheen: [1.00, 0.72, 0.50], eye: [0.98, 0.82, 0.15], halo: None, edge: Some([1.00, 0.86, 0.20]), flame: None, anther: INK },
    Pal { base: [0.98, 0.74, 0.50], mid: [1.00, 0.56, 0.45], tip: [1.00, 0.82, 0.70], sheen: [1.00, 0.92, 0.86], eye: [0.96, 0.84, 0.40], halo: None, edge: None, flame: None, anther: GOLD },
    Pal { base: [0.52, 0.04, 0.28], mid: [0.94, 0.12, 0.56], tip: [1.00, 0.46, 0.78], sheen: [1.00, 0.78, 0.92], eye: [0.96, 0.90, 0.60], halo: None, edge: None, flame: None, anther: GOLD },
    Pal { base: [0.88, 0.82, 0.94], mid: [0.76, 0.60, 0.94], tip: [0.92, 0.82, 1.00], sheen: [1.00, 0.96, 1.00], eye: [0.96, 0.92, 0.70], halo: None, edge: None, flame: None, anther: GOLD },
    Pal { base: [0.98, 0.72, 0.46], mid: [1.00, 0.58, 0.38], tip: [1.00, 0.76, 0.58], sheen: [1.00, 0.92, 0.82], eye: [0.98, 0.86, 0.36], halo: None, edge: None, flame: None, anther: GOLD },
    Pal { base: [0.03, 0.05, 0.26], mid: [0.07, 0.14, 0.52], tip: [0.26, 0.42, 0.88], sheen: [0.70, 0.80, 1.00], eye: [0.02, 0.03, 0.12], halo: None, edge: None, flame: None, anther: INK },
    Pal { base: [0.05, 0.03, 0.22], mid: [0.12, 0.10, 0.44], tip: [0.34, 0.34, 0.80], sheen: [0.78, 0.76, 1.00], eye: [0.03, 0.02, 0.10], halo: None, edge: None, flame: None, anther: INK },
    Pal { base: [0.17, 0.00, 0.04], mid: [0.38, 0.02, 0.09], tip: [0.58, 0.07, 0.16], sheen: [0.96, 0.42, 0.48], eye: [0.08, 0.01, 0.03], halo: None, edge: None, flame: None, anther: INK },
    Pal { base: [0.22, 0.01, 0.07], mid: [0.46, 0.04, 0.14], tip: [0.66, 0.12, 0.24], sheen: [0.98, 0.50, 0.58], eye: [0.09, 0.01, 0.04], halo: None, edge: None, flame: None, anther: INK },
    Pal { base: [0.42, 0.06, 0.16], mid: [0.86, 0.28, 0.44], tip: [1.00, 0.58, 0.68], sheen: [1.00, 0.86, 0.88], eye: [0.14, 0.02, 0.05], halo: None, edge: None, flame: None, anther: INK },
    Pal { base: [0.48, 0.10, 0.12], mid: [0.94, 0.42, 0.42], tip: [1.00, 0.72, 0.64], sheen: [1.00, 0.90, 0.84], eye: [0.14, 0.03, 0.04], halo: None, edge: None, flame: None, anther: INK },
];

// ---------------------------------------------------------------- the tulip, in 3D
// The cup is rings of three petals wrapped around the flower's axis. Each petal is cut into
// lengthwise strips that follow the curve of the cup, so the cup keeps its shape and its shading
// from any angle.
const NP: usize = 11; // points along a petal
const STRIPS: usize = 3; // strips per petal
const RINGS: usize = 4; // most rings a flower can have
const MAXP: usize = 20; // and most petals
const BETA_MAX: f32 = 1.152; // a petal wraps at most 66 degrees to each side of its midrib
const SHADOW: f32 = 0.7; // how dark it gets just beyond a petal's edge
const FLOOR: f32 = 0.5; // and the darkest that overlapping shadows may get
const AVP: [f32; NP] = [0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0];

/// A kind of tulip: how many rings of petals it has and how a petal is cut.
struct Form {
    rings: usize,   // rings of petals: 2 for a single tulip, 3 for a double, a rose or a peony
    per: usize,     // petals in a ring: 3 for a tulip, 5 for a rose or a peony
    width: f32,     // half width of a petal, as a fraction of its length
    point: f32,     // how pointed the tip is (low = round)
    flare: f32,     // how far the tips curl outward once the flower opens (radians)
    fringe: bool,   // a finely cut edge
    lean_in: f32,   // how much further each inner ring leans in at the tip (radians)
    stamens: bool,  // stamens show when you look into the open flower
    eye: bool,      // a contrasting blotch at the bottom of the cup
    taper: f32,     // how much shorter each inner ring is (negative: the inner petals rise above the outer ones)
    edge: f32,      // 0 = smooth; above 0 draws a dark outline round each petal and brightens its rolled lip
}

const CUP: usize = 0; // the classic egg-shaped cup
const LILY: usize = 1; // slim and waisted, pointed tips that curl outward
const FRINGED: usize = 2; // a cup with finely cut edges
const DOUBLE: usize = 3; // three rings of petals, full like a peony

const ROSE: usize = 4; // many rounded petals in staggered rings, the inner ones furled in
const PEONY: usize = 5; // broad round petals in full rings, wide open

#[rustfmt::skip]
static FORMS: [Form; 6] = [
    Form { rings: 2, per: 3, width: 0.36, point: 0.65, flare: 0.00, fringe: false, lean_in: 0.07, stamens: true, eye: true, taper: 0.06, edge: 0.0 },
    Form { rings: 2, per: 3, width: 0.32, point: 1.05, flare: 0.60, fringe: false, lean_in: 0.07, stamens: true, eye: true, taper: 0.06, edge: 0.0 },
    Form { rings: 2, per: 3, width: 0.36, point: 0.60, flare: 0.00, fringe: true, lean_in: 0.07, stamens: true, eye: true, taper: 0.06, edge: 0.0 },
    Form { rings: 3, per: 3, width: 0.38, point: 0.60, flare: 0.12, fringe: false, lean_in: 0.07, stamens: true, eye: true, taper: 0.06, edge: 0.0 },
    Form { rings: 3, per: 5, width: 0.50, point: 0.40, flare: 0.28, fringe: false, lean_in: 0.17, stamens: false, eye: false, taper: -0.10, edge: 0.5 },
    Form { rings: 3, per: 5, width: 0.46, point: 0.28, flare: 0.16, fringe: false, lean_in: 0.10, stamens: false, eye: false, taper: 0.04, edge: 0.45 },
];

/// The round-headed flowers that can replace the tulips (`set_flower` kinds 1..): head shape, size next
/// to a tulip, how far open, and two shades so neighbours stay apart.
struct Kind {
    form: usize,
    size: f32,
    open: f32,
    pals: [usize; 2],
}

static KINDS: [Kind; 3] = [
    Kind { form: ROSE, size: 0.88, open: 0.66, pals: [NAVY, NAVY2] },
    Kind { form: ROSE, size: 0.88, open: 0.66, pals: [MAROON, MAROON2] },
    Kind { form: PEONY, size: 0.70, open: 0.90, pals: [PEONY1, PEONY2] }, // wide heads: smaller, or they blur into one mass
];

/// Side profile of one ring of petals: height along the axis, radius, slope, and how far each
/// petal wraps around the cup at every point along its length.
#[derive(Default)]
struct Prof {
    h: [f32; NP],
    r: [f32; NP],
    ct: [f32; NP],
    st: [f32; NP],
    be: [f32; NP],
}

struct Strip {
    pts: [P2; NP],
    hws: [f32; NP],
    f: f32, // where the strip sits across its petal, -1..1
    phi: f32,
    ring: usize,
    depth: f32,
    far: bool, // on the far wall of the cup: we see its inner face
    group: usize,
}

struct Bloom<'a> {
    center: P2,
    axis: V3,
    size: f32,
    open: f32,
    ripe: f32,
    seed: f32,
    pal: &'a Pal,
    form: &'a Form,
    bright: f32,
}

#[inline(never)]
fn tulip(g: &Grid, cv: &mut Canvas, light: V3, tw: f32, rim: f32, b: &Bloom) {
    let (size, form) = (b.size, b.form);
    if size <= 0.6 {
        return;
    }
    let a3 = norm(b.axis);
    let rf: V3 = if a3[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    let u3 = norm(cross(a3, rf));
    let v3 = cross(a3, u3);
    let (cx, cy) = (b.center[0], b.center[1]);
    let (lu, lv, la) = (dot(u3, light), dot(v3, light), dot(a3, light));
    let o = sat(b.open);
    let closed = o < 0.12;
    let rings = if closed { 1 } else { form.rings }; // a shut bud only shows its three outer petals
    let spin = b.seed * 0.83 + rad(2.0) * wave(tw, 3.0, b.seed);
    // Profile of the cup: a petal leaves the base almost at right angles to the axis, curves up to
    // run along it, then its tip leans in (bud) or flares out (open flower).
    let th_base = rad(76.0 + 14.0 * smooth(0.0, 0.45, o));
    let th_tip = rad(-42.0 + 67.0 * o);
    let flare = if closed { 0.0 } else { form.flare * (0.35 + 0.65 * o) };
    let step = 1.0 / (NP - 1) as f32;
    let mut prof: [Prof; RINGS] = Default::default();
    for (ring, p) in prof.iter_mut().enumerate().take(rings) {
        let rk = ring as f32;
        let (len, rho, tip) = (size * (1.0 - form.taper * rk), 1.0 - 0.11 * rk, th_tip - form.lean_in * rk);
        let slope = |a: f32| tip + (th_base - tip) * (1.0 - a) * (1.0 - a) + flare * smooth(0.5, 1.0, a);
        let (mut h, mut r) = (0.0f32, 0.0f32);
        for i in 0..NP {
            let a = i as f32 * step;
            let th = slope(a);
            let rr = r.max(0.0) * rho;
            p.h[i] = h;
            p.r[i] = rr;
            p.ct[i] = th.cos();
            p.st[i] = th.sin();
            // a petal keeps its width, so the wider the cup opens the more the petals part
            let outline = (PI * a.min(0.999).powf(0.8)).sin().powf(form.point);
            p.be[i] = (size * form.width * outline / (rr + 0.02 * size)).min(BETA_MAX);
            let thm = slope(a + 0.5 * step);
            h += thm.cos() * len * step;
            r += thm.sin() * len * step;
        }
        p.be[0] = p.be[1];
    }

    // Cut the petals into strips and sort them far to near:
    // far wall (outer ring first) -> near wall (inner ring first, outer ring nearest).
    let petals = rings * form.per;
    let mut strips: Vec<Strip> = Vec::with_capacity(petals * STRIPS);
    let (mut gdepth, mut gcount) = ([0.0f32; MAXP * 2], [0.0f32; MAXP * 2]);
    for k in 0..petals {
        let ring = k % rings;
        let p = &prof[ring];
        let phi = spin + k as f32 * (TAU / petals as f32);
        for j in 0..STRIPS {
            let f = (2 * j + 1) as f32 / STRIPS as f32 - 1.0;
            let (mut pts, mut hws) = ([[0.0f32; 2]; NP], [0.0f32; NP]);
            let (mut tx, mut ty, mut arc) = ([0.0f32; NP], [0.0f32; NP], [0.0f32; NP]);
            let (mut depth, mut face) = (0.0f32, 0.0f32);
            for i in 0..NP {
                let (sp, cp) = (phi + f * p.be[i]).sin_cos();
                let (rr, h) = (p.r[i], p.h[i]);
                let rz = u3[2] * cp + v3[2] * sp; // direction away from the axis
                pts[i] = [cx + a3[0] * h + (u3[0] * cp + v3[0] * sp) * rr, cy + a3[1] * h + (u3[1] * cp + v3[1] * sp) * rr];
                depth += a3[2] * h + rz * rr;
                face += (p.ct[i] * rz - p.st[i] * a3[2]) * (rr * p.be[i] + 0.1); // does the outer face look at us?
                tx[i] = v3[0] * cp - u3[0] * sp; // direction around the cup = across the petal
                ty[i] = v3[1] * cp - u3[1] * sp;
                arc[i] = rr * p.be[i] / STRIPS as f32;
            }
            for i in 0..NP {
                let (p0, p1) = (pts[i.saturating_sub(1)], pts[(i + 1).min(NP - 1)]);
                let (dx, dy) = (p1[0] - p0[0], p1[1] - p0[1]);
                let dl = (dx * dx + dy * dy).sqrt();
                // a strip seen edge-on looks narrow
                let across = if dl > 1e-6 { (tx[i] * dy - ty[i] * dx).abs() / dl } else { (tx[i] * tx[i] + ty[i] * ty[i]).sqrt() };
                hws[i] = (arc[i] * across * 1.12 + 0.16).max(0.22) + rim;
            }
            let far = !closed && face < 0.0;
            let group = k * 2 + far as usize;
            let depth = depth / NP as f32;
            gdepth[group] += depth;
            gcount[group] += 1.0;
            strips.push(Strip { pts, hws, f, phi, ring, depth, far, group });
        }
    }
    for k in 0..petals * 2 {
        if gcount[k] > 0.0 {
            gdepth[k] /= gcount[k];
        }
    }
    let layer = |s: &Strip| -> usize {
        if s.far {
            s.ring
        } else {
            2 * rings - 1 - s.ring
        }
    };
    let mut order = [0usize; MAXP * STRIPS];
    let n = strips.len();
    for (k, o) in order.iter_mut().enumerate().take(n) {
        *o = k;
    }
    order[..n].sort_unstable_by(|&x, &y| {
        let (sx, sy) = (&strips[x], &strips[y]);
        layer(sx)
            .cmp(&layer(sy))
            .then(gdepth[sx.group].total_cmp(&gdepth[sy.group]))
            .then(sx.group.cmp(&sy.group))
            .then(sx.depth.total_cmp(&sy.depth))
    });

    let (pal, ripe, bright) = (b.pal, b.ripe, b.bright);
    let dim = 0.55 + 0.45 * bright;
    let inv = 1.0 / STRIPS as f32;
    let petal_seed = b.seed as u32;
    let show = if form.stamens { smooth(0.25, 0.6, o) } else { 0.0 }; // stamens: visible when looking down into an open cup
    let mut stamens_done = show <= 0.0 || a3[2] < 0.05;
    let mut group = usize::MAX;
    // Paint nearest first. The stamens stand between the near wall and the far one.
    for &k in order[..n].iter().rev() {
        let s = &strips[k];
        if !stamens_done && s.far {
            stamens(g, cv, [cx, cy], a3, u3, v3, spin, size * 0.3 * show, o, pal.anther, bright);
            stamens_done = true;
        }
        if s.group != group {
            group = s.group;
            cv.id = cv.id.wrapping_add(1);
        }
        let id = cv.id;
        let p = &prof[s.ring];
        // Skip what cannot be seen: from the side, the lower part of the far wall hides behind the near
        // wall; and low in the cup the outer petals close right around the inner ones.
        let from = if s.far {
            ((0.72 - a3[2]).max(0.0).min(0.6) * (NP - 1) as f32) as usize
        } else if s.ring > 0 {
            3
        } else {
            0
        };
        brush(g, &s.pts[from..], &s.hws[from..], &AVP[from..], |i, a, q, hw| {
            if cv.lum[i] >= 0.0 {
                return; // a nearer petal, or a nearer flower, already covers this cell
            }
            let q = q * hw / (hw - rim);
            if q > 1.0 || q < -1.0 {
                // just outside the petal: a soft shadow on whatever is painted here later, once per petal
                if cv.stamp[i] != id {
                    cv.stamp[i] = id;
                    cv.veil[i] = (cv.veil[i] * SHADOW).max(FLOOR);
                }
                return;
            }
            let qq = s.f + q * inv; // position across the whole petal, -1..1
            let aq = qq.abs();
            if form.fringe {
                // a fringed petal: little teeth nibbled out of the edge, deeper toward the tip
                let tooth = (hash3((a * 34.0) as u32, (qq > 0.0) as u32, petal_seed + s.group as u32) & 3) as f32;
                if aq > 1.0 - 0.05 * tooth * smooth(0.3, 0.65, a) {
                    return;
                }
            }
            let own = if cv.stamp[i] == id && cv.veil[i] > FLOOR { 1.0 / SHADOW } else { 1.0 }; // a petal does not shade itself
            let x = a * (NP - 1) as f32;
            let i0 = (x as usize).min(NP - 2);
            let fr = x - i0 as f32;
            let psi = s.phi + qq * (p.be[i0] + (p.be[i0 + 1] - p.be[i0]) * fr);
            let (sp, cp) = (fsin(psi), fcos(psi));
            // light falling on the curved wall of the cup
            let nl = (p.ct[i0] + (p.ct[i0 + 1] - p.ct[i0]) * fr) * (cp * lu + sp * lv) - (p.st[i0] + (p.st[i0 + 1] - p.st[i0]) * fr) * la;
            let mut c = pal.base;
            mix(&mut c, pal.mid, smooth(0.02, 0.38, a));
            mix(&mut c, pal.tip, (a - 0.62) * 1.5 + (aq - 0.72) * 1.3);
            if let Some(e) = pal.edge {
                mix(&mut c, e, smooth(0.5, 0.92, aq + 0.5 * (a - 0.55)) * smooth(0.1, 0.4, a));
            }
            let v;
            if s.far {
                // inside the cup: darker the deeper you look, with the eye at the bottom
                let w = (0.5 - 0.5 * nl).max(0.0);
                v = (0.24 + 0.62 * w * w.sqrt()) * (0.45 + 0.55 * smooth(0.15, 0.95, a));
                if form.eye {
                    if let Some(h) = pal.halo {
                        mix(&mut c, h, 1.0 - smooth(0.2, 0.36, a));
                    }
                    mix(&mut c, pal.eye, 1.0 - smooth(0.1, 0.26, a));
                }
            } else {
                let w = (0.5 + 0.5 * nl).max(0.0);
                let mut l = (0.27 + 0.73 * w * w.sqrt()) * (0.8 + 0.25 * sat(a * 2.5)); // the base of the cup is in shade
                if aq > 0.86 {
                    l *= 1.12 - 1.4 * form.edge; // thin petal edge catching the light (a dark outline on a rose)
                } else if form.edge == 0.0 && aq < 0.06 && a > 0.12 && a < 0.9 {
                    l *= 0.86; // midrib
                }
                if a > 0.86 && aq < 0.8 {
                    l *= 1.0 + 0.5 * form.edge; // the rolled lip of a rose petal
                }
                v = l;
                if let Some(fl) = pal.flame {
                    mix(&mut c, fl, (1.0 - smooth(0.1, 0.55, aq)) * (1.0 - smooth(0.35, 0.9, a)) * 0.85);
                }
                mix(&mut c, pal.sheen, sat((nl - 0.68) * 2.4) * (1.0 - 0.5 * aq)); // satin highlight
            }
            if ripe < 1.0 {
                // a young bud is green; colour creeps down from the tips as it ripens
                mix(&mut c, BUD, 1.0 - sat(ripe * sat(0.25 + a * 1.6) + ripe * ripe * 0.75));
            }
            cv.set(i, sat(v) * bright * own, scale(c, dim));
        });
    }
    if !stamens_done {
        stamens(g, cv, [cx, cy], a3, u3, v3, spin, size * 0.3 * show, o, pal.anther, bright);
    }
}

/// Six stamens around the pistil at the bottom of the cup.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn stamens(g: &Grid, cv: &mut Canvas, c: P2, a3: V3, u3: V3, v3: V3, spin: f32, ln: f32, o: f32, anther: V3, bright: f32) {
    let line = |cv: &mut Canvas, p0: P2, p1: P2, w0: f32, w1: f32, lum: f32, col: V3| {
        brush(g, &[p0, p1], &[w0, w1], &[0.0, 1.0], |i, _a, _q, _hw| {
            if cv.lum[i] < 0.0 {
                cv.set(i, lum * bright, col);
            }
        });
    };
    // nearest first: the pistil in the middle, then each anther and the filament that carries it
    for k in (0..7).rev() {
        let pistil = k == 6;
        let (sp, cp) = (spin + k as f32 * (PI / 3.0) + 0.5).sin_cos();
        let out = if pistil { 0.0 } else { 0.3 + 0.3 * o }; // stamens splay out around the pistil
        let dx = a3[0] + (u3[0] * cp + v3[0] * sp) * out;
        let dy = a3[1] + (u3[1] * cp + v3[1] * sp) * out;
        let (ex, ey) = (c[0] + dx * ln, c[1] + dy * ln);
        if pistil {
            line(cv, [ex, ey], [ex + dx * 1.2, ey + dy * 1.2], 0.8, 0.7, 0.85, STIGMA);
            line(cv, c, [ex, ey], 0.6, 0.5, 0.5, PISTIL);
        } else {
            line(cv, [ex - dx * ln * 0.3, ey - dy * ln * 0.3], [ex + dx * ln * 0.12, ey + dy * ln * 0.12], 0.5, 0.45, 0.9, anther);
            line(cv, c, [ex, ey], 0.25, 0.2, 0.5, FILAMENT);
        }
    }
}

// ---------------------------------------------------------------- the bouquet
/// One flower of the arrangement, in design units, listed back to front.
#[derive(Clone, Copy)]
struct Spec {
    x: f32,
    y: f32,      // where the cup sits on its stem
    len: f32,    // petal length
    lean: f32,   // how much the cup tips toward the viewer
    pal: usize,
    form: usize,
    bright: f32, // flowers further back are dimmer
    open: f32,   // how wide it opens
}

#[allow(clippy::too_many_arguments)]
const fn bloom(x: f32, y: f32, len: f32, lean: f32, pal: usize, form: usize, bright: f32, open: f32) -> Spec {
    Spec { x, y, len, lean, pal, form, bright, open }
}

// A full dome, not a crowd: four rows of blooms, each row lower, nearer and a little larger than the
// one behind it and set in its gaps so little shows between them. Every one of them opens.
// Mostly classic cups; a handful of other kinds for variety.
#[rustfmt::skip]
static SPECS: [Spec; 17] = [
    bloom(-33.0, 45.0, 28.0, 0.08, YELLOW, CUP, 0.76, 0.42),
    bloom(-11.0, 41.0, 28.5, 0.05, PURPLE, LILY, 0.76, 0.50),
    bloom(11.0, 40.0, 28.5, 0.08, WHITE, CUP, 0.76, 0.40),
    bloom(33.0, 44.0, 28.0, 0.10, MAGENTA, CUP, 0.76, 0.42),
    bloom(-57.0, 74.0, 31.0, 0.12, PEACH, FRINGED, 0.86, 0.45),
    bloom(-34.0, 70.0, 31.5, 0.10, RED, CUP, 0.86, 0.40),
    bloom(-11.0, 67.0, 31.5, 0.15, LILAC, CUP, 0.86, 0.45),
    bloom(12.0, 66.0, 31.5, 0.12, ORANGE, CUP, 0.86, 0.45),
    bloom(35.0, 69.0, 31.5, 0.12, PINK, CUP, 0.86, 0.42),
    bloom(58.0, 73.0, 31.0, 0.12, PURPLE, CUP, 0.86, 0.42),
    bloom(-46.0, 98.0, 35.0, 0.25, CORAL, DOUBLE, 0.96, 0.48),
    bloom(-23.0, 95.0, 35.5, 0.20, RED, CUP, 0.96, 0.44),
    bloom(0.0, 93.0, 36.0, 0.22, WHITE, CUP, 0.96, 0.45),
    bloom(23.0, 94.0, 35.5, 0.20, YELLOW, CUP, 0.96, 0.45),
    bloom(46.0, 97.0, 35.0, 0.25, PINK, LILY, 0.96, 0.50),
    bloom(-12.0, 120.0, 36.5, 0.30, MAGENTA, CUP, 1.00, 0.46),
    bloom(12.0, 121.0, 36.5, 0.30, FLAME, CUP, 1.00, 0.46),
];

struct Flower {
    // layout, in world units
    pos: P2, // where the cup sits when nothing pushes it
    len: f32,
    lean: f32,
    tilt: f32, // turns the cup sideways on the screen (radians); roses each face a different way
    bright: f32,
    open: f32,
    form: usize,
    base: P2, // the stem at the tie
    foot: P2, // its cut end below the tie
    bulge: f32,
    reach: f32, // length of the stem
    stiff: f32, // how briskly it springs back
    start: f32,
    end: f32,
    t_open: f32,
    hidden: bool,
    pal: usize,
    // live state: how far the pointer has pushed the cup sideways, and how fast it is moving
    sway: f32,
    sway_v: f32,
}

struct Scene {
    grid: Grid,
    still: Grid, // the same grid with no wind in it, for the greeting
    cv: Canvas,
    cells: Vec<u8>,
    glyphs: Vec<u8>,
    start: [u8; 8],
    count: [u8; 8],
    specs: Vec<Spec>,
    flowers: Vec<Flower>,
    leaves: Vec<Leaf>,
    dust: Vec<f32>, // brightness of the background specks, per cell
    scale: f32,     // design units -> rows
    oy: f32,        // rows above the bouquet
    focus: [f32; 3], // where the warm light behind the bouquet sits: height from the top, half width, half height (fractions of the screen)
    seed: u32,
    opened: Option<f64>, // when the greeting was clicked away and the bouquet began to grow
    ptr: P2,
    ptr_live: bool,
    gust: f32, // the whole bouquet leaning after a stroke of the pointer
    gust_v: f32,
    lag: [f32; 3], // the same lean arriving later and later up the stems
    t_last: f64,
    flower: u32,     // 0 = tulips, 1 = navy roses, 2 = maroon roses, 3 = coral peonies
}

const LIGHT: V3 = [-0.5, -0.6, 0.62]; // from the upper left, in front

impl Scene {
    fn new(seed: u32) -> Scene {
        let mut glyphs = Vec::new();
        let (mut start, mut count) = ([0u8; 8], [0u8; 8]);
        for (k, bucket) in RAMP.iter().enumerate() {
            start[k] = glyphs.len() as u8;
            count[k] = bucket.len() as u8;
            glyphs.extend_from_slice(bucket);
        }
        Scene {
            grid: Grid { cols: 0, rows: 0, shift: Vec::new() },
            still: Grid { cols: 0, rows: 0, shift: Vec::new() },
            cv: Canvas::new(0),
            cells: Vec::new(),
            glyphs,
            start,
            count,
            specs: SPECS.to_vec(),
            flowers: Vec::new(),
            leaves: Vec::new(),
            dust: Vec::new(),
            scale: 1.0,
            oy: 0.0,
            focus: [0.45, 0.4, 0.4],
            seed,
            opened: None,
            ptr: [0.0, 0.0],
            ptr_live: false,
            gust: 0.0,
            gust_v: 0.0,
            lag: [0.0; 3],
            t_last: 0.0,
            flower: 0,
        }
    }

    fn resize(&mut self, cols: usize, rows: usize) {
        let n = cols * rows;
        self.grid = Grid { cols, rows, shift: vec![0.0; rows] };
        self.still = Grid { cols, rows, shift: vec![0.0; rows] };
        self.cv = Canvas::new(n);
        self.cells = vec![0; n * 4];
        self.layout();
        // a cloud of faint specks behind the flowers, thinning out toward the edges
        let (s, oy, half) = (self.scale, self.oy, cols as f32 * 0.5);
        let wide = (cols as f32 / s * 0.21).max(40.0);
        self.dust = vec![0.0; n];
        for r in 0..rows {
            for c in 0..cols {
                if hash3(r as u32, c as u32, 1) % 100 < 35 {
                    let (x, y) = ((c as f32 + 0.5 - half) * 0.5 / s, (r as f32 + 0.5 - oy) / s);
                    let d2 = (x / wide) * (x / wide) + ((y - 75.0) / 80.0) * ((y - 75.0) / 80.0);
                    self.dust[r * cols + c] = 0.13 * (-d2 * 1.6).exp();
                }
            }
        }
    }

    /// Place the bouquet for the current grid: scale it to fit, run the stems up from the tie, and
    /// hang the leaves on them. Colours and sway survive a re-layout.
    fn layout(&mut self) {
        let (cols, rows) = (self.grid.cols as f32, self.grid.rows as f32);
        let aspect = cols * 0.5 / rows; // width / height of the view
        let (s, squeeze) = if aspect >= DESIGN_W / DESIGN_H {
            (rows / DESIGN_H, 1.0) // wide: the flowers fill the height and the stems run off the bottom
        } else {
            // narrow: gather the flowers closer together and show the whole bouquet, bow and all
            let q = (aspect * FULL_H / DESIGN_W).max(0.72).min(1.0);
            ((rows / (FULL_H + 10.0)).min(cols * 0.5 / (DESIGN_W * q)), q)
        };
        let oy = ((rows - FULL_H * s) * 0.5).max(0.0);
        self.scale = s;
        self.oy = oy;
        // the blooms span roughly y 10..150 and x -75..75 in design units; the light sits in their middle
        self.focus = [(oy + 82.0 * s) / rows, 78.0 * squeeze * s / (cols * 0.5), 100.0 * s / rows];
        let keep = self.flowers.len() == self.specs.len();
        let kind = self.flower.checked_sub(1).map(|k| &KINDS[k as usize]); // None: tulips
        let rose = kind.is_some();
        let mut flowers = Vec::with_capacity(self.specs.len());
        let mut leaves = Vec::new();
        for (i, sp) in self.specs.iter().enumerate() {
            let k = i as u32;
            let sign = if sp.x < 0.0 { -1.0 } else { 1.0 };
            let bulge = 4.0 * sign * if k % 2 == 1 { 1.0 } else { -0.6 } * s;
            let start = 0.05 + 0.06 * k as f32; // the stems set off one after another
            let end = start + STEM_DUR;
            let t_open = (3.0 + 2.0 * rnd(i as u32 * 7 + 1)).max(end + 0.6); // never before the stem has arrived
            let pos = [sp.x * squeeze * s, oy + sp.y * s];
            let base = [sp.x * 0.12 * squeeze * s, oy + TIE_Y * s];
            // below the tie the stem keeps going, so the bundle crosses over and fans out again
            let (dx, dy) = (base[0] - pos[0], (base[1] - pos[1]).max(1e-3));
            let flen = (25.0 + 9.0 * rnd(i as u32 * 13 + 5)) * s;
            let foot = [base[0] + dx / dy * flen * 0.9, base[1] + flen];
            let hidden = sp.len <= 0.0;
            if !hidden {
                // tulip leaves spring from low on the stem; the stretch under the flower stays bare
                let path = curve(base, pos, bulge, 1.0);
                let front = sp.bright > 0.95;
                let fv0 = ((TIE_Y - (DESIGN_H - 4.0)) / (TIE_Y - sp.y)).max(0.04).min(0.6);
                for j in 0..(if front { 2u32 } else { 1 }) {
                    let sd = i as u32 * 31 + j * 7 + 3;
                    if rose {
                        // A rose leaf is three small toothed leaflets joined at one point, not one long blade
                        // like a tulip's. It sits higher up the stem and angles away from it.
                        let rfrac = (fv0 + (0.42 + 0.26 * j as f32 + 0.12 * rnd(sd)) * (1.0 - fv0)).max(0.1).min(0.9);
                        let (_, _, sa) = path_at(&path, rfrac);
                        let outward = if sp.x.abs() < 6.0 { if k.is_multiple_of(2) { -1.0 } else { 1.0 } } else { sign };
                        let side = if j == 0 { outward } else { -outward };
                        let swing = side * rad(46.0 + 14.0 * rnd(sd + 1));
                        for (m, (turn, share)) in [(0.0f32, 1.0f32), (-0.80, 0.76), (0.80, 0.76)].into_iter().enumerate() {
                            let (dang, sdm) = (swing + turn, sd + 40 * (m as u32 + 1));
                            leaves.push(Leaf {
                                owner: i,
                                frac: rfrac,
                                dang,
                                dir: if (sa + dang).cos() >= 0.0 { 1.0 } else { -1.0 },
                                seed: sdm as f32,
                                len: (17.0 + 4.0 * rnd(sdm + 2)) * share * s,
                                wid: (6.4 + 1.2 * rnd(sdm + 3)) * share * s,
                                droop: rad(10.0 + 14.0 * rnd(sdm + 4)),
                                kink: 0.0,
                                kink_at: 0.7,
                                twist: 0.15,
                                phase: (rnd(sdm + 9) - 0.5) * 0.3,
                                old: false,
                                t_at: start + STEM_DUR * (1.0 - (1.0 - rfrac).cbrt()),
                                shade: 0.64 + (sp.bright - 0.76) / 0.24 * 0.36,
                                front: front && j == 0,
                                rose: true,
                            });
                        }
                        continue;
                    }
                    let frac = (fv0 + (0.03 + 0.11 * j as f32 + 0.05 * rnd(sd)) * (1.0 - fv0)).max(0.04).min(0.82);
                    let (_, _, sa) = path_at(&path, frac);
                    let outward = if sp.x.abs() < 6.0 { if k.is_multiple_of(2) { -1.0 } else { 1.0 } } else { sign };
                    let side = if j == 0 { outward } else { -outward };
                    let dang = side * rad(4.0 + rnd(sd + 1) * 10.0);
                    leaves.push(Leaf {
                        owner: i,
                        frac,
                        dang,
                        dir: if (sa + dang).cos() >= 0.0 { 1.0 } else { -1.0 },
                        seed: sd as f32,
                        len: (58.0 - 8.0 * j as f32) * (0.9 + rnd(sd + 2) * 0.3) * if front { 0.95 } else { 1.12 } * s,
                        wid: (5.6 + rnd(sd + 3) * 2.4) * s,
                        droop: rad(8.0 + rnd(sd + 4) * 34.0),
                        kink: if rnd(sd + 5) < 0.18 { rad(30.0 + rnd(sd + 6) * 40.0) } else { 0.0 },
                        kink_at: 0.6 + rnd(sd + 7) * 0.25,
                        twist: 0.2 + rnd(sd + 8) * 0.9,
                        phase: (rnd(sd + 9) - 0.5) * 0.8,
                        old: rnd(sd + 10) < 0.2,
                        t_at: start + STEM_DUR * (1.0 - (1.0 - frac).cbrt()),
                        shade: 0.64 + (sp.bright - 0.76) / 0.24 * 0.36,
                        front: front && j == 0,
                        rose: false,
                    });
                }
            }
            let (pal, sway, sway_v) = if keep {
                let f: &Flower = &self.flowers[i];
                (f.pal, f.sway, f.sway_v)
            } else {
                let p = (sp.pal + self.seed as usize) % TULIP_PALS;
                (kind.map_or(p, |k| k.pals[p % 2]), 0.0, 0.0)
            };
            flowers.push(Flower {
                pos,
                len: sp.len * s * kind.map_or(1.0, |k| k.size),
                lean: (if rose { 0.40 + 0.16 * rnd(i as u32 * 11 + 3) } else { sp.lean }).max(-0.95).min(0.95), // each rose faces a different way: some toward us, some more side-on
                tilt: if rose { (rnd(i as u32 * 13 + 7) - 0.5) * 0.6 } else { 0.0 },
                bright: sp.bright,
                open: kind.map_or(sp.open, |k| k.open),
                form: kind.map_or(sp.form % FORMS.len(), |k| k.form),
                base,
                foot,
                bulge,
                reach: (dx * dx + dy * dy).sqrt(),
                stiff: 7.0 + 5.0 * rnd(i as u32 * 17 + 1),
                start,
                end,
                t_open,
                hidden,
                pal,
                sway,
                sway_v,
            });
        }
        self.flowers = flowers;
        self.leaves = leaves;
    }

    /// Advance to time `t` (seconds) and repaint. The pointer is given in cell coordinates;
    /// `on` says whether there is one (a hovering mouse or a finger on the glass).
    fn frame(&mut self, t: f64, pc: f32, pr: f32, on: f32) {
        let dt = ((t - self.t_last) as f32).max(0.0).min(0.1);
        self.t_last = t;
        let (s, oy) = (self.scale, self.oy);
        let (cols, rows) = (self.grid.cols, self.grid.rows);
        let half = cols as f32 * 0.5;
        let th = t.max(0.0).min(1.0e5) as f32; // seconds since the page appeared
        let tg = self.opened.map_or(-1.0, |at| (t - at).max(0.0).min(1.0e5) as f32); // seconds since the bouquet was opened
        let tw = (t % WAVE_PERIOD as f64) as f32;
        let ts = (t % 3600.0) as f32;
        let rim = 0.45 + 0.4 * s.min(1.2);
        // the light drifts a little, so the shading never sits quite still
        let light = norm([LIGHT[0] + 0.16 * wave(tw, 1.0, 0.0), LIGHT[1] + 0.06 * wave(tw, 1.0, 1.3), LIGHT[2]]);
        let lx = (-light[0] * 2.0).max(-1.0).min(1.0);

        // ---- the pointer stirs the air: how fast is it moving sideways, in units per second?
        let here = [(pc - half) * 0.5, pr];
        let live = on > 0.5;
        let vx = if live && self.ptr_live && dt > 0.0 { ((here[0] - self.ptr[0]) / dt).max(-320.0).min(320.0) } else { 0.0 };
        self.ptr = here;
        self.ptr_live = live;
        // A stroke of the pointer is a gust: the bouquet leans with it, swings back past upright and
        // settles. While the pointer rests over the page the bouquet also leans a little toward it.
        let follow = if live { (here[0] / (70.0 * s)).max(-1.0).min(1.0) * 3.2 * s } else { 0.0 };
        let room = (1.0 - (self.gust / (8.0 * s)).powi(2)).max(0.0); // the further it leans, the harder to push
        self.gust_v += (vx * 0.42 * room - 6.5 * (self.gust - follow) - 2.0 * self.gust_v) * dt;
        self.gust += self.gust_v * dt;
        // the lean travels up the stems: each level follows the one below a moment later, so the tips trail
        let ease = 1.0 - (-dt / 0.11).exp();
        let mut below = self.gust;
        for l in self.lag.iter_mut() {
            *l += (below - *l) * ease;
            below = *l;
        }
        let (gust, lag) = (self.gust, self.lag);

        // ---- wind: the higher above the tie, the more a row sways
        let tie = oy + 170.0 * s;
        for r in 0..rows {
            let h = sat((tie - (r as f32 + 0.5)) / (140.0 * s));
            let w = tw - 0.4 * h;
            let sway = WIND * s * (0.6 * wave(w, 2.0, 0.0) + 0.3 * wave(w, 3.0, 1.0) + 0.1 * wave(w, 5.0, 2.0));
            let level = h * 3.0;
            let k = (level as usize).min(2);
            let from = if k == 0 { gust } else { lag[k - 1] };
            let push = from + (lag[k] - from) * (level - k as f32);
            self.grid.shift[r] = (sway + push) * h.powf(1.5);
        }

        let Scene { grid, still, cv, cells, flowers, leaves, dust, start, count, .. } = self;
        let (start, count) = (*start, *count);
        cv.clear();

        if tg >= 0.0 {
            // ---- every cup drifts a little on its own, and one the pointer brushes past is carried
            // along with it before it rocks back on its stem
            let mut paths: Vec<[P2; STEM_N]> = Vec::with_capacity(flowers.len());
            for (i, f) in flowers.iter_mut().enumerate() {
                let off = f.sway + 1.3 * s * (0.6 * wave(tw, 2.0, i as f32 * 1.7) + 0.4 * wave(tw, 3.0, i as f32 * 2.9));
                let tip = [f.pos[0] + off, f.pos[1] + off * off / (2.0 * f.reach)]; // a bent stem also dips
                let path = curve(f.base, tip, f.bulge, 1.0);
                let (_, _, top) = path_at(&path, 1.0);
                let mid = [tip[0] + top.cos() * f.len * 0.42, tip[1] + top.sin() * f.len * 0.42];
                let row = (mid[1].max(0.0) as usize).min(rows.saturating_sub(1));
                let (dx, dy) = (here[0] - (mid[0] + grid.shift[row]), here[1] - mid[1]);
                let touch = 1.0 - smooth(f.len * 0.6, f.len * 2.4, (dx * dx + dy * dy).sqrt());
                f.sway_v += (vx * touch * 1.5 - f.stiff * f.sway - 2.2 * f.sway_v) * dt;
                f.sway = (f.sway + f.sway_v * dt).max(-0.3 * f.len).min(0.3 * f.len);
                paths.push(path);
            }

            // ---- flowers, nearest first
            for (i, (f, path)) in flowers.iter().zip(paths.iter()).enumerate().rev() {
                if f.hidden || tg < f.end {
                    continue; // a flower appears only once its stem has reached full height
                }
                // it arrives as a small green bud, colours, swells and opens, and from then on breathes
                let swell = smooth(f.end, f.end + 0.6, tg);
                let ripe = smooth(f.t_open - 1.0, f.t_open + 0.3, tg);
                let opening = smooth(f.t_open, f.t_open + 1.6, tg);
                let ph = ((tg - f.t_open - 3.0) / BREATH).fract();
                let breathe = BREATH_DEPTH * (0.5 - 0.5 * (TAU * ph + i as f32 * 0.9).cos()) * smooth(f.t_open + 1.6, f.t_open + 3.0, tg);
                let openness = opening * f.open * (1.0 - breathe);
                let size = f.len * (0.35 + 0.65 * swell) * (0.6 + 0.4 * opening.max(ripe * 0.7));
                // the cup carries on from its stem, tips toward us, nods a little, and leans into a push
                let (_, _, top) = path_at(path, 1.0);
                let top = top + f.tilt;
                let flat = (1.0 - f.lean * f.lean).sqrt();
                let axis = [
                    top.cos() * flat + 0.04 * wave(tw, 3.0, i as f32) + 0.5 * f.sway / f.reach + 0.02 * (lag[2] - lag[0]) / s,
                    top.sin() * flat,
                    f.lean + 0.03 * wave(tw, 2.0, i as f32 + 1.0),
                ];
                let b = Bloom {
                    center: path[STEM_N - 1],
                    axis,
                    size,
                    open: openness,
                    ripe,
                    seed: (i * 7 + 3) as f32,
                    pal: &PALS[f.pal],
                    form: &FORMS[f.form],
                    bright: f.bright,
                };
                tulip(grid, cv, light, tw, rim, &b);
            }

            // ---- then the bow, the leaves that hang in front of the stems, the stems, the other leaves
            let tied = tie < rows as f32 + 6.0 * s; // is the tie on screen?
            if tied && tg > 0.2 {
                ribbon(grid, cv, s, oy, tw, rim * 0.7, 0.35 + 0.65 * smooth(0.2, 0.9, tg));
            }
            let grow_of = |f: &Flower| 1.0 - (1.0 - sat((tg - f.start) / STEM_DUR)).powi(3); // quick at first, then easing off
            let leaf_at = |l: &Leaf| (path_at(&paths[l.owner], l.frac), (flowers[l.owner].sway * 0.012 + (lag[1] - gust) * 0.03) / s);
            for l in leaves.iter().rev().filter(|l| l.front) {
                let (at, push) = leaf_at(l);
                leaf(grid, cv, l, at, push, tw, smooth(l.t_at, l.t_at + 0.55, tg), rim);
            }
            for (f, path) in flowers.iter().zip(paths.iter()).rev().filter(|(f, _)| !f.hidden) {
                let (w0, w1) = (1.25 * s, 0.95 * s);
                let gr = grow_of(f);
                tube(grid, cv, &curve(f.base, path[STEM_N - 1], f.bulge, gr), w0, w1, STEM, rim * 0.7, lx);
                if tied {
                    let end = [f.base[0] + (f.foot[0] - f.base[0]) * gr, f.base[1] + (f.foot[1] - f.base[1]) * gr];
                    tube(grid, cv, &[f.base, end], w0, w0 * 0.92, STEM, rim * 0.7, lx);
                }
            }
            for l in leaves.iter().rev().filter(|l| !l.front) {
                let (at, push) = leaf_at(l);
                leaf(grid, cv, l, at, push, tw, smooth(l.t_at, l.t_at + 0.55, tg), rim);
            }
        }

        // ---- the greeting: alone on the page until it is clicked away, then fading behind the stems
        let gone = if tg < 0.0 { 0.0 } else { smooth(0.0, 1.4, tg) };
        if gone < 1.0 {
            greeting(still, cv, th, gone);
        }

        // ---- pack: brightness -> glyph, colour -> bytes. Cells nothing was painted in show the dust,
        // and here and there a firefly: gold specks in the dark that climb a row every quarter second.
        let fade = smooth(0.0, 0.25, th);
        let fly = 0.5 * smooth(0.6, 2.2, th);
        let (climb, beat) = ((ts * 2.5) as u32, (ts * 10.0) as u32);
        for r in 0..rows {
            for c in 0..cols {
                let i = r * cols + c;
                let j = i * 3;
                let (mut l, mut col) = if cv.lum[i] >= 0.0 { (cv.lum[i], [cv.rgb[j], cv.rgb[j + 1], cv.rgb[j + 2]]) } else { (dust[i] * cv.veil[i], DUST) };
                if l < 0.1 && fly > 0.0 && hash3(c as u32, r as u32 + climb, 77) % 1000 < 2 {
                    (l, col) = (fly, FIREFLY);
                }
                l *= fade;
                let mut level = 0;
                while level < LEVELS.len() && l >= LEVELS[level] {
                    level += 1;
                }
                let o = i * 4;
                if level == 0 {
                    cells[o + 3] = 0;
                    continue;
                }
                let glyph = start[level] as u32 + hash3(r as u32, c as u32, beat) % count[level] as u32;
                let k = (0.45 + 0.75 * l) * 1.6 * 255.0;
                cells[o] = (col[0] * k).min(255.0) as u8;
                cells[o + 1] = (col[1] * k).min(255.0) as u8;
                cells[o + 2] = (col[2] * k).min(255.0) as u8;
                cells[o + 3] = glyph as u8;
            }
        }
    }
}

// ---------------------------------------------------------------- exports (called from the page)
struct Shared(UnsafeCell<Option<Scene>>);
// SAFETY: WebAssembly here is single threaded; the page calls in from one thread only.
unsafe impl Sync for Shared {}
static SCENE: Shared = Shared(UnsafeCell::new(None));

fn scene() -> &'static mut Scene {
    // SAFETY: see `Shared`; no call re-enters while another holds the reference.
    let slot = unsafe { &mut *SCENE.0.get() };
    slot.get_or_insert_with(|| Scene::new(0))
}

/// Set the size of the character grid (and the seed that picks the colours). Call again on resize:
/// the flowers keep their colours and their sway.
#[no_mangle]
pub extern "C" fn init(cols: u32, rows: u32, seed: u32) {
    let sc = scene();
    if sc.grid.cols == 0 {
        *sc = Scene::new(seed);
    }
    sc.resize((cols as usize).clamp(8, 1024), (rows as usize).clamp(8, 1024));
}

/// Click the greeting away: from time `t` (seconds) the bouquet grows. Later calls change nothing.
#[no_mangle]
pub extern "C" fn open(t: f64) {
    let sc = scene();
    if sc.grid.cols > 0 && sc.opened.is_none() {
        sc.opened = Some(t);
    }
}

/// Paint the frame for time `t` in seconds. The pointer is in cell coordinates; `on` is 1 while a
/// mouse hovers over the page or a finger touches it. Returns the cells: cols x rows x RGBA8
/// (colour, glyph index).
#[no_mangle]
pub extern "C" fn frame(t: f64, px: f32, py: f32, on: f32) -> *const u8 {
    let sc = scene();
    if sc.grid.cols == 0 {
        return core::ptr::null();
    }
    sc.frame(t, px, py, on);
    sc.cells.as_ptr()
}

/// The glyphs, in index order (ASCII bytes), for the page to rasterise into an atlas.
#[no_mangle]
pub extern "C" fn glyphs() -> *const u8 {
    scene().glyphs.as_ptr()
}

#[no_mangle]
pub extern "C" fn glyph_count() -> u32 {
    scene().glyphs.len() as u32
}

/// Where the warm light behind the bouquet sits, as fractions of the screen: 0 = its height from
/// the top, 1 = its half width, 2 = its half height. It is centred across the screen.
#[no_mangle]
pub extern "C" fn glow_geom(k: u32) -> f32 {
    scene().focus[(k as usize).min(2)]
}

/// Choose the flower: 0 = tulips, 1 = navy roses, 2 = maroon roses, 3 = coral peonies.
/// Takes effect at once.
#[no_mangle]
pub extern "C" fn set_flower(kind: u32) {
    let sc = scene();
    sc.flower = kind.min(3);
    if sc.grid.cols > 0 {
        sc.flowers.clear(); // drop live state so the new kind and colours take effect
        sc.layout();
    }
}

/// Move or restyle one flower (design units; `len` <= 0 hides it). For experiments from the console.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub extern "C" fn pose(i: u32, x: f32, y: f32, len: f32, lean: f32, open: f32, pal: u32, form: u32) {
    let sc = scene();
    let i = i as usize;
    if i >= sc.specs.len() {
        return;
    }
    let sp = &mut sc.specs[i];
    (sp.x, sp.y, sp.len, sp.lean, sp.open, sp.pal, sp.form) = (x, y, len, lean, open, pal as usize % PALS.len(), form as usize % FORMS.len());
    if sc.grid.cols > 0 {
        sc.flowers.clear(); // drop live state so the new colour takes effect
        sc.layout();
    }
}
