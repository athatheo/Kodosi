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
            } else if deps.listener.refusedMicrophone {
                CautionNote(message: String(localized: "Kodosi may not use the microphone."), identifier: "dosi.listen.microphone",
                            dismiss: { deps.listener.refusedMicrophone = false })
                {
                    Button("Open System Settings") {
                        Privacy.open(.microphone)
                        deps.listener.refusedMicrophone = false
                    }
                    .buttonStyle(.kodosi(.tinted, size: .small))
                    .accessibilityIdentifier("dosi.listen.microphone.settings")
                }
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
        .animation(theme.motion.spring, value: deps.listener.refusedMicrophone)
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
