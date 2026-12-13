import WidgetKit
import SwiftUI

/// A home-screen widget: the orchid, as it is today, on a windowsill, with New York's sky behind it (its hour and its weather),
/// and a few words. The plant is a still picture (a widget cannot run the engine): Widget/orchid/ holds one transparent
/// rendering per day, made by ios/render-widget.sh. The sky is drawn here, in the same chunky blocks as in the app.
struct Entry: TimelineEntry {
    let date: Date
    let day: Int
    let line: String       // the sender's own line, if any
    let weather: Weather
    var words: String { Words.line(for: self) }
}

/// What the widget says: it changes with every hourly picture, so it reads as a small conversation over the day.
enum Words {
    static func line(for e: Entry) -> String {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = .current
        let hour = cal.component(.hour, from: e.date)
        let hello = hour < 5 ? "still up, nigina?" : hour < 12 ? "good morning, nigina." : hour < 18 ? "hello, nigina." : "good evening, nigina."
        let code = e.weather.code
        let wx = code >= 95 ? "a storm over new york." : (code >= 71 && code <= 77) || code == 85 || code == 86 ? "snow in new york." : (code >= 51 && code <= 67) || (code >= 80 && code <= 82) ? "rain in new york." : code == 45 || code == 48 ? "fog over new york." : code == 3 ? "grey over new york." : "clear skies over new york."
        let m = cal.component(.month, from: e.date), d = cal.component(.day, from: e.date)
        var all: [String]
        if m == 12 && d >= 18 && d <= 26 { all = ["merry christmas, nigina.", "santa is somewhere out there.", wx] }
        else if (m == 12 && d >= 30) || (m == 1 && d <= 2) { all = ["happy new year, nigina.", "here's to the year ahead.", wx] }
        else if m == 2 && d >= 10 && d <= 14 { all = ["happy valentine's day, nigina.", "this one is for you.", wx] }
        else { all = [hello, wx] }
        if !e.line.isEmpty { all.append(e.line) }
        return all[(Int(e.date.timeIntervalSince1970 / 3600)) % all.count]
    }
}

struct Weather: Equatable {
    var code = 0
    var cloud = 0.0
    var wind = 0.0
}

/// The first morning: 11 December 2026 (local), the same day the app counts from. Day 65 is 14 February 2027.
private let planted = DateComponents(calendar: .current, year: 2026, month: 12, day: 11).date ?? Date()
private let lastDay = 65

private func dayNumber(_ date: Date) -> Int {
    let days = Calendar.current.dateComponents([.day], from: planted, to: date).day ?? 0
    return min(lastDay, max(0, days))
}

private func orchidImage(day: Int) -> UIImage? {
    guard let path = Bundle.main.path(forResource: String(format: "orchid-%02d", day), ofType: "png") else { return nil }
    return UIImage(contentsOfFile: path)
}

/// What the widget says when the sender has set nothing: one quiet line.
private let hints = [
    "",
]

/// The line the sender wrote (see /write on the site). Empty or unreachable: the hints above.
private struct Note: Decodable {
    var line: String?
}

private func fetchNote() async -> Note? {
    guard let url = URL(string: "https://nigina.org/api/now") else { return nil }
    var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 8)
    request.setValue("no-store", forHTTPHeaderField: "cache-control")
    guard let (data, response) = try? await URLSession.shared.data(for: request),
          (response as? HTTPURLResponse)?.statusCode == 200 else { return nil }
    return try? JSONDecoder().decode(Note.self, from: data)
}

/// New York's weather right now, from open-meteo.com (free, no key). Nothing about her is sent.
private struct Forecast: Decodable {
    struct Current: Decodable {
        var weather_code: Int
        var cloud_cover: Double
        var wind_speed_10m: Double
    }
    var current: Current
}

private func fetchWeather() async -> Weather? {
    guard let url = URL(string: "https://api.open-meteo.com/v1/forecast?latitude=40.7128&longitude=-74.006&current=weather_code,cloud_cover,wind_speed_10m&timezone=America%2FNew_York") else { return nil }
    var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 8)
    request.setValue("no-store", forHTTPHeaderField: "cache-control")
    guard let (data, response) = try? await URLSession.shared.data(for: request),
          (response as? HTTPURLResponse)?.statusCode == 200,
          let f = try? JSONDecoder().decode(Forecast.self, from: data) else { return nil }
    return Weather(code: f.current.weather_code, cloud: f.current.cloud_cover / 100, wind: min(1.5, f.current.wind_speed_10m / 25))
}

