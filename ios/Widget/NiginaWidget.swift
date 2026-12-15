import WidgetKit
import SwiftUI

/// A home-screen widget: the orchid, as it is today, on a windowsill, with New York's sky behind it (its hour and its weather),
/// and no words. The plant is a still picture (a widget cannot run the engine): Widget/orchid/ holds one transparent
/// rendering per day, made by ios/render-widget.sh. The sky is drawn here, in the same chunky blocks as in the app.
struct Entry: TimelineEntry {
    let date: Date
    let day: Int
    let weather: Weather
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
    UserDefaults.standard.set([Double(w.code), w.cloud, w.wind, Date().timeIntervalSince1970], forKey: lastWeatherKey)
}
/// The last weather fetched, if it is less than six hours old; after a long outage, a clear sky is better than a stale one.
private func remembered() -> Weather {
    guard let a = UserDefaults.standard.array(forKey: lastWeatherKey) as? [Double], a.count == 4,
          Date().timeIntervalSince1970 - a[3] < 6 * 3600 else { return Weather() }
    return Weather(code: Int(a[0]), cloud: a[1], wind: a[2])
}

struct Provider: TimelineProvider {
    func placeholder(in context: Context) -> Entry { Entry(date: Date(), day: dayNumber(Date()), weather: Weather()) }
    func getSnapshot(in context: Context, completion: @escaping (Entry) -> Void) { completion(placeholder(in: context)) }

