import KodosiDesign
import KodosiTerminalSessions
import SwiftUI

struct TerminalSection: View {
    @Environment(AppModel.self) private var model
    @AppStorage(ThemePreference.storageKey) private var themePreference = ThemePreference.system.rawValue
    @AppStorage(AppFont.storageKey) private var appFont = AppFont.system.rawValue
    @AppStorage(TerminalAppearance.TextSize.storageKey) private var textSize = TerminalAppearance.TextSize.standard.rawValue
    @AppStorage(SummaryFirst.storageKey) private var summaryFirst = false
    @AppStorage(ScreenAwake.storageKey) private var keepScreenOn = false

    private var size: TerminalAppearance.TextSize {
        TerminalAppearance.TextSize(rawValue: textSize) ?? .standard
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            TerminalPreview(family: TerminalAppearance.fontFamily, size: CGFloat(size.points), lineHeight: 1.1, blinks: false)
            ListGroup(footer: "Larger text fits fewer characters on each line.") {
                ListRow(String(localized: "Appearance"), symbol: .appearance, tint: TileTint.graphite) {
                    SegmentedPill(selection: $themePreference, options: [
                        SegmentOption(value: ThemePreference.system.rawValue, title: String(localized: "Auto")),
                        SegmentOption(value: ThemePreference.light.rawValue, title: String(localized: "Light"), symbol: .sun),
                        SegmentOption(value: ThemePreference.dark.rawValue, title: String(localized: "Dark"), symbol: .moon),
                    ], compact: true, identifier: "settings.appearance")
                }
                ListRow(String(localized: "App font"), symbol: .textFormat, tint: TileTint.graphite) {
                    SegmentedPill(selection: $appFont, options: [
                        SegmentOption(value: AppFont.system.rawValue, title: String(localized: "System")),
                        SegmentOption(value: AppFont.kodosi.rawValue, title: "Kodosi"),
                    ], compact: true, identifier: "settings.appFont")
                }
                ListRow(String(localized: "Size"), symbol: .textSize, tint: TileTint.teal) {
                    SegmentedPill(selection: $textSize, options: TerminalAppearance.TextSize.allCases.map {
                        SegmentOption(value: $0.rawValue, title: $0.title)
                    }, compact: true, identifier: "settings.terminal.textSize")
                }
                ListRow(String(localized: "Title"), symbol: .title, tint: TileTint.blue) {
                    SegmentedPill(selection: $summaryFirst, options: [
                        SegmentOption(value: false, title: String(localized: "Name")),
                        SegmentOption(value: true, title: String(localized: "Summary")),
                    ], compact: true, identifier: "settings.terminal.title")
                }
                SwitchRow(String(localized: "Keep the screen on"), subtitle: String(localized: "While a session is open"),
                          symbol: .awake, tint: TileTint.amber, isOn: $keepScreenOn)
                    .accessibilityIdentifier("settings.terminal.keepScreenOn")
            }
        }
        .sensoryFeedback(.selection, trigger: themePreference)
        .sensoryFeedback(.selection, trigger: appFont)
        .sensoryFeedback(.selection, trigger: textSize)
        .sensoryFeedback(.selection, trigger: summaryFirst)
        .onChange(of: textSize) { _, _ in model.sessions.live.restyle() }
        .onChange(of: keepScreenOn) { _, _ in ScreenAwake.update() }
    }
}

private extension TerminalAppearance.TextSize {
    var title: String {
        switch self {
        case .smaller: String(localized: "Smaller")
        case .standard: String(localized: "Default")
        case .larger: String(localized: "Larger")
        }
    }
}

struct BarSection: View {
    @Environment(\.theme) private var theme
    @AppStorage(BarLayout.storageKey) private var layout = BarLayout()

