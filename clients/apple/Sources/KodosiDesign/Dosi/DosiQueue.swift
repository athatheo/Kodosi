import KodosiBridge
import SwiftUI

public struct DosiQueue: View {
    @Environment(\.theme) private var theme
    let dosi: DosiStore

    public init(_ dosi: DosiStore) {
        self.dosi = dosi
    }

    public var body: some View {
        ForEach(dosi.queued) { queued in
            HStack(spacing: 6) {
                Image(icon: .clock).font(scaled: 9, weight: .semibold).foregroundStyle(theme.colors.inkFaint)
                VStack(alignment: .leading, spacing: 2) {
                    if !queued.text.isEmpty {
                        Text(verbatim: queued.text).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).lineLimit(1)
                    }
                    if let files = queued.attachments, !files.isEmpty {
                        MessageFiles(files: files.map(\.name), size: 22)
                    }
                }
                Spacer(minLength: 2)
                IconButton(title: "Do not send", bundle: .module, symbol: .close,
                           identifier: "dosi.queued.remove.\(AccessibilityIdentifier.token(queued.id))", size: 20)
                {
                    dosi.unqueue(queued)
                }
            }
            .padding(.leading, 10).padding(.trailing, 2).padding(.vertical, 3)
            .background { BezelBackground(shape: RoundedRectangle(cornerRadius: Radius.md), fill: theme.colors.raised, bezel: .quiet) }
            .transition(AnyTransition.rise)
        }
    }
}

public struct DosiConnectionNote: View {
    @Environment(\.theme) private var theme
    let dosi: DosiStore
    let account: AccountStore
    let connecting: String

    public init(_ dosi: DosiStore, account: AccountStore, connecting: String) {
        self.dosi = dosi
        self.account = account
        self.connecting = connecting
    }

    public var body: some View {
        HStack(spacing: 8) {
            if !account.online {
                Label { Text("Offline", bundle: .module) } icon: { Image(icon: .offline) }
            } else if let problem = dosi.snapshot?.syncProblem {
                Text(verbatim: problem).fixedSize(horizontal: false, vertical: true)
            } else {
                ProgressCaption(text: connecting)
            }
            Spacer(minLength: 0)
            Button {
                account.retryConnection()
            } label: {
                Text("Try again", bundle: .module)
            }
            .buttonStyle(.kodosi(.secondary, size: .small))
            .accessibilityIdentifier("dosi.retry")
        }
        .appTextStyle(.footnote)
        .foregroundStyle(theme.colors.inkMuted)
        .accessibilityIdentifier("dosi.connecting")
    }
}
