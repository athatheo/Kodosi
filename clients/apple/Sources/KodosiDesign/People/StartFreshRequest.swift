import KodosiBridge
import SwiftUI

public struct StartFreshRequest: View {
    @Environment(\.theme) private var theme
    let reset: DeviceReset
    let stop: () -> Void

    public init(reset: DeviceReset, stop: @escaping () -> Void) {
        self.reset = reset
        self.stop = stop
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label {
                Text("\(reset.deviceLabel) asked to start fresh", bundle: .module)
            } icon: {
                Image(icon: .warning.fill).foregroundStyle(theme.colors.danger)
            }
            .appTextStyle(.headline)
            .foregroundStyle(theme.colors.ink)
            Text("""
            The requesting device can start fresh after \(reset.readyAt, format: .dateTime.weekday(.wide).hour().minute()). \
            If it does, all your devices lose access. \
            Stop the request unless you made it.
            """, bundle: .module)
                .appTextStyle(.footnote)
                .foregroundStyle(theme.colors.inkMuted)
                .fixedSize(horizontal: false, vertical: true)
            Button(action: stop) { Text("Stop request", bundle: .module) }
                .buttonStyle(.kodosi(.primary))
                .accessibilityIdentifier("devices.reset.stop")
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .raised(Radius.xl, fill: theme.colors.raised)
    }
}
