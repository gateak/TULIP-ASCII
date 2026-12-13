import SwiftUI
import WidgetKit

@main
struct NiginaApp: App {
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            SiteView()
                .ignoresSafeArea()
                .background(Color.black)
                .statusBarHidden(true)
                .persistentSystemOverlays(.hidden)   // hides the home indicator until she swipes
                .preferredColorScheme(.dark)
        }
        // Opening the app asks the widget to refresh at once, so it is never a day behind.
        .onChange(of: phase) { _, now in
            if now == .active { WidgetCenter.shared.reloadAllTimelines() }
        }
    }
}
