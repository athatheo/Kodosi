import Foundation
import GhosttyKit
import Synchronization

@MainActor
public final class TerminalController {
    public static let shared = TerminalController()
    private static let initializeRuntime: Void = {
        ghostty_init(0, CommandLine.unsafeArgv)
    }()

    private(set) var app: ghostty_app_t?
    private(set) var config: GhosttyConfig?
    var retainedBridges: [TerminalCallbackBridge] = []
    private nonisolated let tickScheduled = Atomic(false)
    private let base: String
    private let theme: TerminalTheme
    private var effectiveColorScheme: TerminalColorScheme = .light

    public init(
        configuration: TerminalConfiguration = .default,
        theme: TerminalTheme = .default
    ) {
        _ = Self.initializeRuntime
        self.theme = theme
        let light = theme.configuration(for: .light)
        let requested = configuration.rendered
        if let prepared = Self.initialConfig(base: requested, theme: light) {
            base = requested
            config = prepared
        } else {
            base = TerminalConfiguration.default.rendered
            if base != requested {
                config = Self.initialConfig(base: base, theme: light)
            }
        }
        guard let config else { return }
        let userdata = Unmanaged.passUnretained(self).toOpaque()

        var runtimeConfig = ghostty_runtime_config_s(
            userdata: userdata,
            supports_selection_clipboard: false,
            wakeup_cb: terminalControllerWakeupCallback,
            action_cb: terminalControllerActionCallback,
            read_clipboard_cb: terminalControllerReadClipboardCallback,
            confirm_read_clipboard_cb: terminalControllerConfirmReadClipboardCallback,
            write_clipboard_cb: terminalControllerWriteClipboardCallback,
            close_surface_cb: terminalControllerCloseSurfaceCallback
        )

        app = ghostty_app_new(&runtimeConfig, config.rawValue)
    }

    private static func initialConfig(base: String, theme: TerminalConfiguration) -> GhosttyConfig? {
        if !theme.isEmpty, let themed = GhosttyConfig(theme.rendered(over: base)) {
            return themed
        }
        return GhosttyConfig(base)
    }

    func setColorScheme(_ scheme: TerminalColorScheme) {
        guard let app else { return }
        if scheme != effectiveColorScheme {
            let contents = theme.configuration(for: scheme).rendered(over: base)
            if contents != config?.contents {
                guard let next = GhosttyConfig(contents) else { return }
                ghostty_app_update_config(app, next.rawValue)
                for bridge in retainedBridges {
                    guard let surface = bridge.rawSurface else { continue }
                    ghostty_surface_update_config(surface, (bridge.surfaceConfig ?? next).rawValue)
                }
                config = next
            }
            effectiveColorScheme = scheme
        }
        ghostty_app_set_color_scheme(app, scheme.ghosttyValue)
    }

    nonisolated func requestTick() {
        guard !tickScheduled.exchange(true, ordering: .acquiringAndReleasing) else { return }
        DispatchQueue.main.async { [self] in
            // Producers that refill the mailbox during this tick need another turn.
            tickScheduled.store(false, ordering: .releasing)
            tick()
        }
    }

    public func tick() {
        guard let app else { return }
        ghostty_app_tick(app)
    }

    isolated deinit {
        if let app {
            ghostty_app_free(app)
        }
    }
}