    func getTimeline(in context: Context, completion: @escaping (Timeline<Entry>) -> Void) {
        Task {
            let fetched = await fetchWeather()
            if let fetched { remember(fetched) }
            let weather = fetched ?? remembered()
            let start = Date()
            // One picture now, then one an hour for the next day: the sky moves through the hours of New York, the plant
            // swaps to the next day's at midnight, even if the phone is not asked again.
            let topOfHour = Calendar.current.dateInterval(of: .hour, for: start)?.start ?? start
            let entries = (0..<25).map { i -> Entry in
                let at = i == 0 ? start : topOfHour.addingTimeInterval(Double(i) * 3600)
                return Entry(date: at, day: dayNumber(at), weather: weather)
            }
            // Ask again in a couple of hours: new weather arrives the same day.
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
/// The hour in New York, 0..<24.
private func newYorkHour(_ date: Date) -> Double {
    var cal = Calendar(identifier: .gregorian)
    cal.timeZone = TimeZone(identifier: "America/New_York") ?? .current
    let c = cal.dateComponents([.hour, .minute], from: date)
    return Double(c.hour ?? 12) + Double(c.minute ?? 0) / 60
}

/// Sunrise and sunset in New York today, as clock hours (NOAA's simple solar formulas: good to a few minutes). Same as the app's.
private func sunTimes(_ date: Date) -> (rise: Double, set: Double) {
    var utc = Calendar(identifier: .gregorian)
    utc.timeZone = TimeZone(identifier: "UTC") ?? .current
    let rad = Double.pi / 180, lat = 40.7128 * rad, lon = -74.006
    let day = Double(utc.ordinality(of: .day, in: .year, for: date) ?? 1)
    let b = (360.0 / 365.0) * (day - 81) * rad
    let eot = 9.87 * sin(2 * b) - 7.53 * cos(b) - 1.5 * sin(b)                                  // minutes
    let decl = 23.44 * rad * sin((360.0 / 365.0) * (day + 284) * rad)
    let cosH = (sin(-0.833 * rad) - sin(lat) * sin(decl)) / (cos(lat) * cos(decl))
    let half = acos(min(1, max(-1, cosH))) / rad / 15                                          // hours from solar noon to sunrise
    let offset = Double(TimeZone(identifier: "America/New_York")?.secondsFromGMT(for: date) ?? -18000) / 3600
    let noon = 12 - lon / 15 - eot / 60 + offset
    return (noon - half, noon + half)
}

/// The hour the sky is drawn for: its day runs from 6:30 (sunrise) to 18:30 (sunset), and the real clock is stretched to fit, so the
/// sunset always lands where the sky is gold and short winter days stay short. Same as the app's.
private func skyHour(_ date: Date) -> Double {
    let h = newYorkHour(date), (sr, ss) = sunTimes(date)
    if h < sr { return h * 6.5 / sr }
    if h < ss { return 6.5 + (h - sr) * 12 / (ss - sr) }
    return 18.5 + (h - ss) * 5.5 / (24 - ss)
}

private let skyKeys: [(h: Double, top: RGB, hor: RGB)] = [
    (0, (0.03, 0.04, 0.13), (0.07, 0.08, 0.22)), (5, (0.04, 0.05, 0.16), (0.14, 0.12, 0.30)), (6.5, (0.22, 0.30, 0.58), (0.98, 0.55, 0.36)),
    (8.5, (0.28, 0.52, 0.92), (0.66, 0.82, 1.0)), (16.5, (0.26, 0.50, 0.90), (0.64, 0.80, 1.0)), (18.5, (0.30, 0.26, 0.55), (1.0, 0.52, 0.26)),
    (20, (0.08, 0.08, 0.24), (0.34, 0.16, 0.34)), (21.5, (0.03, 0.04, 0.13), (0.07, 0.08, 0.22)), (24, (0.03, 0.04, 0.13), (0.07, 0.08, 0.22)),
]

/// Where the moon is in its month: 0 new, 0.25 first quarter, 0.5 full, 0.75 last quarter.
func moonPhase(_ date: Date) -> Double {
    let jd = date.timeIntervalSince1970 / 86400 + 2440587.5
    let p = ((jd - 2451550.26) / 29.530588853).truncatingRemainder(dividingBy: 1)
    return p < 0 ? p + 1 : p
}

/// Everything the sky needs for one picture.
private struct Sky {
    let top: RGB, hor: RGB
    let cloud: Double, rain: Double, snow: Double, fog: Double
    let storm: Bool, night: Bool, clear: Bool
    let sun: (x: Double, y: Double)?, moon: (x: Double, y: Double)?
    let veil: Double, sunVeil: Double     // how strongly the moon and the sun show: 1 in a clear sky, paler behind clouds, never gone
    let phase: Double
    let seed: Double
    let roomLight: Double               // how bright the room is: full by day, dim at night (as the app's uDim)

    init(weather w: Weather, date: Date) {
        let h = skyHour(date)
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
        // the sunrise and the sunset come first: weather greys and darkens the sky, but never takes the gold out of it
        let gold = max(0, 1 - abs(h - 18.5) / 1.7, 1 - abs(h - 6.5) / 1.3)
        let grey = min(0.75, c * 0.55 + (isRain ? 0.2 : 0)) * (1 - 0.8 * gold)
        let dim0 = isStorm ? 0.55 : isRain ? 0.72 : 1, dim = dim0 + (1 - dim0) * 0.7 * gold
        let lt = (top0.r + top0.g + top0.b) / 3, lh = (hor0.r + hor0.g + hor0.b) / 3
        let t1 = mix(top0, (lt, lt, lt), grey), h1 = mix(hor0, (lh, lh, lh), grey)
        top = (t1.r * dim, t1.g * dim, t1.b * dim)
        hor = (h1.r * dim, h1.g * dim, h1.b * dim)
        night = h < 6 || h >= 19.5
        clear = c < 0.75 && fog == 0
        // the window faces west, over Manhattan from Queens: the sun stays to the south (the left), climbing across the window and setting behind the skyline
        let sunU = min(1, max(0, (h - 6.5) / 12))
        // there is always one of them: the sun from sunrise to just after sunset, the moon the rest of the night. Same as the app's.
        let sunUp = h >= 6.5 && h <= 19
        let v = clear ? 1.0 : isStorm ? 0.2 : isRain || isSnow ? 0.28 : fog > 0 ? 0.45 : 0.6
        veil = v
        sunVeil = isRain || isSnow ? v : max(v, gold)
        sun = sunUp ? (0.1 + 0.4 * sunU, 0.58 - 0.40 * sin(Double.pi * sunU * 0.98)) : nil
        let p = moonPhase(date)
        let moonU = ((h - 19).truncatingRemainder(dividingBy: 24) + 24).truncatingRemainder(dividingBy: 24) / 11.5
        phase = p
        moon = sunUp ? nil : (0.1 + 0.8 * moonU, 0.58 - 0.42 * sin(Double.pi * moonU))
        seed = (date.timeIntervalSince1970 / 3600).rounded(.down)
        let avg = ((top.r + top.g + top.b) + (hor.r + hor.g + hor.b)) / 6
        roomLight = 0.26 + 0.64 * min(1, max(0, (avg - 0.05) / 0.55))
    }

    /// The colour of one block, by its place in the grid.
    func colour(col: Int, row: Int, cols: Int, rows: Int) -> RGB {
        let q = ((Double(col) + 0.5) / Double(cols), (Double(row) + 0.5) / Double(rows))
        var c = mix(top, hor, pow(q.1, 1.3))
        let lum = (c.r + c.g + c.b) / 3
        let cx = Double(col), cy = Double(row)
        if night && hash(cx * 1.37, cy * 1.91) > 0.985 { c = mix(c, (0.95, 0.95, 1.0), clear ? 0.8 : 0.2) }
        if fog > 0 { let g = lum * 0.6 + 0.22; c = mix(c, (g, g, g), 0.75) }   // fog first, so the sun and the moon show through it
        let bare = c
        if let m = moon {                               // the moon, the sun's size, drawn first so the sun is in front
            let u = Double(min(cols, rows))
            let r = u * 0.11
            let mx = (q.0 - m.x) * Double(cols) / r, my = (q.1 - m.y) * Double(rows) / r
            if mx * mx + my * my < 1 {
                // a drawn moon: the disc, minus a slightly smaller disc that hides the dark side (a little tilted)
                let k = cos(2 * Double.pi * phase), d = max(0.2, 0.95 - k)    // even at new moon, a thin crescent
                let sx = (phase < 0.5 ? -1.0 : 1.0) * d, sy = -0.2 * d    // waxing: the right side shines; waning: the left
                let lit = hypot(mx - sx, my - sy) > 0.95
                if lit { c = mix(bare, hash((mx * 7).rounded(.down) + 31, (my * 7).rounded(.down) + 31) > 0.82 ? (0.80, 0.80, 0.70) : (0.93, 0.92, 0.80), veil) }
                else {                                                      // the dark side is not drawn: bare sky, hiding the stars behind it
                    c = mix(top, hor, pow(q.1, 1.3))
                    if fog > 0 { let g = lum * 0.6 + 0.22; c = mix(c, (g, g, g), 0.75) }
                }
            }
        }
        if let s = sun {
            let r = hypot((q.0 - s.x) * Double(cols), (q.1 - s.y) * Double(rows))
            let u = Double(min(cols, rows))
            if r < u * 0.11 { c = mix(c, mix((0.92, 0.92, 0.88), (1.0, 0.92, 0.45), sunVeil), sunVeil) } else if r < u * 0.135 { c = mix(c, (1.0, 0.75, 0.3), 0.55 * sunVeil * sunVeil) }
        }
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
        if rain > 0 {                                   // two layers of thin slanted streaks, as in the app: a faint far one and a brighter near one
            let sway = (9 * sin(seed * 0.35) + 3.5 * sin(seed * 0.9 + 1.7)) * 0.7
            for layer in 0..<2 {
                let near = Double(layer)
                let col = (cx + sway * (0.6 + 0.4 * near) + cy * 0.24).rounded(.down) + 57 * near
                guard hash(col, 3) < rain * (layer == 0 ? 0.26 : 0.11) else { continue }
                let v = cy * (layer == 0 ? 0.11 : 0.05) - seed * 0.37 * (1 + 0.4 * hash(col, 9)) + hash(col, 5)
                if v - v.rounded(.down) < (layer == 0 ? 0.34 : 0.28) {
                    c = mix(c, layer == 0 ? (0.5, 0.6, 0.92) : (0.78, 0.86, 1.0), layer == 0 ? 0.5 : 0.9)
                }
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
        return (glow(c.r), glow(c.g), glow(c.b))
    }
}

/// What the app's glow does to a colour: bright ones come out about 1.6 times brighter and clip at white; measured against the app's own pictures.
private func glow(_ v: Double) -> Double { min(1, v * (1.75 - 0.5 * v)) }
private func glow(_ r: Double, _ g: Double, _ b: Double) -> Color { Color(red: glow(r), green: glow(g), blue: glow(b)) }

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

struct NiginaWidgetView: View {
    let entry: Entry

    // wood, as in the app's window
    private let wood = glow(0.62, 0.43, 0.26)
    private let woodLit = glow(0.82, 0.62, 0.40)
    private let woodDark = glow(0.30, 0.18, 0.10)

    var body: some View {
        GeometryReader { geo in
            let w = geo.size.width, h = geo.size.height
            let side = w * 0.085, top = h * 0.06
            let sill = h * 0.86             // where the glass ends and the ledge begins
            let win = CGRect(x: side, y: top, width: w - 2 * side, height: sill - top)
            let room = Sky(weather: entry.weather, date: entry.date).roomLight       // the wood and the sill darken at night
            let scene = ZStack(alignment: .topLeading) {
                // the frame
                ZStack {
                    wood
                    Rectangle().stroke(woodLit, lineWidth: 3).frame(width: w, height: sill + 2)
                }
                .colorMultiply(Color(white: room))
                // the glass: the sky, with a shadowed lip inside the frame
                SkyView(weather: entry.weather, date: entry.date)
                    .frame(width: win.width, height: win.height)
                    .clipped()
                    .overlay(Rectangle().stroke(woodDark, lineWidth: max(3, w * 0.014)))
                    .offset(x: win.minX, y: win.minY)
                windowsill(width: w, top: sill, height: h - sill)
                    .colorMultiply(Color(white: room))
                plant(in: win)                                   // after the sill, so the pot stands on the ledge
            }
            // a little haze, like the app's old tube: a soft glow bleeding between the blocks, and darker corners
            scene
                .overlay(scene.blur(radius: max(2, w * 0.012)).opacity(0.10).blendMode(.screen))
                .overlay(RadialGradient(colors: [.clear, .black.opacity(0.28)], center: .center, startRadius: min(w, h) * 0.45, endRadius: max(w, h) * 0.75))
        }
        .containerBackground(Color.black, for: .widget)
    }

    /// The plant stands on the sill, as big as the window allows.
    private func plant(in win: CGRect) -> some View {
        let img = Image(uiImage: orchidImage(day: entry.day) ?? UIImage())
            .resizable()
            .interpolation(.none)
            .aspectRatio(0.75, contentMode: .fit)
        // the pictures of early days are cropped closer; draw them smaller, so the plant is as big in the window as in the app
        let e = min(1, Double(entry.day) / 36), ease = e * e * (3 - 2 * e)
        let frac = CGFloat((1100 + 1400 * ease) / 2500)
        return img
            .overlay(img.blendMode(.plusLighter).opacity(0.4))       // the app's glow brightens the plant too
            .frame(height: win.height * 1.02 * frac)
            .frame(width: win.width, height: win.height, alignment: .bottom)
            .clipped()
            .offset(x: win.minX, y: win.minY)
    }

    /// The sill: a lit ledge that juts out past the frame, its front face, a shadow, the wall under it.
    private func windowsill(width w: CGFloat, top: CGFloat, height: CGFloat) -> some View {
        ZStack(alignment: .top) {
            glow(0.40, 0.28, 0.18)
            VStack(spacing: 0) {
                glow(0.93, 0.80, 0.60).frame(height: max(4, height * 0.16))
                glow(0.78, 0.63, 0.43).frame(height: max(3, height * 0.07))
                glow(0.66, 0.50, 0.32).frame(height: max(4, height * 0.15))
                glow(0.09, 0.05, 0.04).frame(height: max(2, height * 0.06))
                glow(0.46, 0.32, 0.20).frame(height: max(3, height * 0.12))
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
