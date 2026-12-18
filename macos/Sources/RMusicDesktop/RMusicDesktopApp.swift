import AppKit
import RMusicKit
import SwiftUI

@main
struct RMusicDesktopApp: App {
    @NSApplicationDelegateAdaptor(AppLifecycle.self) private var lifecycle
    @StoredState private var store: MusicStore
    @Environment(\.openWindow) private var openWindow

    init() {
        Self.activateEarlierInstance()
        let store = MusicStore()
        _store = StoredState(initialValue: store)
        AppLifecycle.store = store
    }

    private static func activateEarlierInstance() {
        let current = NSRunningApplication.current
        guard let identifier = current.bundleIdentifier else { return }
        let existing = NSRunningApplication.runningApplications(withBundleIdentifier: identifier).first { app in
            guard !app.isTerminated, app.processIdentifier != current.processIdentifier else { return false }
            if let launched = app.launchDate, let currentLaunch = current.launchDate, launched != currentLaunch {
                return launched < currentLaunch
            }
            return app.processIdentifier < current.processIdentifier
        }
        if let existing {
            existing.activate(options: [.activateAllWindows])
            exit(EXIT_SUCCESS)
        }
    }

    var body: some Scene {
        Window("R-Music", id: "main") {
            ClientView(store: store)
        }
        .defaultSize(width: 1360, height: 860)
        .windowStyle(.hiddenTitleBar)
        .windowBackgroundDragBehavior(.enabled)

        .commands {
            CommandGroup(replacing: .appSettings) {
                Button("设置…") {
                    store.requestSettings()
                    openWindow(id: "main")
                }.keyboardShortcut(",", modifiers: .command)
            }
        }

        MenuBarExtra("R-Music 网桥", systemImage: "hifispeaker.2") {
            BridgeMenu(store: store, windowID: "main")
        }
    }
}
