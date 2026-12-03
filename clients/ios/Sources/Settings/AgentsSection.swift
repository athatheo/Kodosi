import KodosiBridge
import KodosiDesign
import SwiftUI

/// Where the agents that have a chat open on the person's computers that are on. A computer keeps asking at the
/// first start of such an agent until the person answers there or picks here, so nothing is picked before that.
struct AgentsSection: View {
    @Environment(AppModel.self) private var model
    @State private var picks = 0

    private var launchers: [LauncherState] {
        model.account.computers.map { model.launcher(for: $0.deviceId) }
    }

    var body: some View {
        let launchers = launchers
        let views = Set(launchers.flatMap { launcher in
            launcher.choice.viewChosen ? launcher.installed.filter(\.chat).map { launcher.choice.pick($0.agent).chat } : []
        })
        let view = views.count == 1 ? views.first : nil
        if launchers.contains(where: { $0.installed.contains(where: \.chat) }) {
            ListGroup {
                ListRow(String(localized: "Agents open in"), subtitle: note(views: views, view: view), symbol: .agents,
                        tint: TileTint.blue)
                {
                    SegmentedPill(selection: Binding(get: { view.map { SessionFace(chat: $0).rawValue } ?? "" }, set: { picked in
                        if let face = SessionFace(rawValue: picked), face != view.map(SessionFace.init(chat:)) {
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

    private func note(views: Set<Bool>, view: Bool?) -> String {
        guard !views.isEmpty else { return String(localized: "Kodosi asks when you first start an agent.") }
        return view.map { SessionFace(chat: $0).opening(ownChat: false) } ?? String(localized: "Not the same for every agent.")
    }
}