private let lastWeatherKey = "lastWeather"
private func remember(_ w: Weather) {
    UserDefaults.standard.set([Double(w.code), w.cloud, w.wind], forKey: lastWeatherKey)
}
private func remembered() -> Weather {
    guard let a = UserDefaults.standard.array(forKey: lastWeatherKey) as? [Double], a.count == 3 else { return Weather() }
    return Weather(code: Int(a[0]), cloud: a[1], wind: a[2])
}

struct Provider: TimelineProvider {
    func placeholder(in context: Context) -> Entry { Entry(date: Date(), day: dayNumber(Date()), line: hints[0], weather: Weather()) }
    func getSnapshot(in context: Context, completion: @escaping (Entry) -> Void) { completion(placeholder(in: context)) }

    func getTimeline(in context: Context, completion: @escaping (Timeline<Entry>) -> Void) {
        Task {
            let note = await fetchNote()
            let fetched = await fetchWeather()
            if let fetched { remember(fetched) }
            let weather = fetched ?? remembered()
            let calendar = Calendar.current
            let start = Date()
            let written = note?.line?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            let line = written.isEmpty ? hints[0] : written
            // One picture now, then one an hour for the next day: the sky moves through the hours of New York, the plant
            // swaps to the next day's at midnight, even if the phone is not asked again.
            let topOfHour = calendar.dateInterval(of: .hour, for: start)?.start ?? start
            let entries = (0..<25).map { i -> Entry in
                let at = i == 0 ? start : topOfHour.addingTimeInterval(Double(i) * 3600)
                return Entry(date: at, day: dayNumber(at), line: line, weather: weather)
            }
            // Ask again in a couple of hours: a new line from the sender, and new weather, arrive the same day.
            completion(Timeline(entries: entries, policy: .after(start.addingTimeInterval(2 * 3600))))
        }
    }
}

// MARK: - the sky

private typealias RGB = (r: Double, g: Double, b: Double)

private func mix(_ a: RGB, _ b: RGB, _ k: Double) -> RGB { (a.r + (b.r - a.r) * k, a.g + (b.g - a.g) * k, a.b + (b.b - a.b) * k) }
private func hash(_ x: Double, _ y: Double) -> Double {
    let v = sin(x * 127.1 + y * 311.7) * 43758.5453
    return v - v.rounded(.down)
}
private func vnoise(_ x: Double, _ y: Double) -> Double {
    let ix = x.rounded(.down), iy = y.rounded(.down)
    var fx = x - ix, fy = y - iy
    fx = fx * fx * (3 - 2 * fx); fy = fy * fy * (3 - 2 * fy)
    let a = hash(ix, iy), b = hash(ix + 1, iy), c = hash(ix, iy + 1), d = hash(ix + 1, iy + 1)
    return (a + (b - a) * fx) * (1 - fy) + (c + (d - c) * fx) * fy
}

/// The hour in New York, 0..<24.
private func newYorkHour(_ date: Date) -> Double {
    var cal = Calendar(identifier: .gregorian)
    cal.timeZone = TimeZone(identifier: "America/New_York") ?? .current
    let c = cal.dateComponents([.hour, .minute], from: date)
    return Double(c.hour ?? 12) + Double(c.minute ?? 0) / 60
}

private let skyKeys: [(h: Double, top: RGB, hor: RGB)] = [
    (0, (0.03, 0.04, 0.13), (0.07, 0.08, 0.22)), (5, (0.04, 0.05, 0.16), (0.14, 0.12, 0.30)), (6.5, (0.22, 0.30, 0.58), (0.98, 0.55, 0.36)),
    (8.5, (0.28, 0.52, 0.92), (0.66, 0.82, 1.0)), (16.5, (0.26, 0.50, 0.90), (0.64, 0.80, 1.0)), (18.5, (0.30, 0.26, 0.55), (1.0, 0.52, 0.26)),
    (20, (0.08, 0.08, 0.24), (0.34, 0.16, 0.34)), (21.5, (0.03, 0.04, 0.13), (0.07, 0.08, 0.22)), (24, (0.03, 0.04, 0.13), (0.07, 0.08, 0.22)),
]

/// Where the moon is in its month: 0 new, 0.25 first quarter, 0.5 full, 0.75 last quarter.
func moonPhase(_ date: Date) -> Double {
    let jd = date.timeIntervalSince1970 / 86400 + 2440587.5
    let p = ((jd - 2451550.1) / 29.530588853).truncatingRemainder(dividingBy: 1)
    return p < 0 ? p + 1 : p
}