    var body: some View {
        ListGroup(title: "Next to Sessions") {
            HStack(spacing: 8) {
                face(MainTab.sessions.barKey)
                    .foregroundStyle(theme.colors.inkFaint)
                    .accessibilityLabel(Text(verbatim: MainTab.sessions.title))
                ForEach(layout.slots.indices, id: \.self) { slot in
                    let place = layout.slots[slot]
                    Menu {
                        Picker(selection: Binding(get: { place }, set: { put($0, in: slot) })) {
                            Label("None", icon: .empty).tag(BarPlace?.none)
                            ForEach(BarPlace.allCases, id: \.self) { choice in
                                Label(choice.title, icon: choice.symbol).tag(BarPlace?.some(choice))
                            }
                        } label: {
                            Text("Next to Sessions")
                        }
                    } label: {
                        face(place?.barKey ?? .empty)
                    }
                    .buttonStyle(.kodosi(place == nil ? .ghost : .secondary))
                    .accessibilityLabel(Text("Key \(slot + 2)"))
                    .accessibilityValue(Text(verbatim: place?.title ?? String(localized: "None")))
                    .accessibilityIdentifier("settings.bar.\(slot)")
                }
                Menu {
                    Picker(selection: $layout.endsWithSettings) {
                        Label("More", icon: .more).tag(false)
                        Label(MainTab.settings.title, icon: MainTab.settings.symbol).tag(true)
                    } label: {
                        Text("Next to Sessions")
                    }
                } label: {
                    face(layout.endsWithSettings ? MainTab.settings.barKey : .placeMore)
                }
                .buttonStyle(.kodosi(.secondary))
                .accessibilityLabel(Text("Last key"))
                .accessibilityValue(Text(verbatim: layout.endsWithSettings ? MainTab.settings.title : String(localized: "More")))
                .accessibilityIdentifier("settings.bar.last")
            }
            .menuStyle(.button)
            .padding(.horizontal, 12).padding(.vertical, 10)
        }
        .sensoryFeedback(.selection, trigger: layout)
    }

    private func put(_ place: BarPlace?, in slot: Int) {
        var next = layout
        next.put(place, in: slot)
        layout = next
    }

    private func face(_ symbol: KodosiIcon) -> some View {
        Image(icon: symbol).font(scaled: 17, weight: .medium).frame(maxWidth: .infinity, minHeight: 24)
    }
}

struct NotificationsSection: View {
    @Environment(AppModel.self) private var model
    @Environment(\.openURL) private var openURL

    var body: some View {
        let push = model.push
        ListGroup(title: "Notifications") {
            SwitchRow(String(localized: "Your sessions"),
                      subtitle: push.permission == .denied ? String(localized: "Turn on notifications for Kodosi in Settings")
                          : String(localized: "When an agent needs you, finishes or fails"),
                      symbol: .bell, tint: TileTint.orange,
                      isOn: Binding(get: { push.enabled && push.permission == .allowed }, set: { on in
                          push.enabled = on
                          guard on else { return }
                          Task {
                              switch await push.current() {
                              case .denied:
                                  if let url = URL(string: UIApplication.openNotificationSettingsURLString) {
                                      openURL(url)
                                  }
                              case .notAsked:
                                  push.askOnce()
                              case .unknown, .allowed:
                                  break
                              }
                          }
                      }))
                      .accessibilityIdentifier("settings.notifications")
        }
        .task { push.refresh() }
    }
}

struct PrivacySection: View {
    @Environment(AppModel.self) private var model
    @State private var proof = AppLock.Proof.current

    var body: some View {
        ListGroup(title: "Privacy") {
            SwitchRow(title, subtitle: proof == nil ? String(localized: "Set a passcode on this device first")
                : String(localized: "When Kodosi opens and after a minute away"),
                symbol: .lock, tint: TileTint.green,
                isOn: Binding(get: { model.lock.enabled }, set: { on in Task { await model.lock.turn(on: on) } }))
                .disabled(proof == nil)
                .accessibilityIdentifier("settings.privacy.lock")
        }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)) { _ in
            proof = AppLock.Proof.current
        }
    }

    private var title: String {
        switch proof {
        case .faceID: String(localized: "Lock with Face ID")
        case .touchID: String(localized: "Lock with Touch ID")
        case .opticID: String(localized: "Lock with Optic ID")
        case .passcode, nil: String(localized: "Lock with the passcode")
        }
    }
}
