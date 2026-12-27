import KodosiBridge
import SwiftUI

public struct DeviceTrustChoices: View {
    @Environment(\.theme) private var theme
    @State private var confirmingReset = false
    @State private var enteringRecoveryKey = false
    @State private var recoveryKey = ""
    @FocusState private var keyFocused: Bool
    let account: AccountStore
    let device: String
    let scan: (() -> Void)?

    public init(account: AccountStore, device: String, scan: (() -> Void)? = nil) {
        self.account = account
        self.device = device
        self.scan = scan
    }

    private var state: AccountState {
        account.state
    }

    public var body: some View {
        ZStack {
            content
                .transition(.opacity)
        }
        .animation(theme.motion.fade, value: state)
        .confirmationDialog(
            Text("Start fresh on this \(device)?", bundle: .module), isPresented: $confirmingReset, titleVisibility: .visible,
        ) {
            Button(role: .destructive, action: account.startFresh) { Text("Start fresh", bundle: .module) }
                .accessibilityIdentifier("deviceTrust.confirmReset")
        } message: {
            Text("""
            Your other devices lose access until you approve them again from this \(device). \
            Friends must confirm your identity again. \
            You must recreate your projects. \
            If your account has devices, this \(device) waits a day. \
            To keep your friends and projects, cancel and use another device or a recovery key.
            """, bundle: .module)
        }
    }

    @ContentBuilder
    private var content: some View {
        switch state.step {
        case .choosing:
            choices
        case .asking:
            ProgressCaption(text: String(localized: "Asking your other devices", bundle: .module))
        case .showingCode:
            showsCode(state.code ?? "", state.qr ?? [])
        case .joining:
            VStack(spacing: 14) {
                ProgressCaption(text: String(localized: "Waiting for your computer", bundle: .module))
                cancelRequest
            }
        case .recovering:
            ProgressCaption(text: String(localized: "Checking your recovery key", bundle: .module))
        case .startingFresh:
            ProgressCaption(text: String(localized: "Starting fresh", bundle: .module))
        case .waiting:
            if let reset = state.reset { waits(for: reset) }
        case .restoring, .signedOut, .opening, .browser, .finishing, .ready:
            EmptyView()
        }
    }