/// Everything the sky needs for one picture.
private struct Sky {
    let top: RGB, hor: RGB
    let cloud: Double, rain: Double, snow: Double, fog: Double
    let storm: Bool, night: Bool, clear: Bool
    let sun: (x: Double, y: Double)?, moon: (x: Double, y: Double)?
    let phase: Double
    let seed: Double

    init(weather w: Weather, date: Date) {
        let h = newYorkHour(date)
        var k = 1
        while k < skyKeys.count - 1 && skyKeys[k].h < h { k += 1 }
        let a = skyKeys[k - 1], b = skyKeys[k]
        let f = min(1, max(0, (h - a.h) / (b.h - a.h)))
        let top0 = mix(a.top, b.top, f), hor0 = mix(a.hor, b.hor, f)
        let code = w.code
        let isStorm = code >= 95
        let isSnow = (code >= 71 && code <= 77) || code == 85 || code == 86
        let isRain = (code >= 51 && code <= 67) || (code >= 80 && code <= 82) || isStorm
        storm = isStorm
        snow = isSnow ? (code >= 75 ? 1 : 0.6) : 0
        rain = isRain ? (isStorm || code >= 63 ? 1 : 0.5) : 0
        fog = code == 45 || code == 48 ? 1 : 0
        let c = min(1, max(w.cloud, code == 3 ? 0.85 : 0, isRain || isSnow ? 0.9 : 0, code == 2 ? 0.5 : 0, code == 1 ? 0.2 : 0))
        cloud = c
        let grey = min(0.75, c * 0.55 + (isRain ? 0.2 : 0)), dim = isStorm ? 0.55 : isRain ? 0.72 : 1
        let lt = (top0.r + top0.g + top0.b) / 3, lh = (hor0.r + hor0.g + hor0.b) / 3
        let t1 = mix(top0, (lt, lt, lt), grey), h1 = mix(hor0, (lh, lh, lh), grey)
        top = (t1.r * dim, t1.g * dim, t1.b * dim)
        hor = (h1.r * dim, h1.g * dim, h1.b * dim)
        night = h < 6 || h >= 19.5
        clear = c < 0.75 && fog == 0
        let sunU = (h - 6) / 13
        sun = h >= 6 && h <= 19 && clear ? (0.1 + 0.8 * sunU, 0.58 - 0.42 * sin(Double.pi * sunU)) : nil
        // the moon keeps its own hours: a full moon rises at sunset, a first quarter at noon. Same path as the sun.
        let p = moonPhase(date)
        let tm = ((h - 6 - 24 * p).truncatingRemainder(dividingBy: 24) + 24).truncatingRemainder(dividingBy: 24)
        let moonU = tm / 13, lit = (1 - cos(2 * Double.pi * p)) / 2
        phase = p
        moon = clear && tm <= 13 && (night || lit > 0.06) ? (0.1 + 0.8 * moonU, 0.58 - 0.42 * sin(Double.pi * moonU)) : nil
        seed = (date.timeIntervalSince1970 / 3600).rounded(.down)
    }

