import Foundation
import KodosiBridge
import KodosiDesign
import SwiftUI

public enum MobileApp {
    public static func main() {
        KodosiMobileApp.main()
    }
}

struct KodosiMobileApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    @State private var model: AppModel
    @Environment(\.scenePhase) private var scenePhase
    @AppStorage(AppFont.storageKey) private var appFont = AppFont.system.rawValue

    init() {
        let model = AppModel()
        _model = State(initialValue: model)
        TalkWithDosi.start = { model.wantTalk() }
        EndDosiTalk.end = {
            let inactive = model.dosiTalk.phase == .off
            model.endDosiTalk()
            if inactive {
                await DosiTalkPresence.end().value
            }
            await model.dosiTalk.finished()
        }
        BarAppearance.apply(AppFont(rawValue: appFont) ?? .system)
        FileCopy.removeLeft()
        DosiTalkPresence.end()
    }

    var body: some Scene {
        WindowGroup {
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
                    } else if let share = ShareInbox.itemId(from: url) {
                        model.openShare(share)
                    } else if let invite = PeopleStore.invite(in: url.absoluteString) {
                        model.openedInvite = invite
                    } else if let code = DeviceCode.scanned(in: url.absoluteString, for: .join) {
                        model.open(join: code)
                    }
                }
        }
        .onChange(of: scenePhase, initial: true) { _, phase in
            model.sceneChanged(to: phase)
        }
    }
}
