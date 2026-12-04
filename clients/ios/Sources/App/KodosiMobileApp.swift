import Foundation
import KodosiBridge
import KodosiDesign
import SwiftUI

@main
struct KodosiMobileApp: App {
    private static let isRunningTests = ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    @State private var model: AppModel
    @Environment(\.scenePhase) private var scenePhase
    @AppStorage(AppFont.storageKey) private var appFont = AppFont.system.rawValue

    init() {
        let model = AppModel()
        _model = State(initialValue: model)
        if !Self.isRunningTests {
            TalkWithDosi.start = { model.wantTalk() }
            EndDosiTalk.end = {
                model.dosiTalk.end()
                await model.dosiTalk.finished()
                await DosiTalkPresence.end().value
            }
            BarAppearance.apply(AppFont(rawValue: appFont) ?? .system)
            FileCopy.removeLeft()
            DosiTalkPresence.end()
        }
    }

    var body: some Scene {
        WindowGroup {
            if Self.isRunningTests {
                EmptyView()
            } else {
                RootView()
                    .environment(model)
                    .environment(model.notices)
                    .environment(model.notes)
                    .buttonStyle(.kodosi(.secondary))
                    .textFieldStyle(WellTextFieldStyle())
                    .toggleStyle(KodosiSwitchStyle())
                    .kodosiTheme()
                    .onChange(of: appFont) { _, font in
                        BarAppearance.apply(AppFont(rawValue: font) ?? .system)
                    }
                    .task {
                        AppDelegate.push = model.push
                        model.start()
                    }
                    .onChange(of: model.account.isReady, initial: true) { _, ready in
                        model.push.accountChanged(ready: ready)
                    }
                    .onOpenURL { url in
                        if url.scheme == "com.kodosi" {
                            model.account.finishSignIn(with: url)
                        } else if let invite = PeopleStore.invite(in: url.absoluteString) {
                            model.openedInvite = invite
                        } else if let code = DeviceCode.scanned(in: url.absoluteString, for: .join) {
                            model.open(join: code)
                        }
                    }
            }
        }
        .onChange(of: scenePhase, initial: true) { _, phase in
            if !Self.isRunningTests {
                model.sceneChanged(to: phase)
            }
        }
    }
}
