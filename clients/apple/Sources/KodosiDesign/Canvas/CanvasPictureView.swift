#if os(macOS)
    import AppKit
    import CoreGraphics
    import Foundation
    import ImageIO
    import SwiftUI
    import UniformTypeIdentifiers

    actor CanvasPicture {
        static let decoder = CanvasPicture()
        static let maxPixelSide = 4096
        private static let rasterTypes: Set<UTType> = [.png, .jpeg, .gif, .webP, .bmp]

        func decode(_ data: Data) -> CGImage? {
            guard !Task.isCancelled, !data.isEmpty,
                  let source = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary),
                  CGImageSourceGetCount(source) == 1,
                  let identifier = CGImageSourceGetType(source) as String?,
                  let type = UTType(identifier), Self.rasterTypes.contains(type),
                  let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
                  let width = properties[kCGImagePropertyPixelWidth] as? Int,
                  let height = properties[kCGImagePropertyPixelHeight] as? Int,
                  width > 0, height > 0, width <= 64 * 1024 * 1024 / height
            else { return nil }
            let side = min(max(width, height), Self.maxPixelSide)
            return CGImageSourceCreateThumbnailAtIndex(source, 0, [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceThumbnailMaxPixelSize: side,
                kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceShouldCacheImmediately: true,
            ] as CFDictionary)
        }

        @concurrent
        static func pasteboardItems(data: Data, image: CGImage) async -> [(type: String, data: Data)] {
            var items: [(type: String, data: Data)] = []
            if let source = CGImageSourceCreateWithData(data as CFData, nil), let type = CGImageSourceGetType(source) as String? {
                items.append((type, data))
                if type == UTType.png.identifier {
                    return items
                }
            }
            let png = NSMutableData()
            if let destination = CGImageDestinationCreateWithData(png, UTType.png.identifier as CFString, 1, nil) {
                CGImageDestinationAddImage(destination, image, nil)
                if CGImageDestinationFinalize(destination) {
                    items.append((UTType.png.identifier, png as Data))
                }
            }
            return items
        }
    }

    struct CanvasPictureView: NSViewRepresentable {
        @Environment(\.theme) private var theme
        let image: CGImage
        let data: Data
        let name: String

        func makeNSView(context _: Context) -> CanvasPictureScrollView {
            let view = CanvasPictureScrollView()
            view.reduceMotion = theme.motion.reduced
            view.update(image: image, data: data, name: name)
            return view
        }

        func updateNSView(_ view: CanvasPictureScrollView, context _: Context) {
            view.reduceMotion = theme.motion.reduced
            view.update(image: image, data: data, name: name)
        }

        static func dismantleNSView(_ view: CanvasPictureScrollView, coordinator _: ()) {
            view.releaseContent()
        }
    }

    @MainActor
    final class CanvasPictureScrollView: NSScrollView, NSUserInterfaceValidations {
        private static let minZoom: CGFloat = 1
        private static let maxZoom: CGFloat = 8
        private static let doubleZoom: CGFloat = 2.5
        private static let keyZoomStep: CGFloat = 1.25
        private static let keyPanStep: CGFloat = 48

        private let pictureView = CanvasPictureDocumentView()
        private var currentImage: CGImage?
        private var rawData = Data()
        var reduceMotion = false
        private var dragStartWindowPoint: NSPoint?
        private var dragStartClipOrigin: NSPoint?
        private var copyTask: Task<Void, Never>?

        override init(frame frameRect: NSRect) {
            super.init(frame: frameRect)
            drawsBackground = false
            borderType = .noBorder
            hasVerticalScroller = true
            hasHorizontalScroller = true
            autohidesScrollers = true
            scrollerStyle = .overlay
            allowsMagnification = true
            minMagnification = Self.minZoom
            maxMagnification = Self.maxZoom
            documentView = pictureView
        }

        @available(*, unavailable)
        required init?(coder _: NSCoder) {
            fatalError("init(coder:) is not available")
        }

        override var acceptsFirstResponder: Bool {
            true
        }

        func update(image: CGImage, data: Data, name: String) {
            let imageChanged = currentImage !== image
            currentImage = image
            rawData = data
            if imageChanged {
                copyTask?.cancel()
                pictureView.setImage(image, name: name)
            } else {
                pictureView.setName(name)
            }
            scheduleFitToViewport()
        }

        func releaseContent() {
            copyTask?.cancel()
            copyTask = nil
            currentImage = nil
            rawData = Data()
            pictureView.clearImage()
        }

        private var pendingFit = false

        override func layout() {
            super.layout()
            scheduleFitToViewport()
        }

        private func scheduleFitToViewport() {
            guard !pendingFit else { return }
            let viewport = bounds.size
            guard viewport.width > 0, viewport.height > 0,
                  abs(pictureView.frame.width - viewport.width) > 0.5
                  || abs(pictureView.frame.height - viewport.height) > 0.5
            else { return }
            pendingFit = true
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                pendingFit = false
                fitDocumentToViewportIfNeeded()
            }
        }

        override func viewDidChangeBackingProperties() {
            super.viewDidChangeBackingProperties()
            pictureView.setScale(window?.backingScaleFactor ?? 2)
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            pictureView.setScale(window?.backingScaleFactor ?? 2)
        }

        private func fitDocumentToViewportIfNeeded() {
            let viewport = bounds.size
            guard viewport.width > 0, viewport.height > 0 else { return }
            if abs(pictureView.frame.width - viewport.width) > 0.5 || abs(pictureView.frame.height - viewport.height) > 0.5 {
                pictureView.frame = NSRect(origin: .zero, size: viewport)
                if magnification <= Self.minZoom + 0.001 {
                    contentView.scroll(to: .zero)
                } else {
                    let constrained = contentView.constrainBoundsRect(contentView.bounds)
                    contentView.scroll(to: constrained.origin)
                }
                reflectScrolledClipView(contentView)
            }
        }

        func setZoom(_ target: CGFloat, centeredAt documentPoint: NSPoint? = nil, animated: Bool = false) {
            let clamped = min(max(target, Self.minZoom), Self.maxZoom)
            let center = documentPoint ?? NSPoint(x: documentVisibleRect.midX, y: documentVisibleRect.midY)
            if animated, !reduceMotion {
                animator().setMagnification(clamped, centeredAt: center)
            } else {
                setMagnification(clamped, centeredAt: center)
            }
            if clamped <= Self.minZoom + 0.001 {
                contentView.scroll(to: .zero)
                reflectScrolledClipView(contentView)
            }
            window?.invalidateCursorRects(for: self)
        }

        override func resetCursorRects() {
            if magnification > Self.minZoom + 0.01 {
                addCursorRect(bounds, cursor: dragStartWindowPoint != nil ? .closedHand : .openHand)
            } else {
                super.resetCursorRects()
            }
        }

        override func mouseDown(with event: NSEvent) {
            window?.makeFirstResponder(pictureView)
            if event.clickCount == 2 {
                let point = pictureView.convert(event.locationInWindow, from: nil)
                let next = magnification > Self.minZoom + 0.01 ? Self.minZoom : Self.doubleZoom
                setZoom(next, centeredAt: point, animated: true)
                return
            }
            if magnification > Self.minZoom + 0.01 {
                dragStartWindowPoint = event.locationInWindow
                dragStartClipOrigin = contentView.bounds.origin
                window?.invalidateCursorRects(for: self)
            }
        }

        override func mouseDragged(with event: NSEvent) {
            guard let startWindow = dragStartWindowPoint,
                  let startOrigin = dragStartClipOrigin,
                  magnification > Self.minZoom + 0.01
            else {
                super.mouseDragged(with: event)
                return
            }
            let scale = max(magnification, 1)
            let dx = (event.locationInWindow.x - startWindow.x) / scale
            let dy = (event.locationInWindow.y - startWindow.y) / scale
            let proposed = NSRect(
                origin: NSPoint(x: startOrigin.x - dx, y: startOrigin.y - dy),
                size: contentView.bounds.size,
            )
            let constrained = contentView.constrainBoundsRect(proposed)
            contentView.scroll(to: constrained.origin)
            reflectScrolledClipView(contentView)
        }

        override func mouseUp(with event: NSEvent) {
            if dragStartWindowPoint != nil {
                dragStartWindowPoint = nil
                dragStartClipOrigin = nil
                window?.invalidateCursorRects(for: self)
                return
            }
            super.mouseUp(with: event)
        }

        override func smartMagnify(with event: NSEvent) {
            let point = pictureView.convert(event.locationInWindow, from: nil)
            let next = magnification > Self.minZoom + 0.01 ? Self.minZoom : Self.doubleZoom
            setZoom(next, centeredAt: point, animated: true)
        }

        override func magnify(with event: NSEvent) {
            super.magnify(with: event)
            window?.invalidateCursorRects(for: self)
        }

        override func scrollWheel(with event: NSEvent) {
            if !event.modifierFlags.isDisjoint(with: [.command, .option]) {
                let lines: CGFloat = event.hasPreciseScrollingDeltas ? 1 : 10
                let factor = exp(event.scrollingDeltaY * lines * 0.01)
                let point = pictureView.convert(event.locationInWindow, from: nil)
                setZoom(magnification * factor, centeredAt: point, animated: false)
                return
            }
            super.scrollWheel(with: event)
        }

        override func performKeyEquivalent(with event: NSEvent) -> Bool {
            guard window?.firstResponder === self || window?.firstResponder === pictureView else {
                return super.performKeyEquivalent(with: event)
            }
            if handleCommandKey(event) {
                return true
            }
            return super.performKeyEquivalent(with: event)
        }

        override func keyDown(with event: NSEvent) {
            if handleCommandKey(event) {
                return
            }
            let modifiers = event.modifierFlags.intersection([.command, .control, .option, .shift])
            if modifiers.isEmpty, magnification > Self.minZoom + 0.01 {
                let step = Self.keyPanStep / max(magnification, 1)
                var origin = contentView.bounds.origin
                switch event.keyCode {
                case 123: origin.x -= step
                case 124: origin.x += step
                case 125: origin.y -= step
                case 126: origin.y += step
                default:
                    super.keyDown(with: event)
                    return
                }
                let constrained = contentView.constrainBoundsRect(NSRect(origin: origin, size: contentView.bounds.size))
                contentView.scroll(to: constrained.origin)
                reflectScrolledClipView(contentView)
                return
            }
            super.keyDown(with: event)
        }

        private func handleCommandKey(_ event: NSEvent) -> Bool {
            let modifiers = event.modifierFlags.intersection([.command, .control, .option, .shift])
            let key = event.charactersIgnoringModifiers?.lowercased() ?? ""
            guard modifiers == .command || modifiers == [.command, .shift] else { return false }
            switch key {
            case "+", "=":
                setZoom(magnification * Self.keyZoomStep, animated: true)
                return true
            case "-":
                setZoom(magnification / Self.keyZoomStep, animated: true)
                return true
            case "0":
                setZoom(Self.minZoom, animated: true)
                return true
            case "c" where modifiers == .command:
                copyImage()
                return true
            default:
                return false
            }
        }

        func validateUserInterfaceItem(_ item: any NSValidatedUserInterfaceItem) -> Bool {
            if item.action == #selector(copy(_:)) {
                return currentImage != nil
            }
            return true
        }

        @objc func copy(_: Any?) {
            copyImage()
        }

        func copyImage() {
            guard let image = currentImage else { return }
            let data = rawData
            copyTask?.cancel()
            copyTask = Task {
                let items = await CanvasPicture.pasteboardItems(data: data, image: image)
                guard !Task.isCancelled, !items.isEmpty else { return }
                let pasteboardItem = NSPasteboardItem()
                for (type, payload) in items {
                    pasteboardItem.setData(payload, forType: NSPasteboard.PasteboardType(type))
                }
                NSPasteboard.general.clearContents()
                NSPasteboard.general.writeObjects([pasteboardItem])
            }
        }

        override func menu(for _: NSEvent) -> NSMenu? {
            let menu = NSMenu()
            menu.autoenablesItems = false
            let item = NSMenuItem(title: String(localized: "Copy", bundle: .module), action: #selector(copy(_:)), keyEquivalent: "")
            item.image = NSImage(symbolName: KodosiIcon.copy.name, bundle: .module, variableValue: 1)
            item.target = self
            item.isEnabled = currentImage != nil
            menu.addItem(item)
            return menu
        }
    }

    @MainActor
    private final class CanvasPictureDocumentView: NSView {
        private let imageLayer = CALayer()

        override var acceptsFirstResponder: Bool {
            true
        }

        override init(frame frameRect: NSRect) {
            super.init(frame: frameRect)
            wantsLayer = true
            imageLayer.contentsGravity = .resizeAspect
            imageLayer.minificationFilter = .trilinear
            imageLayer.magnificationFilter = .linear
            layer?.addSublayer(imageLayer)
            setAccessibilityElement(true)
            setAccessibilityRole(.image)
            setAccessibilityIdentifier("canvas.picture")
        }

        @available(*, unavailable)
        required init?(coder _: NSCoder) {
            fatalError("init(coder:) is not available")
        }

        func setImage(_ image: CGImage, name: String) {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            imageLayer.contents = image
            CATransaction.commit()
            setName(name)
        }

        func setName(_ name: String) {
            setAccessibilityLabel(name)
        }

        func clearImage() {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            imageLayer.contents = nil
            CATransaction.commit()
        }

        func setScale(_ scale: CGFloat) {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            imageLayer.contentsScale = max(scale, 1)
            CATransaction.commit()
        }

        override func layout() {
            super.layout()
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            imageLayer.frame = bounds
            CATransaction.commit()
        }

        override func menu(for event: NSEvent) -> NSMenu? {
            enclosingScrollView?.menu(for: event)
        }
    }
#endif
