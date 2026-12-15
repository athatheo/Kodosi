import AppKit
import KodosiBridge
import KodosiDesign
import SwiftUI

struct ScreenSharingGroup: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let recording: Bool?
    let control: Bool?
    let revision: Int
    @State private var sharing: ScreenSharing?
    @State private var turning: Bool?
    @State private var problem: String?
    @State private var writes = 0

    private var allowed: Bool {
        turning ?? sharing?.allowed ?? false
    }

    private var footer: LocalizedStringKey {
        guard allowed, let recording, let control else {
            return "Your phone and other computers can show this Mac's screen on the canvas."
        }
        if !recording {
            return "Allow Screen & System Audio Recording below. If macOS offers to quit Kodosi, choose Later."
        }
        if !control {
            return "To control this Mac, allow \(PermissionsGroup.deviceControl) below."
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
                        .disabled(turning != nil)
                }
            }
            if let problem {
                ErrorNote(message: problem)
            }
        }
        .animation(theme.motion.spring, value: allowed)
        .task(id: revision) { await refresh() }
    }

    private func refresh() async {
        guard turning == nil else { return }
        let started = writes
        do {
            let updated = try await deps.commandSink.screenSharing()
            guard !Task.isCancelled, turning == nil, writes == started else { return }
            sharing = updated
            problem = nil
        } catch {
            guard !Task.isCancelled, turning == nil, writes == started else { return }
            problem = error.localizedDescription
        }
    }

    private func allow(_ allowed: Bool) {
        guard turning == nil else { return }
        writes += 1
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