    /// The colour of one block, by its place in the grid.
    func colour(col: Int, row: Int, cols: Int, rows: Int) -> RGB {
        let q = ((Double(col) + 0.5) / Double(cols), (Double(row) + 0.5) / Double(rows))
        var c = mix(top, hor, pow(q.1, 1.3))
        let lum = (c.r + c.g + c.b) / 3
        let cx = Double(col), cy = Double(row)
        if night && hash(cx * 1.37, cy * 1.91) > 0.985 { c = mix(c, (0.95, 0.95, 1.0), clear ? 0.8 : 0.2) }
        if let m = moon {                               // the moon, the sun's size, drawn first so the sun is in front
            let u = Double(min(cols, rows))
            let r = u * 0.11
            let mx = (q.0 - m.x) * Double(cols) / r, my = (q.1 - m.y) * Double(rows) / r
            if mx * mx + my * my < 1 {
                // a drawn moon: the disc, minus a slightly smaller disc that hides the dark side (a little tilted)
                let k = cos(2 * Double.pi * phase), d = max(0.05, 0.95 - k)
                let sx = (phase < 0.5 ? -1.0 : 1.0) * d, sy = -0.2 * d    // waxing: the right side shines; waning: the left
                let lit = hypot(mx - sx, my - sy) > 0.95
                if lit { c = hash((mx * 7).rounded(.down) + 31, (my * 7).rounded(.down) + 31) > 0.82 ? (0.80, 0.80, 0.70) : (0.93, 0.92, 0.80) }
                else if night { c = mix(c, (0.20, 0.22, 0.32), 0.7) }
            }
        }
        if let s = sun {
            let r = hypot((q.0 - s.x) * Double(cols), (q.1 - s.y) * Double(rows))
            let u = Double(min(cols, rows))
            if r < u * 0.11 { c = (1.0, 0.92, 0.45) } else if r < u * 0.135 { c = mix(c, (1.0, 0.75, 0.3), 0.55) }
        }
        let n = vnoise(cx * 0.07 + seed * 0.13, cy * 0.12) * 0.7 + vnoise(cx * 0.16 + seed * 0.2, cy * 0.26 + 7) * 0.3
        let edge = 1 - cloud * 0.9
        if n > edge {
            let k = ((n - edge) / max(0.1, 1 - edge) * 2.99).rounded(.down) / 2
            let lift = 0.2 * min(1, max(0, lum * 2))
            c = mix(c, (c.r * 0.82 + lift, c.g * 0.82 + lift, c.b * 0.82 + lift), 0.5 + 0.5 * k)
        }
        if fog > 0 { let g = lum * 0.6 + 0.22; c = mix(c, (g, g, g), 0.75) }
        do {                                            // the skyline across the water: the Empire State and One World Trade among it
            let x = q.0, y = q.1, base = 1.0
            var far = 0.06 + 0.10 * hash((x * Double(cols) / 6).rounded(.down), 1)
            let dxe = abs(x - 0.27), dxw = abs(x - 0.74)
            if dxe < 0.06 { far = max(far, 0.20) }; if dxe < 0.04 { far = max(far, 0.25) }; if dxe < 0.02 { far = max(far, 0.29) }; if dxe < 0.005 { far = max(far, 0.37) }
            if dxw < 0.022 { far = max(far, 0.30) }; if dxw < 0.005 { far = max(far, 0.42) }
            if y > base - far {
                let haze = mix(hor, (lum, lum, lum), 0.35)
                var b = mix(haze, (0.05, 0.06, 0.12), 0.62)
                if night { b = (b.r * 0.3, b.g * 0.3, b.b * 0.3) }
                if night && hash((cx / 3).rounded(.down), (cy / 3).rounded(.down)) > 0.78 && Int(cx) % 3 != 2 && Int(cy) % 3 != 2 { b = (1.0, 0.82, 0.42) }
                c = b
            }
        }
        if rain > 0 {
            let colm = (cx / 2).rounded(.down) + (cy * 0.15).rounded(.down)
            if hash(colm, 3) < rain * 0.3 {
                let v = cy * 0.1 + hash(colm, 5) * 7 + seed * 0.37
                if v - v.rounded(.down) < 0.3 { c = mix(c, (0.62, 0.72, 1.0), 0.85) }
            }
        }
        if snow > 0 {
            let fx = ((cx + (2 * sin(seed + cy * 0.1)).rounded(.down)) * 0.5).rounded(.down), fy = (cy * 0.34 + seed * 0.7).rounded(.down)
            if hash(fx, fy) > 1 - 0.03 * snow { c = (0.96, 0.97, 1.0) }
        }
        if storm {                                      // one bolt, at a place that changes with the hour
            let bx = (0.25 + 0.5 * hash(seed, 1)) * Double(cols) + ((hash((cy / 4).rounded(.down), 7) - 0.5) * 6).rounded(.down) + cy * 0.25
            if abs(cx - bx) < 1.2 && q.1 < 0.6 { c = (1, 1, 0.85) }
        }
        return c
    }
}

private let bayer: [Double] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5].map { ($0 + 0.5) / 16 - 0.5 }

/// The sky, drawn as flat blocks with a posterised, dithered gradient, like the app.
private struct SkyView: View {
    let weather: Weather
    let date: Date

    var body: some View {
        Canvas { ctx, size in
            let sky = Sky(weather: weather, date: date)
            let cell: CGFloat = 4
            let cols = Int((size.width / cell).rounded(.up)), rows = Int((size.height / cell).rounded(.up))
            for row in 0..<rows {
                for col in 0..<cols {
                    let c = sky.colour(col: col, row: row, cols: cols, rows: rows)
                    let d = bayer[(row & 3) * 4 + (col & 3)]
                    func level(_ v: Double) -> Double { min(1, max(0, ((v * 24 + d * 0.35 + 0.5).rounded(.down)) / 24)) }
                    ctx.fill(Path(CGRect(x: CGFloat(col) * cell, y: CGFloat(row) * cell, width: cell, height: cell)),
                             with: .color(Color(red: level(c.r), green: level(c.g), blue: level(c.b))))
                }
            }
        }
    }
}

// MARK: - the widget

private let cream = Color(red: 0.96, green: 0.93, blue: 0.86)

