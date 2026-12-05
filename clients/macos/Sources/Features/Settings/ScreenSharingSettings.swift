import AppKit
import KodosiBridge
import KodosiDesign
import SwiftUI

struct ScreenSharingGroup: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var sharing: ScreenSharing?
    @State private var turning: Bool?
    @State private var problem: String?

    private var allowed: Bool {
        turning ?? sharing?.allowed ?? false
    }

    private var footer: LocalizedStringKey {
        guard allowed else {
            return "Your phone and other computers can show this Mac's screen on the canvas."
        }
        if sharing?.access?.screen == false {
            return "Allow Screen & System Audio Recording below. If macOS offers to quit Kodosi, choose Later."
        }
        return "The menu bar shows who is watching, with a button to stop."
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let sharing, sharing.available {
                ListGroup(title: "Screen", footer: footer) {
                    SwitchRow(String(localized: "Let my other devices see and control this Mac"), symbol: CanvasSymbol.screen,
                              tint: TileTint.blue, isOn: Binding { allowed } set: { allow($0) })
                        .accessibilityIdentifier("settings.screen.share")
                }
            }
            if let problem {
                ErrorNote(message: problem)
            }
        }
        .animation(theme.motion.spring, value: allowed)
        .task { await refresh() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            Task { await refresh() }
        }
    }

    private func refresh() async {
        do {
            sharing = try await deps.commandSink.screenSharing()
            problem = nil
        } catch {
            problem = error.localizedDescription
        }
    }

    private func allow(_ allowed: Bool) {
        turning = allowed
        Task {
            defer { turning = nil }
            do {
                sharing = try await deps.commandSink.shareScreen(allowed)
                problem = nil
            } catch {
                problem = error.localizedDescription
            }
        }
    }
}
