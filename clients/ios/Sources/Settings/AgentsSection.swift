import KodosiBridge
import KodosiDesign
import SwiftUI

struct AgentsSection: View {
    @Environment(AppModel.self) private var model
    @State private var picks = 0

    private var launchers: [LauncherState] {
        model.account.computers.map { model.launcher(for: $0.deviceId) }
    }

    var body: some View {
        let launchers = launchers
        let views = Set(launchers.flatMap { launcher in
            launcher.installed.filter(\.chat).map { launcher.choice.pick($0.agent).chat }
        })
        let view = views.count == 1 ? views.first.map(SessionFace.init(chat:)) : nil
        if !views.isEmpty {
            ListGroup {
                ListRow(String(localized: "Agents open in"), subtitle: view?.opening(ownChat: false) ?? String(localized: "Not the same for every agent."),
                        symbol: .agents, tint: TileTint.blue)
                {
                    SegmentedPill(selection: Binding(get: { view?.rawValue ?? "" }, set: { picked in
                        if let face = SessionFace(rawValue: picked), face != view {
                            launchers.forEach { $0.choose(.view(chat: face == .chat)) }
                            picks += 1
                        }
                    }), options: [SessionFace.terminal, .chat].map { SegmentOption(value: $0.rawValue, title: $0.label) },
                    compact: true, identifier: "settings.agents.view")
                }
                .wholeSubtitle()
            }
            .sensoryFeedback(.selection, trigger: picks)
        }
    }
}
