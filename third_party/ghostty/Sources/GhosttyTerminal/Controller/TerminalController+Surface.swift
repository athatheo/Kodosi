import GhosttyKit

extension TerminalController {
    func createSurface(
        bridge: TerminalCallbackBridge,
        configuration: TerminalSurfaceOptions,
        platformSetup: (inout ghostty_surface_config_s) -> Void
    ) -> ghostty_surface_t? {
        guard let app, let config else { return nil }

        var surfaceConfig = ghostty_surface_config_new()
        surfaceConfig.userdata = Unmanaged.passUnretained(bridge).toOpaque()
        surfaceConfig.context = GHOSTTY_SURFACE_CONTEXT_WINDOW
        surfaceConfig.backend = GHOSTTY_SURFACE_IO_BACKEND_HOST_MANAGED
        surfaceConfig.receive_userdata = surfaceConfig.userdata
        surfaceConfig.receive_buffer = InMemoryTerminalSession.receiveBufferCallback
        surfaceConfig.receive_resize = InMemoryTerminalSession.receiveResizeCallback
        bridge.session = configuration.session

        if let fontSize = configuration.fontSize {
            surfaceConfig.font_size = fontSize
        }

        platformSetup(&surfaceConfig)
        let overrides: GhosttyConfig?
        if configuration.hasSurfaceConfiguration {
            guard let prepared = GhosttyConfig(configuration.rendered(over: config.contents)) else { return nil }
            overrides = prepared
            surfaceConfig.config = prepared.rawValue
        } else {
            overrides = nil
        }
        guard let surface = ghostty_surface_new(app, &surfaceConfig) else { return nil }
        bridge.surfaceConfig = overrides
        bridge.rawSurface = surface
        if !retainedBridges.contains(where: { $0 === bridge }) {
            retainedBridges.append(bridge)
        }
        return surface
    }

    func remove(_ bridge: TerminalCallbackBridge) {
        retainedBridges.removeAll { $0 === bridge }
        bridge.surfaceConfig = nil
    }

    func updateSurface(
        _ surface: ghostty_surface_t,
        bridge: TerminalCallbackBridge,
        configuration: TerminalSurfaceOptions
    ) -> Bool {
        guard let config else { return false }
        let overrides: GhosttyConfig?
        if configuration.hasSurfaceConfiguration {
            let contents = configuration.rendered(over: config.contents)
            if contents == bridge.surfaceConfig?.contents { return true }
            guard let prepared = GhosttyConfig(contents) else { return false }
            overrides = prepared
        } else {
            overrides = nil
        }
        ghostty_surface_update_config(surface, (overrides ?? config).rawValue)
        bridge.surfaceConfig = overrides
        return true
    }
}