struct NiginaWidgetView: View {
    @Environment(\.widgetFamily) private var family
    let entry: Entry

    // wood, as in the app's window
    private let wood = Color(red: 0.62, green: 0.43, blue: 0.26)
    private let woodLit = Color(red: 0.82, green: 0.62, blue: 0.40)
    private let woodDark = Color(red: 0.30, green: 0.18, blue: 0.10)

    var body: some View {
        GeometryReader { geo in
            let w = geo.size.width, h = geo.size.height
            let small = false                                   // the small widget is the large one, scaled down
            let side = w * 0.085, top = h * 0.06
            let sill = h * 0.86             // where the glass ends and the ledge begins
            let win = CGRect(x: side, y: top, width: w - 2 * side, height: sill - top)
            let scene = ZStack(alignment: .topLeading) {
                // the frame
                wood
                Rectangle().stroke(woodLit, lineWidth: 3).frame(width: w, height: sill + 2)
                // the glass: the sky, with a shadowed lip inside the frame
                SkyView(weather: entry.weather, date: entry.date)
                    .frame(width: win.width, height: win.height)
                    .clipped()
                    .overlay(Rectangle().stroke(woodDark, lineWidth: max(3, w * 0.014)))
                    .offset(x: win.minX, y: win.minY)
                windowsill(width: w, top: sill, height: h - sill, deep: small)
                plant(in: win, small: small, h: h, sill: sill)   // after the sill, so the pot stands on the ledge
            }
            // a little haze, like the app's old tube: a soft glow bleeding between the blocks, and darker corners
            scene
                .overlay(scene.blur(radius: max(2, w * 0.012)).opacity(0.30).blendMode(.screen))
                .overlay(RadialGradient(colors: [.clear, .black.opacity(0.28)], center: .center, startRadius: min(w, h) * 0.45, endRadius: max(w, h) * 0.75))
        }
        .containerBackground(Color.black, for: .widget)
    }

    /// The plant stands on the sill, as big as the window allows: in the middle, or to the right in the wide widget.
    private func plant(in win: CGRect, small: Bool, h: CGFloat, sill: CGFloat) -> some View {
        let img = Image(uiImage: orchidImage(day: entry.day) ?? UIImage())
            .resizable()
            .interpolation(.none)
            .aspectRatio(0.75, contentMode: .fit)
        if small {                                      // a small pot standing on a deep ledge that fills most of the frame
            let ph = h * 0.42
            return AnyView(img.frame(height: ph)
                .frame(width: win.width + 2 * win.minX, height: ph, alignment: .bottom)
                .offset(y: sill + (h - sill) * 0.30 - ph))
        }
        // the pictures of early days are cropped closer; draw them smaller, so the plant is as big in the window as in the app
        let e = min(1, Double(entry.day) / 36), ease = e * e * (3 - 2 * e)
        let frac = CGFloat((1100 + 1400 * ease) / 2500)
        return AnyView(img
            .frame(height: win.height * 1.02 * frac)
            .frame(width: win.width, height: win.height, alignment: .bottom)
            .clipped()
            .offset(x: win.minX, y: win.minY))
    }

    /// The sill: a lit ledge that juts out past the frame, its front face, a shadow, the wall under it.
    private func windowsill(width w: CGFloat, top: CGFloat, height: CGFloat, deep: Bool = false) -> some View {
        ZStack(alignment: .top) {
            Color(red: 0.40, green: 0.28, blue: 0.18)
            VStack(spacing: 0) {
                Color(red: 0.93, green: 0.80, blue: 0.60).frame(height: max(4, height * (deep ? 0.34 : 0.16)))
                Color(red: 0.78, green: 0.63, blue: 0.43).frame(height: max(3, height * (deep ? 0.12 : 0.07)))
                Color(red: 0.66, green: 0.50, blue: 0.32).frame(height: max(4, height * 0.15))
                Color(red: 0.09, green: 0.05, blue: 0.04).frame(height: max(2, height * 0.06))
                Color(red: 0.46, green: 0.32, blue: 0.20).frame(height: max(3, height * 0.12))
                Spacer(minLength: 0)
            }
        }
        .frame(width: w, height: height)
        .offset(y: top)
    }
}

@main
struct NiginaWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "NiginaWidget", provider: Provider()) { entry in
            NiginaWidgetView(entry: entry)
        }
        .configurationDisplayName("Nigina")
        .description("An orchid on a windowsill that grows a little every day, under New York's sky.")
        .supportedFamilies([.systemLarge, .systemSmall])
        .contentMarginsDisabled()
    }
}
