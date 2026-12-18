import AppKit
import Foundation
import GhosttyKit
@testable import GhosttyTerminal
import Testing

private let viewGrids = LockedValues<TerminalGridMetrics>()

private func recordViewGrids(_ config: inout ghostty_surface_config_s) {
    config.receive_resize = { _, columns, rows, _, _ in
        viewGrids.append(TerminalGridMetrics(columns: columns, rows: rows))
    }
}

@MainActor
@Suite(.serialized)
struct TerminalLifecycleTests {
    @Test
    func `a snapshot restores a live host managed surface transactionally`() async throws {
        let view = NSView(frame: NSRect(x: 0, y: 0, width: 640, height: 480))
        view.wantsLayer = true
        let session = InMemoryTerminalSession(write: { _ in }, resize: { _, _ in })
        let controller = TerminalController()
        let bridge = TerminalCallbackBridge()
        let restoreInProgress = LockedFlag()
        var selectionChanges = 0
        var callbacksDuringRestore = 0
        bridge.onSelectionChanged = {
            if restoreInProgress.value {
                callbacksDuringRestore += 1
            }
            selectionChanges += 1
        }
        let surface = try #require(controller.createSurface(
            bridge: bridge,
            configuration: TerminalSurfaceOptions(session: session),
            platformSetup: { config in
                config.platform_tag = GHOSTTY_PLATFORM_MACOS
                config.platform = ghostty_platform_u(
                    macos: ghostty_platform_macos_s(
                        nsview: Unmanaged.passUnretained(view).toOpaque()
                    )
                )
                config.scale_factor = 1
            }
        ))
        session.setSurface(surface)
        defer {
            session.clearSurface(ifMatches: surface)
            ghostty_surface_free(surface)
            controller.remove(bridge)
        }

        let fixtureURL = try #require(Bundle.module.url(forResource: "visual-checkpoint", withExtension: "snapshot"))
        let checkpoint = try Data(contentsOf: fixtureURL)
        let initial = Data("select me".utf8)
        #expect(session.receive(initial))
        session.waitForPendingOutput()
        #expect("select_all".withCString {
            ghostty_surface_binding_action(surface, $0, UInt("select_all".utf8.count))
        })
        #expect(ghostty_surface_has_selection(surface))
        try? await Task.sleep(for: .milliseconds(20))
        selectionChanges = 0
        let restored = await Task.detached {
            restoreInProgress.value = true
            defer { restoreInProgress.value = false }
            return session.restoreCheckpointSynchronously(checkpoint, console: false)
        }.value
        #expect(restored)
        #expect(callbacksDuringRestore == 0)
        #expect(!ghostty_surface_has_selection(surface))
        let size = ghostty_surface_size(surface)
        #expect(size.columns == 8)
        #expect(size.rows == 2)
        let viewportText = session.readViewportText()
        #expect(viewportText?.filter { !$0.isWhitespace }.contains("ALT") == true, "Restored viewport: \(viewportText ?? "nil")")
        controller.tick()
        try? await Task.sleep(for: .milliseconds(20))
        #expect(selectionChanges == 1)

        let beforeSize = ghostty_surface_size(surface)
        #expect(await !session.restoreCheckpoint(Data("{".utf8)))
        controller.tick()
        try? await Task.sleep(for: .milliseconds(20))
        #expect(selectionChanges == 1)
        let afterSize = ghostty_surface_size(surface)
        #expect(afterSize.columns == beforeSize.columns)
        #expect(afterSize.rows == beforeSize.rows)

        #expect(await session.restoreCheckpoint(checkpoint))
        #expect(callbacksDuringRestore == 0)
    }

    @Test
    func `a host resize sets the grid, and the view's own size does not`() async throws {
        let view = NSView(frame: NSRect(x: 0, y: 0, width: 640, height: 480))
        view.wantsLayer = true
        let session = InMemoryTerminalSession(write: { _ in }, resize: { _, _ in })
        let controller = TerminalController()
        let bridge = TerminalCallbackBridge()
        let surface = try #require(controller.createSurface(
            bridge: bridge,
            configuration: TerminalSurfaceOptions(session: session),
            platformSetup: { config in
                config.platform_tag = GHOSTTY_PLATFORM_MACOS
                config.platform = ghostty_platform_u(macos: ghostty_platform_macos_s(
                    nsview: Unmanaged.passUnretained(view).toOpaque()
                ))
                config.scale_factor = 1
            }
        ))
        session.setSurface(surface)
        defer {
            session.clearSurface(ifMatches: surface)
            ghostty_surface_free(surface)
            controller.remove(bridge)
        }
        let visibleCrosses = {
            session.waitForPendingOutput()
            return session.readViewportText()?.count { $0 == "x" }
        }

        #expect(session.applyHostResize(TerminalGridMetrics(
            columns: 10, rows: 4, cellWidthPixels: 7, cellHeightPixels: 15
        )))
        #expect(session.receive(String(repeating: "x", count: 25) + "\r\ny\r\nz"))
        #expect(visibleCrosses() == 15)
        let hostGrid = ghostty_surface_size(surface)
        #expect(hostGrid.columns == 10)
        #expect(hostGrid.rows == 4)

        ghostty_surface_set_size(surface, 320, 240)
        try? await Task.sleep(for: .milliseconds(200))
        let afterViewResize = ghostty_surface_size(surface)
        #expect(afterViewResize.columns == 10)
        #expect(afterViewResize.rows == 4)
        #expect(session.receive("\u{1B}[?40h"))
        #expect(visibleCrosses() == 15)
        #expect(session.receive("\r\nw"))
        #expect(visibleCrosses() == 5)
    }

    @Test
    func `the host gets the size of a view that returns to the host's grid`() async throws {
        let view = NSView(frame: NSRect(x: 0, y: 0, width: 640, height: 480))
        view.wantsLayer = true
        let session = InMemoryTerminalSession(write: { _ in }, resize: { _, _ in })
        let controller = TerminalController()
        let bridge = TerminalCallbackBridge()
        let earlierViewGrids = viewGrids.values.count
        let surface = try #require(controller.createSurface(
            bridge: bridge,
            configuration: TerminalSurfaceOptions(session: session),
            platformSetup: { config in
                config.platform_tag = GHOSTTY_PLATFORM_MACOS
                config.platform = ghostty_platform_u(macos: ghostty_platform_macos_s(
                    nsview: Unmanaged.passUnretained(view).toOpaque()
                ))
                config.scale_factor = 1
                recordViewGrids(&config)
            }
        ))
        session.setSurface(surface)
        defer {
            session.clearSurface(ifMatches: surface)
            ghostty_surface_free(surface)
            controller.remove(bridge)
        }
        #expect(session.applyHostResize(TerminalGridMetrics(
            columns: 10, rows: 4, cellWidthPixels: 7, cellHeightPixels: 15
        )))
        session.waitForPendingOutput()
        let hostGrid = ghostty_surface_size(surface)
        let wider = TerminalGridMetrics(columns: 11, rows: 4)
        let fitting = TerminalGridMetrics(columns: 10, rows: 4)

        ghostty_surface_set_size(surface, hostGrid.width_px + hostGrid.cell_width_px, hostGrid.height_px)
        #expect(await viewGrids.last(after: earlierViewGrids, awaiting: wider) == wider)
        ghostty_surface_set_size(surface, hostGrid.width_px, hostGrid.height_px)
        #expect(await viewGrids.last(after: earlierViewGrids, awaiting: fitting) == fitting)
    }

    @Test
    func `surface initialization and checkpoint restore retain destination scrollback`() async throws {
        let fixtureURL = try #require(Bundle.module.url(forResource: "visual-checkpoint", withExtension: "snapshot"))
        let checkpoint = try Data(contentsOf: fixtureURL)
        for budget in [0, 64 * 1024 * 1024] {
            let view = NSView(frame: NSRect(x: 0, y: 0, width: 160, height: 80))
            view.wantsLayer = true
            let session = InMemoryTerminalSession(write: { _ in }, resize: { _, _ in })
            let controller = TerminalController(configuration: .init { $0.withCustom("scrollback-limit-bytes", "0") })
            let bridge = TerminalCallbackBridge()
            let surface = try #require(controller.createSurface(
                bridge: bridge,
                configuration: TerminalSurfaceOptions(session: session, scrollbackLimitBytes: budget),
                platformSetup: { config in
                    config.platform_tag = GHOSTTY_PLATFORM_MACOS
                    config.platform = ghostty_platform_u(macos: ghostty_platform_macos_s(
                        nsview: Unmanaged.passUnretained(view).toOpaque()
                    ))
                    config.scale_factor = 1
                }
            ))
            session.setSurface(surface)
            defer {
                session.clearSurface(ifMatches: surface)
                ghostty_surface_free(surface)
                controller.remove(bridge)
            }
            for restore in [false, true] {
                if restore {
                    #expect(await session.restoreCheckpoint(checkpoint))
                }
                #expect(session.receive(Data("\u{1B}[?1049l\u{1B}[2J\u{1B}[3J\u{1B}[H".utf8)))
                let lines = (0 ..< 12000).map { "\($0)\r\n" }.joined()
                #expect(session.receive(Data(lines.utf8)))
                session.waitForPendingOutput()
                #expect("select_all".withCString { ghostty_surface_binding_action(surface, $0, 10) })
                var selected = ghostty_text_s()
                #expect(ghostty_surface_read_selection(surface, &selected))
                defer { ghostty_surface_free_text(surface, &selected) }
                let count = selected.text.map { pointer in
                    String(decoding: UnsafeRawBufferPointer(start: pointer, count: Int(selected.text_len)), as: UTF8.self)
                        .split(separator: "\n").count
                } ?? 0
                if budget == 0 {
                    #expect(count <= Int(ghostty_surface_size(surface).rows))
                } else {
                    #expect(count >= 12000)
                }
            }
        }
    }

    @Test
    func `switching controllers and tearing down a surface release the old callbacks`() {
        let session = InMemoryTerminalSession(write: { _ in }, resize: { _, _ in })
        let controller = TerminalController()
        let view = TerminalView(frame: NSRect(x: 0, y: 0, width: 640, height: 480))
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 640, height: 480),
            styleMask: [.titled],
            backing: .buffered,
            defer: false
        )
        view.controller = controller
        view.configuration = TerminalSurfaceOptions(session: session)
        window.contentView = view
        view.core.rebuildIfReady()

        #expect(session.currentSurface != nil)
        #expect(controller.retainedBridges.count == 1)

        view.configuration = TerminalSurfaceOptions(session: session, fontSize: 15)
        let firstConfigReleased = { [weak config = view.core.bridge.surfaceConfig] in config == nil }
        #expect(!firstConfigReleased())
        let replacement = TerminalController()
        view.controller = replacement
        #expect(controller.retainedBridges.isEmpty)
        #expect(firstConfigReleased())
        #expect(session.currentSurface != nil)
        #expect(replacement.retainedBridges.count == 1)

        let lastConfigReleased = { [weak config = view.core.bridge.surfaceConfig] in config == nil }
        #expect(!lastConfigReleased())
        view.tearDownSurface()
        #expect(lastConfigReleased())
        #expect(session.currentSurface == nil)
        #expect(replacement.retainedBridges.isEmpty)
    }

    @Test
    func `rebuilding a view retires its surface only after the last native write`() async throws {
        let (started, writer) = AsyncStream<Void>.makeStream()
        let detached = DispatchSemaphore(value: 0)
        let writes = LockedValues<Data>()
        let session = InMemoryTerminalSession(
            write: { writes.append($0) },
            resize: { _, _ in },
            surfaceWrite: { surface, data in
                if data.starts(with: "old".utf8) {
                    writer.yield()
                    guard detached.wait(timeout: .now() + 5) == .success else {
                        Issue.record("The UI waited for a writer that needs the UI to drain its mailbox")
                        return
                    }
                }
                data.withUnsafeBytes { bytes in
                    ghostty_surface_write_buffer(surface, bytes.bindMemory(to: UInt8.self).baseAddress!, UInt(bytes.count))
                }
            }
        )
        let controller = TerminalController()
        let view = TerminalView(frame: NSRect(x: 0, y: 0, width: 640, height: 480))
        let window = NSWindow(contentRect: view.frame, styleMask: [.titled], backing: .buffered, defer: false)
        view.controller = controller
        view.configuration = .init(session: session)
        window.contentView = view
        defer {
            view.tearDownSurface()
            window.contentView = nil
        }
        let old = try #require(view.surface)
        weak let oldBridge = view.core.bridge
        #expect(session.receive("old" + String(repeating: "\u{1B}]2;title\u{7}", count: 65)))
        for await _ in started { break }
        #expect(!session.restoreCheckpointSynchronously(Data([1]), console: false))
        #expect(session.receive("stale"))
        view.core.rebuildIfReady()
        #expect(old.rawValue == nil)
        #expect(oldBridge != nil && oldBridge !== view.core.bridge)
        #expect(view.showsSession)
        if let oldBridge {
            "late".utf8CString.withUnsafeBytes { bytes in
                InMemoryTerminalSession.receiveBufferCallback(
                    Unmanaged.passUnretained(oldBridge).toOpaque(), bytes.bindMemory(to: UInt8.self).baseAddress!, 4
                )
            }
        }
        #expect(writes.values.isEmpty)
        #expect(session.receive("fresh"))
        detached.signal()
        await Task.detached { session.waitForPendingOutput() }.value
        await withCheckedContinuation { turn in DispatchQueue.main.async { turn.resume() } }
        #expect(oldBridge == nil)
        #expect(controller.retainedBridges.count == 1)
        #expect(controller.retainedBridges.first === view.core.bridge)
        #expect(session.readViewportText()?.trimmingCharacters(in: .whitespacesAndNewlines) == "fresh")
    }

    @Test
    func `only the view that shows a terminal types into it`() {
        let writes = LockedValues<Data>()
        let session = InMemoryTerminalSession(write: { writes.append($0) }, resize: { _, _ in })
        let earlier = TerminalCallbackBridge()
        let shown = TerminalCallbackBridge()
        for (bridge, address) in [(earlier, 1), (shown, 2)] {
            bridge.attach(testLifecycleSurface(address), to: session)
            session.setSurface(testLifecycleSurface(address))
        }
        defer { session.clearSurface(ifMatches: testLifecycleSurface(2)) }

        for (bridge, text) in [(earlier, "old view"), (shown, "shown view")] {
            Array(text.utf8).withUnsafeBufferPointer { bytes in
                InMemoryTerminalSession.receiveBufferCallback(
                    Unmanaged.passUnretained(bridge).toOpaque(),
                    bytes.baseAddress!,
                    bytes.count
                )
            }
        }

        #expect(writes.values == [Data("shown view".utf8)])
    }

    @Test
    func `only the view that shows a terminal sets its size`() async throws {
        let sizes = LockedValues<TerminalGridMetrics>()
        let session = InMemoryTerminalSession(write: { _ in }, resize: { size, _ in sizes.append(size) })
        let controller = TerminalController()
        let earlier = TerminalView(frame: NSRect(x: 0, y: 0, width: 640, height: 480))
        let shown = TerminalView(frame: NSRect(x: 0, y: 0, width: 960, height: 480))
        let earlierViewGrids = viewGrids.values.count
        let earlierSetup = earlier.core.platformSetup
        earlier.core.platformSetup = { config in
            earlierSetup?(&config)
            recordViewGrids(&config)
        }
        let windows = [earlier, shown].map { view in
            let window = NSWindow(contentRect: view.frame, styleMask: [.titled], backing: .buffered, defer: false)
            view.controller = controller
            view.configuration = TerminalSurfaceOptions(session: session)
            window.contentView = view
            return window
        }
        defer {
            earlier.tearDownSurface()
            shown.tearDownSurface()
            windows.forEach { $0.contentView = nil }
        }
        let cell = try ghostty_surface_size(#require(shown.surface?.rawValue))
        let scale = shown.core.scaleFactor()
        let grid = { (width: Double, height: Double) in
            let metrics = TerminalConfiguration().grid(
                widthPixels: UInt32(width * scale),
                heightPixels: UInt32(height * scale),
                scale: scale,
                cellWidthPixels: cell.cell_width_px,
                cellHeightPixels: cell.cell_height_px
            )
            return TerminalGridMetrics(columns: metrics.columns, rows: metrics.rows)
        }
        let reports = sizes.values.count

        windows[0].setContentSize(NSSize(width: 320, height: 240))
        earlier.core.synchronizeMetrics()

        #expect(session.currentSurface == shown.surface?.rawValue)
        #expect(await viewGrids.last(after: earlierViewGrids, awaiting: grid(320, 240)) == grid(320, 240))
        #expect(sizes.values.count == reports)
        #expect(sizes.values.last?.columns == grid(960, 480).columns)
    }

    @Test
    func `host managed parser reports stay native while literal user bytes pass through`() throws {
        let view = NSView(frame: NSRect(x: 0, y: 0, width: 640, height: 480))
        view.wantsLayer = true
        let writes = LockedValues<Data>()
        let session = InMemoryTerminalSession(
            write: { writes.append($0) },
            resize: { _, _ in }
        )
        let controller = TerminalController()
        let bridge = TerminalCallbackBridge()
        let surface = try #require(controller.createSurface(
            bridge: bridge,
            configuration: TerminalSurfaceOptions(session: session),
            platformSetup: { config in
                config.platform_tag = GHOSTTY_PLATFORM_MACOS
                config.platform = ghostty_platform_u(
                    macos: ghostty_platform_macos_s(
                        nsview: Unmanaged.passUnretained(view).toOpaque()
                    )
                )
                config.scale_factor = 1
            }
        ))
        session.setSurface(surface)
        defer {
            session.clearSurface(ifMatches: surface)
            ghostty_surface_free(surface)
            controller.remove(bridge)
        }

        #expect(session.receive(Data("\u{1B}[6n\u{1B}[?1004$p\u{1B}P$qm\u{1B}\\".utf8)))
        session.waitForPendingOutput()
        #expect(writes.values.isEmpty)

        let literal = Data("\u{1B}[I\u{1B}[O\u{1B}[?1004;1$y\u{1B}P1$r0m\u{1B}\\".utf8)
        session.sendInput(literal)
        #expect(writes.values == [literal])
    }

    @Test
    func `programs write the clipboard and only the focused view asks before a read`() async {
        let writes = LockedValues<Data>()
        let delegate = ClipboardReadDelegate(allows: true)
        let session = InMemoryTerminalSession(write: { writes.append($0) }, resize: { _, _ in })
        let controller = TerminalController(configuration: .init {
            $0.withCustom("clipboard-read", "allow")
            $0.withCustom("clipboard-write", "allow")
        })
        let coordinator = TerminalSurfaceCoordinator()
        let hostView = NSView(frame: NSRect(x: 0, y: 0, width: 640, height: 480))
        hostView.wantsLayer = true
        let window = NSWindow(
            contentRect: hostView.frame,
            styleMask: [.titled],
            backing: .buffered,
            defer: false
        )
        window.contentView = hostView
        coordinator.isAttached = { hostView.window != nil }
        coordinator.scaleFactor = { 1 }
        coordinator.viewSize = { (hostView.bounds.width, hostView.bounds.height) }
        coordinator.platformSetup = { config in
            config.platform_tag = GHOSTTY_PLATFORM_MACOS
            config.platform = ghostty_platform_u(
                macos: ghostty_platform_macos_s(
                    nsview: Unmanaged.passUnretained(hostView).toOpaque()
                )
            )
        }
        coordinator.configuration = .init(session: session)
        coordinator.controller = controller
        coordinator.delegate = delegate
        let pasteboard = NSPasteboard.general
        let saved = (pasteboard.pasteboardItems ?? []).map { item in
            let copy = NSPasteboardItem()
            for type in item.types {
                if let data = item.data(forType: type) {
                    copy.setData(data, forType: type)
                }
            }
            return copy
        }
        defer {
            coordinator.freeSurface()
            window.contentView = nil
            pasteboard.clearContents()
            pasteboard.writeObjects(saved)
        }
        let output = { (bytes: String) in
            #expect(session.receive(Data(bytes.utf8)))
            session.waitForPendingOutput()
            controller.tick()
        }

        output("\u{1B}]52;c;a29kb3NpLWNsaXBib2FyZA==\u{07}")
        #expect(pasteboard.string(forType: .string) == "kodosi-clipboard")

        output("\u{1B}]52;c;?\u{07}")
        #expect(delegate.requests == 0)
        #expect(writes.values.isEmpty)

        coordinator.setFocus(true)
        output("\u{1B}]52;c;?\u{07}")
        await waitUntil { !writes.values.isEmpty }
        #expect(delegate.requests == 1)
        #expect(writes.values == [Data("\u{1B}]52;c;a29kb3NpLWNsaXBib2FyZA==\u{1B}\\".utf8)])
    }

    @Test
    func `host managed paste stays direct when mode 5522 is set`() throws {
        let view = NSView(frame: NSRect(x: 0, y: 0, width: 640, height: 480))
        view.wantsLayer = true
        let writes = LockedValues<Data>()
        let session = InMemoryTerminalSession(
            write: { writes.append($0) },
            resize: { _, _ in }
        )
        let controller = TerminalController()
        let bridge = TerminalCallbackBridge()
        let rawSurface = try #require(controller.createSurface(
            bridge: bridge,
            configuration: TerminalSurfaceOptions(session: session),
            platformSetup: { config in
                config.platform_tag = GHOSTTY_PLATFORM_MACOS
                config.platform = ghostty_platform_u(
                    macos: ghostty_platform_macos_s(
                        nsview: Unmanaged.passUnretained(view).toOpaque()
                    )
                )
                config.scale_factor = 1
            }
        ))
        session.setSurface(rawSurface)
        defer {
            session.clearSurface(ifMatches: rawSurface)
            ghostty_surface_free(rawSurface)
            controller.remove(bridge)
        }

        #expect(session.receive(Data("\u{1B}[?5522h".utf8)))
        session.waitForPendingOutput()

        let pasteboard = NSPasteboard.general
        let saved = SavedPasteboard()
        pasteboard.clearContents()
        #expect(pasteboard.setString("paste-event-policy", forType: .string))
        defer { saved.restore() }

        let surface = TerminalSurface(rawSurface)
        #expect(surface.performBindingAction("paste_from_clipboard"))
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        #expect(writes.values == [Data("paste-event-policy".utf8)])
    }

    @Test
    func `a dropped line break never presses Return outside a bracketed paste`() async {
        let writes = LockedValues<Data>()
        let session = InMemoryTerminalSession(write: { writes.append($0) }, resize: { _, _ in })
        let controller = TerminalController()
        let view = TerminalView(frame: NSRect(x: 0, y: 0, width: 640, height: 480))
        let window = NSWindow(contentRect: view.frame, styleMask: [.titled], backing: .buffered, defer: false)
        view.controller = controller
        view.configuration = TerminalSurfaceOptions(session: session)
        window.contentView = view
        defer {
            view.tearDownSurface()
            window.contentView = nil
        }

        #expect(!view.pasteDroppedText("Review tabs\nCheck prompts"))
        #expect(view.pasteDroppedText("Review tabs"))
        #expect(session.receive(Data("\u{1B}[?2004h".utf8)))
        session.waitForPendingOutput()
        controller.tick()
        #expect(view.pasteDroppedText("Review diff\nCheck prompts"))

        let expected = Data("Review tabs\u{1B}[200~Review diff\nCheck prompts\u{1B}[201~".utf8)
        await waitUntil { writes.values.reduce(Data(), +) == expected }
        #expect(writes.values.reduce(Data(), +) == expected)
    }

    @Test
    func `a program gets an empty answer when the user refuses the clipboard`() async throws {
        let delegate = ClipboardReadDelegate(allows: false)
        try await withHostManagedSurface(delegate: delegate, pasteboardText: "copied before") { session, writes in
            #expect(session.receive(Data("\u{1B}]52;c;?\u{1B}\\".utf8)))
            session.waitForPendingOutput()
            await waitUntil { !writes.values.isEmpty }

            #expect(delegate.requests == 1)
            #expect(writes.values == [Data("\u{1B}]52;c;\u{1B}\\".utf8)])
        }
    }

    @Test
    func `a surface that does not show gives up its focus until it shows again`() throws {
        let session = InMemoryTerminalSession(write: { _ in }, resize: { _, _ in })
        let coordinator = TerminalSurfaceCoordinator()
        let hostView = NSView(frame: NSRect(x: 0, y: 0, width: 640, height: 480))
        hostView.wantsLayer = true
        let window = NSWindow(
            contentRect: hostView.frame,
            styleMask: [.titled],
            backing: .buffered,
            defer: false
        )
        window.contentView = hostView
        var focus: [Bool] = []

        coordinator.isAttached = { hostView.window != nil }
        coordinator.scaleFactor = { 1 }
        coordinator.viewSize = { (hostView.bounds.width, hostView.bounds.height) }
        coordinator.platformSetup = { config in
            config.platform_tag = GHOSTTY_PLATFORM_MACOS
            config.platform = ghostty_platform_u(
                macos: ghostty_platform_macos_s(
                    nsview: Unmanaged.passUnretained(hostView).toOpaque()
                )
            )
        }
        coordinator.applyFocus = { _, focused in
            focus.append(focused)
        }
        coordinator.configuration = .init(session: session)
        coordinator.controller = TerminalController()
        defer {
            coordinator.freeSurface()
            window.contentView = nil
        }
        _ = try #require(coordinator.surface)

        coordinator.setFocus(true)
        coordinator.setDisplayVisible(false)
        coordinator.setFocus(true)
        coordinator.setDisplayVisible(true)
        coordinator.setWindowVisible(false)
        coordinator.setWindowVisible(true)
        #expect(focus == [false, true, false, false, true, false, true])
    }

    @Test
    func `zero size defers configuration rebuild until layout recovers`() {
        let firstSession = InMemoryTerminalSession(write: { _ in }, resize: { _, _ in })
        let replacementSession = InMemoryTerminalSession(write: { _ in }, resize: { _, _ in })
        let controller = TerminalController()
        let coordinator = TerminalSurfaceCoordinator()
        let hostView = NSView(frame: NSRect(x: 0, y: 0, width: 640, height: 480))
        hostView.wantsLayer = true
        let window = NSWindow(
            contentRect: hostView.frame,
            styleMask: [.titled],
            backing: .buffered,
            defer: false
        )
        window.contentView = hostView
        var viewSize = (width: 640.0, height: 480.0)

        coordinator.isAttached = { hostView.window != nil }
        coordinator.scaleFactor = { 1 }
        coordinator.viewSize = { viewSize }
        coordinator.platformSetup = { config in
            config.platform_tag = GHOSTTY_PLATFORM_MACOS
            config.platform = ghostty_platform_u(
                macos: ghostty_platform_macos_s(
                    nsview: Unmanaged.passUnretained(hostView).toOpaque()
                )
            )
        }
        coordinator.configuration = .init(session: firstSession)
        coordinator.controller = controller
        defer {
            coordinator.freeSurface()
            window.contentView = nil
        }

        let initialSurface = coordinator.surface
        let initialRawSurface = initialSurface?.rawValue
        #expect(initialRawSurface != nil)
        #expect(firstSession.currentSurface == initialRawSurface)

        viewSize = (0, 0)
        coordinator.configuration = .init(session: replacementSession)
        #expect(coordinator.surface === initialSurface)
        #expect(firstSession.currentSurface == initialRawSurface)
        #expect(replacementSession.currentSurface == nil)

        coordinator.fitToSize()
        #expect(coordinator.surface === initialSurface)

        viewSize = (640, 480)
        coordinator.fitToSize()
        #expect(coordinator.surface !== initialSurface)
        #expect(firstSession.currentSurface == nil)
        #expect(replacementSession.currentSurface == coordinator.surface?.rawValue)
    }

    @Test
    func `failed surface creation does not retain bridge`() {
        let controller = TerminalController()
        let bridge = TerminalCallbackBridge()
        let session = InMemoryTerminalSession(write: { _ in }, resize: { _, _ in })

        let surface = controller.createSurface(
            bridge: bridge,
            configuration: .init(session: session)
        ) { _ in }

        #expect(surface == nil)
        #expect(controller.retainedBridges.isEmpty)
    }

    @Test
    func `backend replacement detaches the session that owns the surface`() {
        let first = InMemoryTerminalSession(write: { _ in }, resize: { _, _ in })
        let second = InMemoryTerminalSession(write: { _ in }, resize: { _, _ in })
        let view = TerminalView(frame: NSRect(x: 0, y: 0, width: 640, height: 480))
        let window = NSWindow(contentRect: view.frame, styleMask: [.titled], backing: .buffered, defer: false)
        view.controller = TerminalController()
        view.configuration = .init(session: first)
        window.contentView = view
        #expect(first.currentSurface != nil)
        view.configuration = .init(session: second)
        #expect(first.currentSurface == nil)
        #expect(second.currentSurface != nil)
        view.tearDownSurface()
        #expect(second.currentSurface == nil)
    }

}

