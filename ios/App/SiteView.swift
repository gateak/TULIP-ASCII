import SwiftUI
import WebKit
import CoreMotion

/// The site, full screen, served from the app's own files (no network needed).
struct SiteView: UIViewRepresentable {
    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.setURLSchemeHandler(BundleSchemeHandler(), forURLScheme: BundleSchemeHandler.scheme)
        config.allowsInlineMediaPlayback = true
        // Tells the page it is inside the app: only the app shows the orchid. The website never does.
        config.userContentController.addUserScript(WKUserScript(source: "window.nginaApp = true;", injectionTime: .atDocumentStart, forMainFrameOnly: true))

        #if DEBUG
        // Only in the build on the sender's phone: a tap steps through every look (day, night, weather, holidays).
        config.userContentController.addUserScript(WKUserScript(source: "window.nginaPreview = true;", injectionTime: .atDocumentStart, forMainFrameOnly: true))
        #endif
        let web = WKWebView(frame: .zero, configuration: config)
        web.isOpaque = false
        web.backgroundColor = .black
        web.scrollView.backgroundColor = .black
        web.scrollView.contentInsetAdjustmentBehavior = .never
        web.scrollView.isScrollEnabled = false
        web.scrollView.bounces = false
        web.allowsLinkPreview = false
        web.navigationDelegate = context.coordinator
        #if DEBUG
        if #available(iOS 16.4, *) { web.isInspectable = true }
        #endif
        web.load(URLRequest(url: BundleSchemeHandler.start))
        context.coordinator.startMotion(for: web)
        // Each time she brings the app to the front, the sky asks again for New York's weather.
        context.coordinator.activeObserver = NotificationCenter.default.addObserver(forName: UIApplication.didBecomeActiveNotification, object: nil, queue: .main) { [weak web] _ in
            web?.evaluateJavaScript("window.nginaRefresh&&window.nginaRefresh()", completionHandler: nil)
        }
        return web
    }

    func updateUIView(_ web: WKWebView, context: Context) {}
    func makeCoordinator() -> Coordinator { Coordinator() }

    final class Coordinator: NSObject, WKNavigationDelegate {
        private let motion = CMMotionManager()
        var activeObserver: NSObjectProtocol?

        /// Tilt and shake of the phone are handed to the page, which turns them into wind on the flowers.
        /// `gx` is how far the phone leans left or right (-1...1); `ax` is a sideways shove (in g).
        func startMotion(for web: WKWebView) {
            guard motion.isDeviceMotionAvailable else { return }
            motion.deviceMotionUpdateInterval = 1.0 / 30.0
            motion.startDeviceMotionUpdates(to: .main) { [weak web] data, _ in
                guard let d = data, let web else { return }
                let gx = max(-1, min(1, d.gravity.x * 1.2))
                let ax = max(-2, min(2, d.userAcceleration.x))
                web.evaluateJavaScript("window.nginaMotion&&window.nginaMotion(\(gx),\(ax))", completionHandler: nil)
            }
        }
        deinit {
            motion.stopDeviceMotionUpdates()
            if let o = activeObserver { NotificationCenter.default.removeObserver(o) }
        }

        // Stay inside the app: nothing here should ever leave for another site.
        func webView(_ web: WKWebView, decidePolicyFor action: WKNavigationAction,
                     decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
            decisionHandler(action.request.url?.scheme == BundleSchemeHandler.scheme ? .allow : .cancel)
        }

        // iOS may drop the page's process when memory is tight; bring the page straight back.
        func webViewWebContentProcessDidTerminate(_ web: WKWebView) {
            web.load(URLRequest(url: BundleSchemeHandler.start))
        }
    }
}
