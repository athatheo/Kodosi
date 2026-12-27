import KodosiBridge
import SwiftUI

public extension ComputerPower.Busy {
    var label: String {
        switch self {
        case .waking: String(localized: "Waking…", bundle: .module)
        case .testing: String(localized: "Checking…", bundle: .module)
        }
    }
}

public extension KeepAwake {
    var title: String {
        switch self {
        case .agents: String(localized: "While agents work", bundle: .module)
        case .always: String(localized: "Always", bundle: .module)
        case .never: String(localized: "Off", bundle: .module)
        }
    }
}

public struct WakeRow: View {
    let wakes: ComputerPower.Wakes
    let note: String?
    let check: (() -> Void)?

    public init(wakes: ComputerPower.Wakes, note: String?, check: (() -> Void)?) {
        self.wakes = wakes
        self.note = note
        self.check = check
    }

    public var body: some View {
        ListRow(String(localized: "Wake from sleep", bundle: .module), subtitle: wakes == .blocked ? note : nil,
                symbol: .alarm, tint: TileTint.teal)
        {
            switch wakes {
            case .tested: StatusSign(form: .done)
            case .blocked: StatusSign(form: .failed)
            case .untested: EmptyView()
            }
            if let check {
                Button(action: check) { Text("Check…", bundle: .module) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
            }
        }
        .wholeSubtitle()
    }
}
