import SwiftUI

@main
struct FlicksApp: App {
    @State private var library = Library()

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(library)
                .preferredColorScheme(.dark)
                .tint(.white)
                .onOpenURL { library.open($0) }
        }
    }
}
