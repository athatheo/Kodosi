#if os(macOS)
import AppKit
import GhosttyKit

@MainActor
open class AppTerminalView: NSView {
    let core = TerminalSurfaceCoordinator()
    var inputHandler: TerminalKeyEventHandler?
    var lastPerformKeyEvent: TimeInterval?
    var pointer: NSCursor = .iBeam {
        didSet { window?.invalidateCursorRects(for: self) }
    }
    public var onFocusChange: ((Bool) -> Void)?

    public var takesDrops = false {
        didSet {
            guard takesDrops != oldValue else { return }
            if takesDrops {
                registerForDraggedTypes([.fileURL, .string])
            } else {
                unregisterDraggedTypes()
            }
        }
    }

    open weak var delegate: (any TerminalSurfaceViewDelegate)? {
        get { core.delegate }
        set { core.delegate = newValue }
    }

    open var controller: TerminalController? {
        get { core.controller }
        set { core.controller = newValue }
    }

    open var configuration: TerminalSurfaceOptions? {
        get { core.configuration }
        set { core.configuration = newValue }
    }

    open func setSurfaceVisible(_ visible: Bool) {
        guard visible != core.isDisplayVisible else { return }
        core.setDisplayVisible(visible)
        if visible { drawIfCovered() }
    }

    func drawIfCovered() {
        guard let session = configuration?.session, let raw = surface?.rawValue, session.shows(raw) else { return }
        guard core.isDisplayVisible, !core.isWindowVisible,
              let window, window.isVisible, !window.isMiniaturized, !NSApp.isHidden
        else {
            session.observeScreenChanges(nil)
            return
        }
        // The first write can be just a title or prompt mark. Ghostty skips
        // covered frames, so wait for visible text before waking it once.
        session.observeScreenChanges(core.onScreenChange)
        guard session.readViewportText()?.contains(where: { !$0.isWhitespace }) == true else { return }
        session.observeScreenChanges(nil)
        ghostty_surface_set_occlusion(raw, true)
        ghostty_surface_refresh(raw)
        ghostty_surface_draw(raw)
        ghostty_surface_set_occlusion(raw, false)
    }

    open func tearDownSurface() {
        core.freeSurface()
    }

    public var showsSession: Bool {
        configuration?.session.shows(surface?.rawValue) ?? false
    }

    var surface: TerminalSurface? {
        core.surface
    }

    override public init(frame: NSRect) {
        super.init(frame: frame)
        commonInit()
    }

    @available(*, unavailable)
    public required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    /// Ghostty gives the view its layer when it creates the surface.
    func commonInit() {
        wantsLayer = true

        inputHandler = TerminalKeyEventHandler(view: self)
        setupTrackingArea()
        core.bridge.onMouseShapeChange = { [weak self] shape in
            self?.pointer = Self.pointer(for: shape)
        }
        core.bridge.onMouseVisibilityChange = { visible in
            NSCursor.setHiddenUntilMouseMoves(!visible)
        }

        core.isAttached = { [weak self] in self?.window != nil }
        core.displayIDProvider = { [weak self] in
            self?.window?.screen.flatMap(Self.displayID(for:))
        }
        core.scaleFactor = { [weak self] in
            Double(
                self?.window?.backingScaleFactor
                    ?? NSScreen.main?.backingScaleFactor ?? 2.0
            )
        }
        core.viewSize = { [weak self] in
            guard let self else { return (0, 0) }
            return (bounds.width, bounds.height)
        }
        core.platformSetup = { [weak self] config in
            guard let self else { return }
            config.platform_tag = GHOSTTY_PLATFORM_MACOS
            config.platform = ghostty_platform_u(
                macos: ghostty_platform_macos_s(
                    nsview: Unmanaged.passUnretained(self).toOpaque()
                )
            )
        }
        core.onMetricsUpdate = { [weak self] in
            self?.updateLayerScale()
        }
        core.onScreenChange = { [weak self] in
            self?.drawIfCovered()
        }
    }

    static func displayID(for screen: NSScreen) -> UInt32? {
        displayID(in: screen.deviceDescription)
    }

    static func displayID(
        in deviceDescription: [NSDeviceDescriptionKey: Any]
    ) -> UInt32? {
        let key = NSDeviceDescriptionKey("NSScreenNumber")
        guard let number = deviceDescription[key] as? NSNumber else {
            return nil
        }
        let displayID = number.uint32Value
        return displayID == 0 ? nil : displayID
    }

    open func selectionContextMenu() -> NSMenu? {
        guard surface?.hasSelection() == true else { return nil }
        let menu = NSMenu()
        let copyItem = NSMenuItem(
            title: "Copy",
            action: #selector(copy(_:)),
            keyEquivalent: ""
        )
        copyItem.target = self
        menu.addItem(copyItem)
        return menu
    }

    @discardableResult
    open func copySelectedTextToPasteboard() -> Bool {
        guard surface?.hasSelection() == true else {
            return false
        }
        guard surface?.performBindingAction("copy_to_clipboard") == true else {
            return false
        }
        TerminalDebugLog.log(
            .input,
            "selection copied to clipboard"
        )
        return true
    }

    override open func draggingEntered(_ sender: any NSDraggingInfo) -> NSDragOperation {
        let pasteboard = sender.draggingPasteboard
        let takes = !TerminalPasteboardContent.files(from: pasteboard).isEmpty
            || TerminalPasteboardContent.droppedText(from: pasteboard) != nil
        return takesDrops && takes ? .copy : []
    }

    override open func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
        guard takesDrops else { return false }
        let pasteboard = sender.draggingPasteboard
        let files = TerminalPasteboardContent.files(from: pasteboard)
        if !files.isEmpty {
            guard let delegate = delegate as? any TerminalSurfacePasteDelegate else { return false }
            delegate.terminalDidPasteFiles(files)
            return true
        }
        guard let text = TerminalPasteboardContent.droppedText(from: pasteboard) else { return false }
        window?.makeFirstResponder(self)
        guard pasteDroppedText(text) else {
            NSSound.beep()
            return false
        }
        return true
    }

    deinit {
        NotificationCenter.default.removeObserver(self)
    }
}
#endif