private func testLifecycleSurface(_ address: Int) -> ghostty_surface_t {
    UnsafeMutableRawPointer(bitPattern: address)!
}

@MainActor
private final class ClipboardReadDelegate: TerminalSurfaceClipboardReadDelegate {
    let allows: Bool
    private(set) var requests = 0

    init(allows: Bool) {
        self.allows = allows
    }

    func terminalDidRequestClipboardRead(_ answer: @escaping @MainActor (Bool) -> Void) {
        requests += 1
        answer(allows)
    }
}

@MainActor
private struct SavedPasteboard {
    private let items: [NSPasteboardItem]

    init() {
        items = (NSPasteboard.general.pasteboardItems ?? []).map { item in
            let copy = NSPasteboardItem()
            for type in item.types {
                if let data = item.data(forType: type) {
                    copy.setData(data, forType: type)
                }
            }
            return copy
        }
    }

    func restore() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.writeObjects(items)
    }
}

@MainActor
private func withHostManagedSurface(
    delegate: (any TerminalSurfaceViewDelegate)?,
    pasteboardText: String,
    _ body: (InMemoryTerminalSession, LockedValues<Data>) async -> Void
) async throws {
    let view = NSView(frame: NSRect(x: 0, y: 0, width: 640, height: 480))
    view.wantsLayer = true
    let writes = LockedValues<Data>()
    let session = InMemoryTerminalSession(
        write: { writes.append($0) },
        resize: { _, _ in }
    )
    let controller = TerminalController()
    let bridge = TerminalCallbackBridge(delegate: delegate)
    bridge.hasFocus = true
    let rawSurface = try #require(controller.createSurface(
        bridge: bridge,
        configuration: TerminalSurfaceOptions(session: session),
        platformSetup: { config in
            config.platform_tag = GHOSTTY_PLATFORM_MACOS
            config.platform = ghostty_platform_u(
                macos: ghostty_platform_macos_s(
                    nsview: Unmanaged.passUnretained(view).toOpaque()
                )
            )
            config.scale_factor = 1
        }
    ))
    session.setSurface(rawSurface)
    let pasteboard = NSPasteboard.general
    let saved = SavedPasteboard()
    pasteboard.clearContents()
    pasteboard.setString(pasteboardText, forType: .string)

    await body(session, writes)

    saved.restore()
    session.clearSurface(ifMatches: rawSurface)
    ghostty_surface_free(rawSurface)
    controller.remove(bridge)
}

@MainActor
private func waitUntil(_ condition: () -> Bool) async {
    let deadline = Date().addingTimeInterval(2)
    while !condition(), Date() < deadline {
        try? await Task.sleep(for: .milliseconds(10))
    }
}
