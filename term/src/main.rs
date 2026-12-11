//! Nigina's tulips in a terminal.
//!
//! The scene engine (`../src/lib.rs`) already paints a grid of character cells, each one a colour and
//! the index of a glyph, and it assumes a cell twice as tall as it is wide: the shape of a terminal
//! cell. The web page turns that grid into pixels with WebGL. This front end sends it to the terminal
//! as text instead, and only the cells that changed since the last frame.
//!
//! Any key or a click opens the bouquet. Then the mouse makes the flowers sway, `n` (or a click on the
//! hint) shows a different flower, and `q`, Esc or Ctrl-C quits. Ctrl-Z suspends.

use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossterm::event::{
    self, DisableFocusChange, DisableMouseCapture, EnableFocusChange, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers,
    MouseButton, MouseEventKind,
};
use crossterm::{cursor, queue, terminal};

/// The scene engine, compiled straight into this binary. (Linking it as a library would need an
/// `rlib` crate type, which changes the bytes of the page's wasm.)
#[path = "../../src/lib.rs"]
#[allow(dead_code)]
mod tulips;

const USAGE: &str = "\
usage: tulips [options]

  --flower tulips|maroon|peony   which flower (default: random, as on the page)
  --seed N                       colour seed (default: today's date; 0 = the original palette)
  --t SECONDS                    skip the greeting and start this far into the bouquet
  --hi SECONDS                   start this far into the greeting
  --freeze                       hold that moment
  --colors 24|256|16             colour depth (default: from COLORTERM and TERM)
  --fps N                        frames a second (default 30)
  --dump                         print one frame to stdout and exit (no raw mode)
  --size COLSxROWS               grid size for --dump (default: the terminal's)

keys: any key or a click opens the bouquet; then n = something new, q / Esc / Ctrl-C = quit";

const KINDS: [&str; 3] = ["tulips", "maroon", "peony"];
const HINT: [u8; 3] = [0xef, 0xe6, 0xd2]; // the page's button colour
const OPEN_TEXT: &str = " click or press any key to open ";
const AGAIN_TEXT: &str = " n: something new   q: quit ";

// ---------------------------------------------------------------- colour
#[derive(Clone, Copy, PartialEq, Eq)]
enum Depth {
    True,
    X256,
    X16,
}

impl Depth {
    fn detect() -> Depth {
        let colorterm = std::env::var("COLORTERM").unwrap_or_default();
        let term = std::env::var("TERM").unwrap_or_default();
        if colorterm.contains("truecolor") || colorterm.contains("24bit") {
            Depth::True
        } else if term.contains("256color") || term.contains("direct") {
            Depth::X256
        } else {
            Depth::X16
        }
    }

    fn fg(self, [r, g, b]: [u8; 3]) -> Fg {
        match self {
            Depth::True => Fg::Rgb(r, g, b),
            Depth::X256 => Fg::Idx(xterm256(r, g, b)),
            Depth::X16 => Fg::Basic(ansi16(r, g, b)),
        }
    }

    /// The SGR that paints the background black, which the bouquet is drawn for.
    fn black(self) -> &'static [u8] {
        match self {
            Depth::True => b"\x1b[48;2;0;0;0m",
            Depth::X256 => b"\x1b[48;5;16m",
            Depth::X16 => b"\x1b[40m",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fg {
    Rgb(u8, u8, u8),
    Idx(u8),
    Basic(u8),
}

impl Fg {
    fn sgr(self, out: &mut Vec<u8>) {
        let _ = match self {
            Fg::Rgb(r, g, b) => write!(out, "\x1b[38;2;{r};{g};{b}m"),
            Fg::Idx(n) => write!(out, "\x1b[38;5;{n}m"),
            Fg::Basic(n) if n < 8 => write!(out, "\x1b[{}m", 30 + n),
            Fg::Basic(n) => write!(out, "\x1b[{}m", 90 + n - 8),
        };
    }
}

fn dist2(a: [u8; 3], b: [u8; 3]) -> u32 {
    a.iter().zip(b).map(|(&x, y)| (x as i32 - y as i32).pow(2) as u32).sum()
}

/// Nearest colour in xterm's 256: the 6x6x6 cube or the grey ramp, whichever is closer.
fn xterm256(r: u8, g: u8, b: u8) -> u8 {
    const LV: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let q = |v: u8| -> usize {
        match v {
            0..48 => 0,
            48..115 => 1,
            _ => ((v as usize - 35) / 40).min(5),
        }
    };
    let (qr, qg, qb) = (q(r), q(g), q(b));
    let cube = [LV[qr], LV[qg], LV[qb]];
    let avg = (r as u32 + g as u32 + b as u32) / 3;
    let gi = (avg.saturating_sub(3) / 10).min(23) as u8;
    let gv = 8 + 10 * gi;
    if dist2([gv; 3], [r, g, b]) < dist2(cube, [r, g, b]) {
        232 + gi
    } else {
        (16 + 36 * qr + 6 * qg + qb) as u8
    }
}

/// Nearest of the 16 basic colours (xterm's defaults; terminals vary).
fn ansi16(r: u8, g: u8, b: u8) -> u8 {
    const BASIC: [[u8; 3]; 16] = [
        [0, 0, 0], [205, 0, 0], [0, 205, 0], [205, 205, 0], [0, 0, 238], [205, 0, 205], [0, 205, 205], [229, 229, 229],
        [127, 127, 127], [255, 0, 0], [0, 255, 0], [255, 255, 0], [92, 92, 255], [255, 0, 255], [0, 255, 255], [255, 255, 255],
    ];
    (0..16u8).min_by_key(|&k| dist2(BASIC[k as usize], [r, g, b])).unwrap_or(7)
}

// ---------------------------------------------------------------- cells
#[derive(Clone, Copy, PartialEq, Eq)]
struct Cell {
    ch: u8,
    fg: Fg,
}

const BLANK: Cell = Cell { ch: b' ', fg: Fg::Basic(0) };
const UNKNOWN: Cell = Cell { ch: 0, fg: Fg::Basic(0) }; // never equal to a real cell: forces a redraw

/// The engine, through the same calls the page makes.
struct Engine {
    cols: usize,
    rows: usize,
    glyphs: Vec<u8>,
}

impl Engine {
    fn new() -> Engine {
        Engine { cols: 0, rows: 0, glyphs: Vec::new() }
    }

    /// Size the engine's grid to the terminal. The engine wants at least 8 x 8.
    fn resize(&mut self, cols: usize, rows: usize, seed: u32) {
        self.cols = cols.clamp(8, 1024);
        self.rows = rows.clamp(8, 1024);
        tulips::init(self.cols as u32, self.rows as u32, seed);
        let n = tulips::glyph_count() as usize;
        // SAFETY: `glyphs` points at the engine's glyph table, `glyph_count` bytes long, built once
        // when the scene is created and never changed after.
        self.glyphs = unsafe { std::slice::from_raw_parts(tulips::glyphs(), n) }.to_vec();
    }

    /// Paint the frame for time `t` into `back` (the terminal's size, which may differ from ours).
    fn paint(&self, t: f64, ptr: &Pointer, depth: Depth, back: &mut [Cell], cols: usize) {
        let p = tulips::frame(t, ptr.col, ptr.row, if ptr.on { 1.0 } else { 0.0 });
        back.fill(BLANK);
        if p.is_null() || cols == 0 {
            return;
        }
        // SAFETY: `frame` returns the engine's cell buffer, cols x rows x RGBA8 for the size last given
        // to `init`. It is read here before anything calls into the engine again.
        let cells = unsafe { std::slice::from_raw_parts(p, self.cols * self.rows * 4) };
        let rows = back.len() / cols;
        for r in 0..rows.min(self.rows) {
            for c in 0..cols.min(self.cols) {
                let o = (r * self.cols + c) * 4;
                let glyph = cells[o + 3] as usize;
                if glyph == 0 {
                    continue;
                }
                let ch = self.glyphs.get(glyph).copied().unwrap_or(b'?');
                back[r * cols + c] = Cell { ch, fg: depth.fg([cells[o], cells[o + 1], cells[o + 2]]) };
            }
        }
    }
}

/// Write `text` centred on `row`, in the hint colour dimmed by `k`.
fn label(back: &mut [Cell], cols: usize, row: usize, text: &str, depth: Depth, k: f32) {
    let rows = back.len() / cols.max(1);
    if row >= rows || text.len() > cols {
        return;
    }
    let fg = depth.fg(HINT.map(|v| (v as f32 * k) as u8));
    let x0 = (cols - text.len()) / 2;
    for (k, ch) in text.bytes().enumerate() {
        back[row * cols + x0 + k] = Cell { ch, fg };
    }
}

/// Append the escape codes that turn `front` into `back`, and update `front`.
fn diff(out: &mut Vec<u8>, back: &[Cell], front: &mut [Cell], cols: usize) {
    let mut at: Option<usize> = None; // where the terminal's cursor is, when known
    let mut fg: Option<Fg> = None;
    for (i, (&cell, old)) in back.iter().zip(front.iter_mut()).enumerate() {
        if cell == *old {
            continue;
        }
        if at != Some(i) {
            let (r, c) = (i / cols, i % cols);
            let _ = match at {
                Some(a) if a / cols == r => write!(out, "\x1b[{}G", c + 1),
                _ => write!(out, "\x1b[{};{}H", r + 1, c + 1),
            };
        }
        if cell.ch != b' ' && fg != Some(cell.fg) {
            cell.fg.sgr(out);
            fg = Some(cell.fg);
        }
        out.push(cell.ch);
        *old = cell;
        // past the last column the terminal may be waiting to wrap: move explicitly next time
        at = ((i + 1) % cols != 0).then_some(i + 1);
    }
}

// ---------------------------------------------------------------- terminal
static ACTIVE: AtomicBool = AtomicBool::new(false);
static QUIT: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    QUIT.store(true, Ordering::Relaxed);
}

fn setup(depth: Depth) -> io::Result<()> {
    terminal::enable_raw_mode()?;
    ACTIVE.store(true, Ordering::SeqCst);
    let mut out = io::stdout();
    queue!(out, terminal::EnterAlternateScreen, cursor::Hide, EnableMouseCapture, EnableFocusChange)?;
    out.write_all(depth.black())?;
    queue!(out, terminal::Clear(terminal::ClearType::All))?;
    out.flush()
}

/// Put the terminal back. Safe to call more than once, and from the panic hook.
fn restore() {
    if !ACTIVE.swap(false, Ordering::SeqCst) {
        return;
    }
    let mut out = io::stdout();
    let _ = out.write_all(b"\x1b[0m");
    let _ = queue!(out, DisableFocusChange, DisableMouseCapture, cursor::Show, terminal::LeaveAlternateScreen);
    let _ = out.flush();
    let _ = terminal::disable_raw_mode();
}

// ---------------------------------------------------------------- options
struct Opts {
    flower: Option<usize>,
    seed: Option<u32>,
    skip: bool,
    start: f64,
    frozen: bool,
    depth: Depth,
    fps: f64,
    dump: bool,
    size: Option<(usize, usize)>,
}

fn parse() -> Result<Opts, String> {
    let mut o = Opts { flower: None, seed: None, skip: false, start: 0.0, frozen: false, depth: Depth::detect(), fps: 30.0, dump: false, size: None };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut val = || args.next().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--flower" => {
                let v = val()?;
                o.flower = Some(KINDS.iter().position(|k| *k == v).ok_or(format!("unknown flower {v}"))?);
            }
            "--seed" => o.seed = Some(val()?.parse().map_err(|_| "bad --seed")?),
            "--t" => {
                o.skip = true;
                o.start = val()?.parse().map_err(|_| "bad --t")?;
            }
            "--hi" => o.start = val()?.parse().map_err(|_| "bad --hi")?,
            "--freeze" => o.frozen = true,
            "--colors" => {
                o.depth = match val()?.as_str() {
                    "24" | "truecolor" => Depth::True,
                    "256" => Depth::X256,
                    "16" | "8" => Depth::X16,
                    v => return Err(format!("unknown --colors {v}")),
                }
            }
            "--fps" => o.fps = val()?.parse::<f64>().map_err(|_| "bad --fps")?.clamp(1.0, 120.0),
            "--dump" => o.dump = true,
            "--size" => {
                let v = val()?;
                let (c, r) = v.split_once('x').ok_or("--size wants COLSxROWS")?;
                o.size = Some((c.parse().map_err(|_| "bad --size")?, r.parse().map_err(|_| "bad --size")?));
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            _ => return Err(format!("unknown option {a}")),
        }
    }
    Ok(o)
}

/// Days since 1970 of the local calendar date, as the page computes it: the colours turn over at midnight.
fn local_day() -> u32 {
    // SAFETY: plain libc calls on values we own.
    unsafe {
        let now = libc::time(core::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        ((now + tm.tm_gmtoff) / 86_400) as u32
    }
}

fn random() -> u32 {
    let n = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    n ^ (n >> 7) ^ std::process::id()
}

// ---------------------------------------------------------------- run
struct Pointer {
    col: f32,
    row: f32,
    on: bool,
    seen: Instant,
}

fn main() {
    let o = match parse() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("tulips: {e}\n\n{USAGE}");
            std::process::exit(2);
        }
    };
    let seed = o.seed.unwrap_or_else(local_day);
    let pinned = o.flower.is_some() || o.skip || o.frozen;
    let mut flower = o.flower.unwrap_or(if pinned { 0 } else { random() as usize % KINDS.len() });
    let mut engine = Engine::new();

    if o.dump {
        let (cols, rows) = o.size.or_else(|| terminal::size().ok().map(|(c, r)| (c as usize, r as usize))).unwrap_or((120, 40));
        engine.resize(cols, rows, seed);
        tulips::set_flower(flower as u32);
        if o.skip {
            tulips::open(0.0);
        }
        let mut back = vec![BLANK; cols * rows];
        let ptr = Pointer { col: 0.0, row: 0.0, on: false, seen: Instant::now() };
        engine.paint(o.start, &ptr, o.depth, &mut back, cols);
        let mut out = Vec::new();
        for row in back.chunks(cols) {
            out.extend_from_slice(o.depth.black());
            let mut fg = None;
            for cell in row {
                if cell.ch != b' ' && fg != Some(cell.fg) {
                    cell.fg.sgr(&mut out);
                    fg = Some(cell.fg);
                }
                out.push(cell.ch);
            }
            out.extend_from_slice(b"\x1b[0m\n");
        }
        let _ = io::stdout().write_all(&out);
        return;
    }

    let (tc, tr) = match terminal::size() {
        Ok((c, r)) => (c as usize, r as usize),
        Err(e) => {
            eprintln!("tulips: needs a terminal ({e})");
            std::process::exit(1);
        }
    };
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore();
        previous(info);
    }));
    // In raw mode Ctrl-C arrives as a key; these catch `kill` and a closed terminal.
    for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: the handler only stores to an atomic.
        unsafe { libc::signal(sig, on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t) };
    }
    if let Err(e) = setup(o.depth) {
        restore();
        eprintln!("tulips: could not set up the terminal ({e})");
        std::process::exit(1);
    }

    let (mut cols, mut rows) = (tc, tr);
    engine.resize(cols, rows, seed);
    tulips::set_flower(flower as u32);
    let mut back = vec![BLANK; cols * rows];
    let mut front = vec![UNKNOWN; cols * rows];
    let mut out: Vec<u8> = Vec::with_capacity(1 << 18);

    let t0 = Instant::now();
    let clock = |now: Instant| if o.frozen { o.start } else { o.start + now.duration_since(t0).as_secs_f64() };
    let mut opened: Option<f64> = None;
    let mut ask_at = 3.0; // seconds after opening before the "something new" hint shows
    let mut ptr = Pointer { col: 0.0, row: 0.0, on: false, seen: t0 };
    let frame_time = Duration::from_secs_f64(1.0 / o.fps);
    let mut next = Instant::now();
    if o.skip {
        tulips::open(0.0);
        opened = Some(0.0);
    }

    'run: loop {
        // ---- wait for the next frame, handling input meanwhile
        loop {
            if QUIT.load(Ordering::Relaxed) {
                break 'run;
            }
            let wait = next.saturating_duration_since(Instant::now());
            if !matches!(event::poll(wait), Ok(true)) {
                if Instant::now() >= next {
                    break;
                }
                continue;
            }
            let Ok(ev) = event::read() else { continue };
            let now = Instant::now();
            let t = clock(now);
            let mut open = false;
            let mut new_flower = false;
            match ev {
                Event::Key(k) if k.kind == KeyEventKind::Press => {
                    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
                    match k.code {
                        KeyCode::Char('c') if ctrl => break 'run,
                        KeyCode::Char('z') if ctrl => {
                            restore();
                            // SAFETY: stop ourselves as the shell's job control expects; we resume here.
                            unsafe { libc::raise(libc::SIGTSTP) };
                            if setup(o.depth).is_err() {
                                break 'run;
                            }
                            front.fill(UNKNOWN);
                        }
                        KeyCode::Char('q') | KeyCode::Char('Q') | KeyCode::Esc => break 'run,
                        KeyCode::Char('n') | KeyCode::Char(' ') | KeyCode::Enter if opened.is_some() => new_flower = true,
                        _ => open = true,
                    }
                }
                Event::Mouse(m) => {
                    ptr.col = m.column as f32 + 0.5;
                    ptr.row = m.row as f32 + 0.5;
                    ptr.on = true;
                    ptr.seen = now;
                    if let MouseEventKind::Up(MouseButton::Left) = m.kind {
                        let on_hint = opened.is_some_and(|at| t - at > ask_at) && m.row as usize + 2 == rows;
                        if on_hint {
                            new_flower = true;
                        } else {
                            open = true;
                        }
                    }
                }
                Event::FocusLost => ptr.on = false,
                Event::Resize(c, r) => {
                    (cols, rows) = (c as usize, r as usize);
                    engine.resize(cols, rows, seed);
                    back = vec![BLANK; cols * rows];
                    front = vec![UNKNOWN; cols * rows];
                    out.extend_from_slice(o.depth.black());
                    let _ = queue!(out, terminal::Clear(terminal::ClearType::All));
                }
                _ => {}
            }
            if open && opened.is_none() {
                tulips::open(t);
                opened = Some(t);
            }
            if new_flower {
                flower = (flower + 1 + random() as usize % (KINDS.len() - 1)) % KINDS.len(); // any other one
                tulips::set_flower(flower as u32);
                ask_at = t - opened.unwrap_or(t) + 2.5; // the hint comes back shortly
            }
        }
        next += frame_time;
        let now = Instant::now();
        if next < now {
            next = now; // fell behind (a slow terminal): don't try to catch up
        }

        // ---- paint and send
        if ptr.on && now.duration_since(ptr.seen) > Duration::from_secs(4) {
            ptr.on = false; // a terminal never says the mouse left, so a still pointer fades out
        }
        let t = clock(now);
        let wall = now.duration_since(t0).as_secs_f32();
        engine.paint(t, &ptr, o.depth, &mut back, cols);
        let pulse = |p: f32| 0.68 + 0.32 * (0.5 + 0.5 * (wall * std::f32::consts::TAU / p).cos());
        match opened {
            None if wall > 3.0 => label(&mut back, cols, rows * 3 / 4, OPEN_TEXT, o.depth, pulse(2.6) * ((wall - 3.0) / 1.2).min(1.0)),
            Some(at) if t - at > ask_at => label(&mut back, cols, rows.saturating_sub(2), AGAIN_TEXT, o.depth, 0.9),
            _ => {}
        }
        out.extend_from_slice(b"\x1b[?2026h"); // synchronized update: the terminal shows the frame whole
        diff(&mut out, &back, &mut front, cols);
        out.extend_from_slice(b"\x1b[?2026l");
        let mut stdout = io::stdout().lock();
        if stdout.write_all(&out).and_then(|()| stdout.flush()).is_err() {
            break; // the terminal went away
        }
        out.clear();
    }
    restore();
}