    private var choices: some View {
        VStack(spacing: 12) {
            problem
            if let scan {
                Button(action: scan) {
                    Label {
                        Text("Scan the code on your computer", bundle: .module).trustLabel()
                    } icon: {
                        Image(icon: .scan)
                    }
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(.kodosi(.primary, size: .large))
                .accessibilityIdentifier("deviceTrust.scan")
            }
            Button(action: account.requestDeviceApproval) {
                Text("Approve from another device", bundle: .module).trustLabel().frame(maxWidth: .infinity)
            }
            .buttonStyle(.kodosi(scan == nil ? .primary : .secondary, size: .large))
            .accessibilityIdentifier("deviceTrust.request")
            ZStack {
                if enteringRecoveryKey {
                    recoveryField
                        .transition(.opacity.combined(with: .scale(scale: 0.96)))
                } else {
                    Button {
                        enteringRecoveryKey = true
                        keyFocused = true
                    } label: {
                        Text("Use my recovery key", bundle: .module).trustLabel().frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.kodosi(.secondary, size: .large))
                    .accessibilityIdentifier("deviceTrust.useRecoveryKey")
                }
            }
            Button { confirmingReset = true } label: { Text("I have no other device", bundle: .module).trustLabel() }
                .buttonStyle(.kodosi(.ghost))
                .accessibilityIdentifier("deviceTrust.reset")
            Button(action: account.restartSignIn) { Text("Sign in again", bundle: .module).trustLabel() }
                .buttonStyle(.kodosi(.ghost))
                .accessibilityIdentifier("deviceTrust.signInAgain")
        }
        .animation(theme.motion.spring, value: enteringRecoveryKey)
    }

    @ContentBuilder
    private var problem: some View {
        if let message = state.message {
            ErrorNote(message: message)
                .accessibilityIdentifier("deviceTrust.error")
        }
    }

    private var cancelRequest: some View {
        Button(action: account.cancelDeviceApproval) { Text("Cancel request", bundle: .module) }
            .buttonStyle(.kodosi(.ghost))
            .accessibilityIdentifier("deviceTrust.cancelRequest")
    }

    private func showsCode(_ code: String, _ qr: [String]) -> some View {
        VStack(spacing: 18) {
            if qr.isEmpty {
                typedCodeSteps
            } else {
                ViewThatFits(in: .vertical) {
                    scannedCode(qr, side: 200)
                    scannedCode(qr, side: 132)
                    typedCodeSteps
                }
            }
            VerificationCode(code: code, identifier: "deviceTrust.code")
            ProgressCaption(text: String(localized: "Waiting for approval", bundle: .module))
            cancelRequest
        }
    }

    private func waits(for reset: DeviceReset) -> some View {
        VStack(spacing: 14) {
            problem
            Text("""
            This \(device) can start fresh after \(reset.readyAt, format: .dateTime.weekday(.wide).hour().minute()). \
            Until then, your other devices can stop it. \
            To keep your friends and projects, approve this device from one of them.
            """, bundle: .module)
                .appTextStyle(.callout)
                .foregroundStyle(theme.colors.inkMuted)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("deviceTrust.waiting")
            Button(action: account.startFresh) {
                Text("Start fresh", bundle: .module).frame(maxWidth: .infinity)
            }
            .buttonStyle(.kodosi(.primary, size: .large))
            .disabled(!reset.ready)
            .accessibilityIdentifier("deviceTrust.startFresh")
            Button(action: account.stopReset) { Text("Do not start fresh", bundle: .module) }
                .buttonStyle(.kodosi(.ghost))
                .accessibilityIdentifier("deviceTrust.stopReset")
        }
    }

    private var typedCodeSteps: some View {
        steps(Text("On a device you already use, open Settings and choose Add a device. Then enter this code.", bundle: .module))
    }

    private func scannedCode(_ qr: [String], side: CGFloat) -> some View {
        VStack(spacing: 18) {
            steps(Text("On a device you already use, open Settings and choose Add a device. Then scan this code, or enter it.", bundle: .module))
            ScanCodeCard {
                ScanCode(rows: qr)
                    .accessibilityElement()
                    .accessibilityLabel(Text("QR code of this code", bundle: .module))
                    .accessibilityAddTraits(.isImage)
                    .accessibilityIdentifier("deviceTrust.qr")
            }
            .frame(width: side, height: side)
            .arrive()
        }
    }

    private func steps(_ text: Text) -> some View {
        text
            .appTextStyle(.callout)
            .foregroundStyle(theme.colors.inkMuted)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
    }

    private var recoveryField: some View {
        HStack(spacing: 8) {
            TextField(text: $recoveryKey) { Text("Recovery key", bundle: .module) }
            #if os(iOS)
                .textInputAutocapitalization(.characters)
                .submitLabel(.go)
            #endif
                .textFieldStyle(.plain)
                .autocorrectionDisabled()
                .focused($keyFocused)
                .onSubmit(recover)
                .font(mac: 12, ios: .callout, design: .monospaced)
                .accessibilityIdentifier("deviceTrust.recoveryKey")
            Button(action: recover) { Text("Approve", bundle: .module) }
                .buttonStyle(.kodosi(.primary))
                .disabled(recoveryKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                .accessibilityIdentifier("deviceTrust.recover")
        }
        .padding(.leading, 18)
        .padding(.trailing, 4)
        .frame(minHeight: 52)
        .raisedCapsule(elevation: keyFocused ? .lifted : .resting)
        .animation(theme.motion.hover, value: keyFocused)
    }

    /// The key stays in its field, so a person who mistyped one character corrects only that one.
    private func recover() {
        account.useRecoveryKey(recoveryKey)
    }
}

private extension Text {
    func trustLabel() -> some View {
        lineLimit(nil)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.vertical, 8)
    }
}
