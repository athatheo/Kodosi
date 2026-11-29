import KodosiBridge
import SwiftUI

/// What a wake of a computer from sleep does, in the runtime's words, with the sign for it: a check
/// when a test woke it, a warning when it does not wake until the person does what the words name.
public struct WakeLine<Trailing: View>: View {
    @Environment(\.theme) private var theme
    let note: String
    let wakes: ComputerPower.Wakes?
    @ContentBuilder let trailing: () -> Trailing

    public init(note: String, wakes: ComputerPower.Wakes?, @ContentBuilder trailing: @escaping () -> Trailing = { EmptyView() }) {
        self.note = note
        self.wakes = wakes
        self.trailing = trailing
    }

    public var body: some View {
        HStack(spacing: 12) {
            IconTile(symbol: "alarm", tint: TileTint.teal, size: 28)
            Text(note).appTextStyle(.body).foregroundStyle(theme.colors.ink).fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
            Spacer(minLength: 12)
            switch wakes {
            case .tested?: StatusSign(form: .done)
            case .blocked?: StatusSign(form: .failed)
            case .untested?, nil: EmptyView()
            }
            trailing()
        }
        .padding(.horizontal, 14).padding(.vertical, 8).frame(minHeight: 52)
    }
}
