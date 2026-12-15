import KodosiBridge
import KodosiDesign
import SwiftUI

struct DosiPanel: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var composing = false
    @State private var focusRequest = 0
    @State private var finding = false

    var body: some View {
        VStack(spacing: 0) {
            DosiThread(listening: composing, finding: $finding).arrive(delay: 0.12, rise: 8)
            if deps.listener.busy {
                DosiListeningBar().transition(AnyTransition.rise)
            }
            if let issue = deps.listener.audioIssue {
                ListenAudioNote(issue: issue) { deps.listener.audioIssue = nil }
                    .padding(.horizontal, 10)
                    .transition(AnyTransition.rise)
            }
            DosiComposer(focused: $composing, focusRequest: $focusRequest)
        }
        .background {
            if !deps.dosi.items.isEmpty, composing || deps.workbench.selectedSessionId == nil {
                Button { finding.toggle() } label: { EmptyView() }
                    .keyboardShortcut("f", modifiers: .command)
                    .hidden()
            }
        }
        .animation(theme.motion.spring, value: deps.listener.busy)
        .animation(theme.motion.spring, value: deps.listener.audioIssue)
        .environment(deps.dosiPlace)
        .onAppear { deps.dosi.see() }
        .onChange(of: deps.dosi.items.last?.id) { _, _ in deps.dosi.see() }
        .onChange(of: deps.workbench.dosiAsked) { _, _ in focusRequest += 1 }
        .onChange(of: composing, initial: true) { _, composing in deps.workbench.dosiComposing = composing }
    }
}

extension DosiStore {
    var touched: [DosiTarget] {
        guard busy, let turn = items.last?.turn else { return [] }
        var targets: [DosiTarget] = []
        for item in items.reversed() where item.turn == turn {
            guard case let .tool(tool) = item.body, let target = tool.target, [.terminal, .project].contains(target.kind),
                  !targets.contains(target) else { continue }
            targets.append(target)
            if targets.count == 3 {
                break
            }
        }
        return targets.reversed()
    }
}

extension DosiTarget {
    var key: String {
        "\(kind.rawValue):\(value)"
    }
}
