import SwiftUI
#if os(macOS)
    import AppKit
#endif

private struct KodosiThemeModifier: ViewModifier {
    let ground: Bool
    @Environment(\.colorScheme) private var systemColorScheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @AppStorage(ThemePreference.storageKey) private var preference: String = ThemePreference.system.rawValue
    @AppStorage(MotionPreference.storageKey) private var reducesMotion = false
    @AppStorage(AppFont.storageKey) private var appFont = AppFont.system.rawValue
    #if os(macOS)
        @AppStorage(TextSize.storageKey) private var textSize = TextSize.normal.rawValue
        @State private var windowVisible = true
    #else
        @Environment(\.scenePhase) private var scenePhase
    #endif

    private var onScreen: Bool {
        #if os(macOS)
            windowVisible
        #else
            // Treat `.inactive` as on-screen so transient overlays (like Notification Center)
            // do not pause animations.
            scenePhase != .background
        #endif
    }

    private var resolved: AppTheme {
        let pref = ThemePreference(rawValue: preference) ?? .system
        let theme = pref.resolve(systemColorScheme: systemColorScheme).reducingMotion(reduceMotion || reducesMotion || !onScreen)
            .usingFont(AppFont(rawValue: appFont) ?? .system)
        #if os(macOS)
            return theme.scalingText((TextSize(rawValue: textSize) ?? .normal).scale)
        #else
            return theme
        #endif
    }

    private var colorSchemeOverride: ColorScheme? {
        let pref = ThemePreference(rawValue: preference) ?? .system
        return pref.preferredColorScheme
    }

    func body(content: Content) -> some View {
        let theme = resolved
        content
            .transaction { transaction in
                if theme.motion.reduced {
                    transaction.animation = nil
                    transaction.disablesAnimations = true
                }
            }
            .environment(\.theme, theme)
            .environment(\.onScreen, onScreen)
            .transformEnvironment(\.font) { font in
                // Text that sets no font takes the app's font; a font set further up stays.
                if font == nil {
                    font = theme.defaultFont
                }
            }
            .tint(theme.colors.accent)
            .background {
                if ground {
                    theme.colors.ground.ignoresSafeArea()
                }
            }
        #if os(macOS)
            .background(WindowVisibility(visible: $windowVisible))
        #endif
            .preferredColorScheme(colorSchemeOverride)
    }
}

#if os(macOS)
    private struct WindowVisibility: NSViewRepresentable {
        @Binding var visible: Bool

        func makeNSView(context _: Context) -> Probe {
            Probe { visible = $0 }
        }

        func updateNSView(_: Probe, context _: Context) {}

        final class Probe: NSView {
            private let changed: (Bool) -> Void
            private var observer: any NSObjectProtocol?

            init(changed: @escaping (Bool) -> Void) {
                self.changed = changed
                super.init(frame: .zero)
            }

            @available(*, unavailable)
            required init?(coder _: NSCoder) {
                fatalError("init(coder:) is not available")
            }

            isolated deinit {
                if let observer {
                    NotificationCenter.default.removeObserver(observer)
                }
            }

            override func hitTest(_: NSPoint) -> NSView? {
                nil
            }

            override func viewDidMoveToWindow() {
                super.viewDidMoveToWindow()
                if let observer {
                    NotificationCenter.default.removeObserver(observer)
                }
                observer = window.map { window in
                    NotificationCenter.default.addObserver(
                        forName: NSWindow.didChangeOcclusionStateNotification, object: window, queue: .main,
                    ) { [weak self] _ in
                        MainActor.assumeIsolated { self?.report() }
                    }
                }
                DispatchQueue.main.async { [weak self] in self?.report() }
            }

            private func report() {
                guard let window else { return }
                changed(window.occlusionState.contains(.visible))
            }
        }
    }
#endif

public extension View {
    func kodosiTheme(ground: Bool = true) -> some View {
        modifier(KodosiThemeModifier(ground: ground))
    }
}
