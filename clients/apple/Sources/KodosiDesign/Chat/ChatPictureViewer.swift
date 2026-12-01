import KodosiBridge
import SwiftUI
#if os(macOS)
    import AppKit
    import UniformTypeIdentifiers
#endif

/// Where the viewer's picture is among the chat's pictures.
private struct ViewerSpot: Equatable {
    var index: Int
    var count: Int
}

/// How far a picture is zoomed, and where it moved to while zoomed.
private struct PictureZoom: Equatable {
    var scale: CGFloat = 1
    var offset: CGSize = .zero

    var zoomed: Bool {
        scale > 1.01
    }
}

/// The pictures of a chat large, over the window on a Mac and over the whole screen on an iPhone or
/// iPad, from the one that a person opened through all of the chat's pictures. A pinch, a double
/// click or a scroll with Command zooms a picture, and a drag or a scroll moves a zoomed one. Each
/// picture shows its small copy until the whole picture comes.
struct ChatPictureViewer: View {
    @Environment(\.theme) private var theme
    @Environment(\.displayScale) private var scale
    let chat: SessionChat
    let close: () -> Void
    @State private var current: String
    /// The picture that the viewer shows, which it keeps while the chat no longer lists it.
    @State private var held: ViewerPicture?
    /// Where that picture is among the chat's pictures.
    @State private var spot: ViewerSpot
    @State private var shown = false
    @State private var leaving = false
    @State private var frame = CGRect.zero
    @State private var zoom = PictureZoom()
    /// The zoom when a pinch started, and where a zoomed picture would be without the drag that
    /// moves it, so that a drag that goes on after a pinch takes up from there.
    @State private var pinch: PictureZoom?
    @State private var pan: CGSize?
    @State private var small: [String: CGImage] = [:]
    @State private var whole: [String: CGImage] = [:]
    @State private var lost: Set<String> = []
    /// A swipe between pictures, and one down that closes the viewer.
    @State private var slide: CGFloat = 0
    @State private var fall = CGSize.zero
    @State private var swiping: Axis?
    #if os(iOS)
        @State private var files: [String: URL] = [:]
    #else
        @State private var copied = false
        @State private var input: Any?
    #endif

    private static let space = "chat.picture.viewer"
    private static let gap: CGFloat = 32
    private static let mostZoom: CGFloat = 4
    private static let doubleZoom: CGFloat = 2.5
    /// A picture shows at most this many times its own size before a person zooms it.
    private static let mostStretch: CGFloat = 2
    /// The room that a caption takes under the picture.
    private static let captionRoom: CGFloat = 76
    /// How far a swipe down goes, with its speed, to close the viewer.
    private static let fallsAway: CGFloat = 180
    #if os(iOS)
        private static let key: CGFloat = 36
    #else
        private static let key: CGFloat = 30
    #endif

    init(chat: SessionChat, start: String, close: @escaping () -> Void) {
        self.chat = chat
        self.close = close
        let pictures = chat.viewerPictures
        let index = pictures.firstIndex { $0.id == start }
        _current = State(initialValue: start)
        _held = State(initialValue: index.map { pictures[$0] })
        _spot = State(initialValue: ViewerSpot(index: index ?? 0, count: index == nil ? 0 : pictures.count))
    }

    var body: some View {
        let listed = chat.viewerPictures
        let found = listed.firstIndex { $0.id == current }
        let pictures = found == nil ? held.map { [$0] } ?? [] : listed
        let index = found ?? 0
        ZStack {
            backdrop
            if pictures.indices.contains(index) {
                pages(pictures, index: index)
            }
            chrome(pictures, index: index)
                .opacity(shown && fall == .zero ? 1 : 0)
                .animation(theme.motion.fade, value: fall == .zero)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .coordinateSpace(.named(Self.space))
        .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { frame = $0 }
        .simultaneousGesture(pinching)
        .simultaneousGesture(dragging)
        .onChange(of: found.map { listed[$0] }) { _, picture in
            if let picture {
                held = picture
            }
        }
        .onChange(of: ViewerSpot(index: index, count: pictures.count)) { _, now in spot = now }
        .task(id: current) { await load(around: current) }
        .onAppear {
            withAnimation(theme.motion.spring) { shown = true }
            #if os(macOS)
                listen()
            #endif
        }
        #if os(macOS)
        .onDisappear(perform: stopListening)
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(2))
            copied = false
        }
        #endif
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
        .accessibilityAction(.escape) { dismiss() }
        .accessibilityIdentifier("chat.picture.viewer")
    }

    /// How far a swipe down has taken the picture towards closing the viewer.
    private var falling: CGFloat {
        min(1, max(0, fall.height) / max(frame.height * 0.5, 1))
    }

    private var backdrop: some View {
        Rectangle()
            .fill(backdropFill)
            .opacity(shown ? 1 - falling : 0)
            .ignoresSafeArea()
            .contentShape(Rectangle())
        #if os(macOS)
            .onTapGesture { dismiss() }
        #endif
            .accessibilityHidden(true)
    }

    /// The viewer dims the window behind it on a Mac, as a sheet does, and covers the screen with
    /// the app's ground on an iPhone or iPad.
    private var backdropFill: Color {
        #if os(iOS)
            theme.colors.ground
        #else
            theme.dim
        #endif
    }

    // MARK: - Pictures

    private func pages(_ pictures: [ViewerPicture], index: Int) -> some View {
        let near = Array(pictures.enumerated())[max(0, index - 1) ... min(pictures.count - 1, index + 1)]
        let pitch = frame.width + Self.gap
        return ZStack {
            ForEach(near, id: \.element.id) { offset, picture in
                page(picture, current: offset == index, place: offset + 1, of: pictures.count)
                    .offset(x: CGFloat(offset - index) * pitch + slide)
            }
        }
        .offset(fall)
        .scaleEffect(shown ? 1 - falling * 0.2 : 0.96)
        .opacity(shown ? 1 : 0)
    }

    private func page(_ entry: ViewerPicture, current: Bool, place: Int, of count: Int) -> some View {
        let room = room(for: entry)
        let fitted = fitted(entry)
        let zoom = current ? zoom : PictureZoom()
        let shape = RoundedRectangle(cornerRadius: Radius.md, style: .continuous)
        return ZStack {
            if let image = whole[entry.id] {
                Image(decorative: image, scale: 1).resizable().interpolation(.high).transition(.opacity)
            } else if let image = small[entry.id] ?? chat.keptPicture(entry.picture, small: true) {
                Image(decorative: image, scale: 1).resizable().interpolation(.high).transition(.opacity)
            } else if lost.contains(entry.id) {
                ChatPictureSign(side: min(fitted.width, fitted.height))
            }
        }
        .frame(width: fitted.width * zoom.scale, height: fitted.height * zoom.scale)
        .clipShape(shape)
        .background { RaisedBackground(shape: shape, fill: theme.colors.surface, elevation: .floating) }
        .contentShape(shape)
        .onTapGesture(count: 2, coordinateSpace: .named(Self.space)) { point in
            withAnimation(theme.motion.spring) { toggleZoom(at: point) }
        }
        #if os(macOS)
        .pointerStyle(zoom.zoomed ? (pan == nil ? .grabIdle : .grabActive) : nil)
        #endif
        .offset(zoom.offset)
        .position(x: room.midX, y: room.midY)
        .accessibilityElement()
        .accessibilityLabel(entry.caption.isEmpty ? Text("Picture", bundle: .module) : Text(verbatim: entry.caption))
        .accessibilityValue(Text("\(place) of \(count)", bundle: .module))
        .accessibilityAddTraits(.isImage)
        .accessibilityAdjustableAction { direction in
            switch direction {
            case .increment: go(1)
            case .decrement: go(-1)
            @unknown default: break
            }
        }
        .accessibilityHidden(!current)
    }

    /// The part of the viewer where a picture fits while it is not zoomed, between the keys.
    private func room(for entry: ViewerPicture) -> CGRect {
        let several = spot.count > 1
        #if os(iOS)
            var insets = EdgeInsets(top: 56, leading: 8, bottom: several ? 68 : 16, trailing: 8)
        #else
            var insets = EdgeInsets(top: 60, leading: several ? 76 : 28, bottom: 28, trailing: several ? 76 : 28)
        #endif
        if !entry.caption.isEmpty {
            insets.bottom += Self.captionRoom
        }
        return CGRect(x: insets.leading, y: insets.top, width: max(frame.width - insets.leading - insets.trailing, 1),
                      height: max(frame.height - insets.top - insets.bottom, 1))
    }

    /// The picture's size unzoomed: whole within its room, at most a few times its own size, and a
    /// square while neither the chat nor a copy of it says its shape.
    private func fitted(_ entry: ViewerPicture) -> CGSize {
        let box = room(for: entry).size
        let picture = entry.picture
        let known = picture.width > 0 && picture.height > 0
        let shape = known ? CGSize(width: picture.width, height: picture.height)
            : (whole[entry.id] ?? small[entry.id]).map { CGSize(width: $0.width, height: $0.height) }
        guard let shape, shape.width > 0, shape.height > 0 else {
            let side = min(box.width, box.height) / 2
            return CGSize(width: side, height: side)
        }
        let fit = min(box.width / shape.width, box.height / shape.height, known ? Self.mostStretch / scale : .infinity)
        return CGSize(width: shape.width * fit, height: shape.height * fit)
    }

    private func load(around name: String) async {
        let pictures = chat.viewerPictures
        guard let index = pictures.firstIndex(where: { $0.id == name }) else { return }
        let near = pictures[max(0, index - 1) ... min(pictures.count - 1, index + 1)]
        let kept = Set(near.map(\.id))
        small = small.filter { kept.contains($0.key) }
        whole = whole.filter { kept.contains($0.key) }
        #if os(iOS)
            files = files.filter { kept.contains($0.key) }
        #endif
        await load(pictures[index], whole: true)
        for entry in near where entry.id != name {
            await load(entry, whole: false)
        }
    }

    private func load(_ entry: ViewerPicture, whole wanted: Bool) async {
        if small[entry.id] == nil, let image = await chat.picture(entry.picture, small: true) {
            small[entry.id] = image
        }
        guard wanted, whole[entry.id] == nil, !Task.isCancelled else { return }
        if let image = await chat.picture(entry.picture, small: false) {
            withAnimation(theme.motion.fade) { whole[entry.id] = image }
            #if os(iOS)
                files[entry.id] = try? await chat.pictureFile(entry.picture)
            #endif
        } else if small[entry.id] == nil, !Task.isCancelled {
            lost.insert(entry.id)
        }
    }

    // MARK: - Keys

    private func chrome(_ pictures: [ViewerPicture], index: Int) -> some View {
        let several = pictures.count > 1
        let caption = pictures.indices.contains(index) ? pictures[index].caption : ""
        return VStack(spacing: 12) {
            HStack(spacing: 8) {
                #if os(iOS)
                    keys { closeKey }
                    Spacer(minLength: 0)
                    keys { shareKey }
                #else
                    Spacer(minLength: 0)
                    keys {
                        copyKey
                        saveKey
                    }
                    keys { closeKey }
                #endif
            }
            .padding(.horizontal, 14).padding(.top, 12)
            Spacer(minLength: 0)
            if !caption.isEmpty {
                Text(verbatim: caption).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    .lineLimit(3).multilineTextAlignment(.center)
                    .padding(.horizontal, 12).padding(.vertical, 8)
                    .raised(Radius.md, fill: theme.colors.raised, elevation: .lifted)
                    .frame(maxWidth: 560)
                    .padding(.horizontal, 24)
                    .accessibilityHidden(true)
            }
            #if os(iOS)
                if several {
                    keys {
                        stepKey(-1, in: pictures, at: index)
                        stepKey(1, in: pictures, at: index)
                    }
                }
            #endif
        }
        .padding(.bottom, 12)
        #if os(macOS)
            .overlay {
                if several {
                    HStack {
                        keys { stepKey(-1, in: pictures, at: index) }
                        Spacer(minLength: 0)
                        keys { stepKey(1, in: pictures, at: index) }
                    }
                    .padding(.horizontal, 16)
                }
            }
        #endif
    }

    private func keys(@ContentBuilder _ content: () -> some View) -> some View {
        HStack(spacing: 2) { content() }
            .padding(3)
            .raisedCapsule(fill: theme.colors.raised, elevation: .lifted)
    }

    private var closeKey: some View {
        IconButton(title: "Close", bundle: .module, symbol: .close, identifier: "chat.picture.viewer.close", size: Self.key) {
            dismiss()
        }
        #if os(iOS)
        .keyboardShortcut(.cancelAction)
        #endif
    }

    private func stepKey(_ step: Int, in pictures: [ViewerPicture], at index: Int) -> some View {
        IconButton(
            title: step < 0 ? "Previous picture" : "Next picture", bundle: .module, symbol: step < 0 ? .chevronLeft : .chevronRight,
            identifier: step < 0 ? "chat.picture.viewer.previous" : "chat.picture.viewer.next", size: Self.key,
        ) {
            go(step)
        }
        .disabled(!pictures.indices.contains(index + step))
        #if os(iOS)
            .keyboardShortcut(step < 0 ? .leftArrow : .rightArrow, modifiers: [])
        #endif
    }

    #if os(iOS)
        @ContentBuilder
        private var shareKey: some View {
            if let file = files[current], let image = whole[current] {
                ShareLink(item: file, preview: SharePreview(Text("Picture", bundle: .module), image: Image(decorative: image, scale: 1))) {
                    IconButtonFace(symbol: .share, size: Self.key)
                }
                .buttonStyle(PressScaleStyle())
                .accessibilityLabel(Text("Share", bundle: .module))
                .accessibilityIdentifier("chat.picture.viewer.share")
            } else {
                IconButton(title: "Share", bundle: .module, symbol: .share, identifier: "chat.picture.viewer.share", size: Self.key) {}
                    .disabled(true)
            }
        }
    #else
        private var copyKey: some View {
            IconButton(
                title: copied ? "Copied" : "Copy picture", bundle: .module, symbol: copied ? .check : .copy,
                identifier: "chat.picture.viewer.copy", size: Self.key, active: copied,
            ) {
                copy()
            }
            .disabled(whole[current] == nil)
        }

        private var saveKey: some View {
            IconButton(title: "Save picture…", bundle: .module, symbol: .save, identifier: "chat.picture.viewer.save", size: Self.key) {
                save()
            }
            .disabled(whole[current] == nil)
        }
    #endif

    // MARK: - Moves

    private func go(_ step: Int) {
        let pictures = chat.viewerPictures
        guard let index = pictures.firstIndex(where: { $0.id == current }), step != 0, pictures.indices.contains(index + step) else {
            withAnimation(theme.motion.spring) { slide = 0 }
            return
        }
        pan = nil
        withAnimation(theme.motion.spring) {
            current = pictures[index + step].id
            slide = 0
            zoom = PictureZoom()
        }
    }

    private func dismiss() {
        guard !leaving else { return }
        leaving = true
        guard let fade = theme.motion.fade else {
            close()
            return
        }
        withAnimation(fade) {
            shown = false
            if fall != .zero {
                fall.height = frame.height
            }
        } completion: {
            close()
        }
    }

    private var pinching: some Gesture {
        MagnifyGesture(minimumScaleDelta: 0.01)
            .onChanged { value in
                guard let entry = held else { return }
                if pinch == nil {
                    pinch = zoom
                    pan = nil
                    withAnimation(theme.motion.spring) {
                        slide = 0
                        fall = .zero
                    }
                }
                let start = pinch ?? zoom
                let room = room(for: entry)
                let scale = Self.resisted(start.scale * value.magnification)
                let anchor = CGSize(width: value.startLocation.x - room.midX, height: value.startLocation.y - room.midY)
                let ratio = scale / start.scale
                zoom = PictureZoom(scale: scale, offset: CGSize(width: anchor.width - (anchor.width - start.offset.width) * ratio,
                                                                height: anchor.height - (anchor.height - start.offset.height) * ratio))
            }
            .onEnded { _ in
                pinch = nil
                withAnimation(theme.motion.spring) { settle() }
            }
    }

    private var dragging: some Gesture {
        DragGesture(minimumDistance: 6, coordinateSpace: .named(Self.space))
            .onChanged { value in
                guard pinch == nil else { return }
                if zoom.zoomed || pan != nil {
                    move(by: value.translation)
                } else {
                    #if os(iOS)
                        swipe(value.translation)
                    #endif
                }
            }
            .onEnded { value in
                defer { swiping = nil }
                if let base = pan {
                    pan = nil
                    withAnimation(theme.motion.spring) { moveEnded(from: base, by: value.predictedEndTranslation) }
                    return
                }
                guard pinch == nil else { return }
                switch swiping {
                case .horizontal:
                    let reach = value.predictedEndTranslation.width
                    go(reach < -frame.width / 3 ? 1 : reach > frame.width / 3 ? -1 : 0)
                case .vertical:
                    if value.translation.height > 0, value.predictedEndTranslation.height > Self.fallsAway {
                        dismiss()
                    } else {
                        withAnimation(theme.motion.spring) { fall = .zero }
                    }
                case nil:
                    break
                }
            }
    }

    #if os(iOS)
        /// A swipe across goes to the picture beside, and resists at the first and the last one; a
        /// swipe down takes the picture with it, and resists upwards.
        private func swipe(_ translation: CGSize) {
            if swiping == nil {
                swiping = abs(translation.width) > abs(translation.height) ? .horizontal : .vertical
            }
            if swiping == .horizontal {
                let past = translation.width > 0 ? spot.index == 0 : spot.index == spot.count - 1
                slide = past ? Self.rubber(translation.width, 0, frame.width) : translation.width
            } else {
                fall = CGSize(width: translation.width,
                              height: translation.height > 0 ? translation.height : Self.rubber(translation.height, 0, frame.height))
            }
        }
    #endif

    private func move(by translation: CGSize) {
        guard let entry = held else { return }
        let base = pan ?? CGSize(width: zoom.offset.width - translation.width, height: zoom.offset.height - translation.height)
        pan = base
        let room = room(for: entry)
        let reach = reach(of: entry, at: zoom.scale)
        zoom.offset = CGSize(width: Self.rubber(base.width + translation.width, reach.width, room.width),
                             height: Self.rubber(base.height + translation.height, reach.height, room.height))
    }

    private func moveEnded(from base: CGSize, by translation: CGSize) {
        guard let entry = held else { return }
        let reach = reach(of: entry, at: zoom.scale)
        zoom.offset = CGSize(width: Self.clamp(base.width + translation.width, reach.width),
                             height: Self.clamp(base.height + translation.height, reach.height))
    }

    /// Zooms in to `point`, or back to the whole picture.
    private func toggleZoom(at point: CGPoint) {
        if zoom.zoomed {
            zoom = PictureZoom()
        } else {
            zoom(to: Self.doubleZoom, at: point)
        }
    }

    private func zoom(to scale: CGFloat, at point: CGPoint) {
        guard let entry = held else { return }
        let room = room(for: entry)
        let scale = min(max(scale, 1), Self.mostZoom)
        let anchor = CGSize(width: point.x - room.midX, height: point.y - room.midY)
        let ratio = scale / zoom.scale
        let reach = reach(of: entry, at: scale)
        zoom = PictureZoom(scale: scale, offset: CGSize(
            width: Self.clamp(anchor.width - (anchor.width - zoom.offset.width) * ratio, reach.width),
            height: Self.clamp(anchor.height - (anchor.height - zoom.offset.height) * ratio, reach.height),
        ))
    }

    /// Brings a zoom that a pinch took too far back within its limits.
    private func settle() {
        guard let entry = held, zoom.zoomed else {
            zoom = PictureZoom()
            return
        }
        let scale = min(zoom.scale, Self.mostZoom)
        let reach = reach(of: entry, at: scale)
        zoom = PictureZoom(scale: scale, offset: CGSize(width: Self.clamp(zoom.offset.width, reach.width),
                                                        height: Self.clamp(zoom.offset.height, reach.height)))
    }

    /// How far a picture zoomed to `scale` moves each way, so that its edges stop at its room's.
    private func reach(of entry: ViewerPicture, at scale: CGFloat) -> CGSize {
        let room = room(for: entry)
        let fitted = fitted(entry)
        return CGSize(width: max(0, (fitted.width * scale - room.width) / 2), height: max(0, (fitted.height * scale - room.height) / 2))
    }

    private static func clamp(_ value: CGFloat, _ limit: CGFloat) -> CGFloat {
        min(max(value, -limit), limit)
    }

    /// `value` past `limit` on either side follows less the further it goes, within `dimension`.
    private static func rubber(_ value: CGFloat, _ limit: CGFloat, _ dimension: CGFloat) -> CGFloat {
        let over = abs(value) - limit
        guard over > 0 else { return value }
        let eased = over * dimension * 0.55 / (dimension + 0.55 * over)
        return (limit + eased) * (value < 0 ? -1 : 1)
    }

    /// A pinch past the whole picture or past the most zoom follows less.
    private static func resisted(_ scale: CGFloat) -> CGFloat {
        if scale < 1 {
            return 1 - (1 - scale) * 0.4
        }
        if scale > mostZoom {
            return mostZoom + (scale - mostZoom) * 0.3
        }
        return scale
    }
}

#if os(macOS)
    extension ChatPictureViewer {
        /// Escape closes the viewer, the arrow keys go through the pictures and ⌘C copies one. A scroll
        /// moves a zoomed picture, a scroll with Command or Option zooms, and a double tap with two
        /// fingers zooms in or back. The viewer gives way to a sheet, a popover or a field that has the
        /// keyboard, such as the one of Go to.
        private func listen() {
            guard input == nil, let home = NSApp.keyWindow else { return }
            if home.firstResponder is NSText {
                home.makeFirstResponder(nil)
            }
            input = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .scrollWheel, .smartMagnify]) { [weak home] event in
                guard !leaving, event.window === home, !event.goesToSheetOrAlert, !KodosiPopoverState.shown,
                      !(event.window?.firstResponder is NSText)
                else { return event }
                return hear(event) ? nil : event
            }
        }

        private func stopListening() {
            if let input {
                NSEvent.removeMonitor(input)
            }
            input = nil
        }

        /// The key of C on a US keyboard, where macOS takes ⌘C from a layout that writes no Latin letters.
        private static let keyOfC: UInt16 = 8

        private func hear(_ event: NSEvent) -> Bool {
            switch event.type {
            case .keyDown:
                let modifiers = event.modifierFlags.intersection([.command, .control, .option, .shift])
                let key = event.charactersIgnoringModifiers?.lowercased() ?? ""
                switch event.keyCode {
                case 53: dismiss()
                case 123 where modifiers.isEmpty: go(-1)
                case 124 where modifiers.isEmpty: go(1)
                default:
                    guard modifiers == .command, key == "c" || event.keyCode == Self.keyOfC && !key.allSatisfy(\.isASCII) else { return false }
                    copy()
                }
                return true
            case .scrollWheel:
                scroll(event)
                return true
            case .smartMagnify:
                withAnimation(theme.motion.spring) { toggleZoom(at: point(of: event)) }
                return true
            default:
                return false
            }
        }

        private func scroll(_ event: NSEvent) {
            let lines: CGFloat = event.hasPreciseScrollingDeltas ? 1 : 10
            let delta = CGSize(width: event.scrollingDeltaX * lines, height: event.scrollingDeltaY * lines)
            if !event.modifierFlags.isDisjoint(with: [.command, .option]) {
                zoom(to: zoom.scale * exp(delta.height * 0.01), at: point(of: event))
            } else if zoom.zoomed, let entry = held {
                let reach = reach(of: entry, at: zoom.scale)
                zoom.offset = CGSize(width: Self.clamp(zoom.offset.width + delta.width, reach.width),
                                     height: Self.clamp(zoom.offset.height + delta.height, reach.height))
            }
        }

        /// Where `event` happened in the viewer.
        private func point(of event: NSEvent) -> CGPoint {
            guard let view = event.window?.contentView else { return CGPoint(x: frame.width / 2, y: frame.height / 2) }
            let local = view.convert(event.locationInWindow, from: nil)
            let top = view.isFlipped ? local.y : view.bounds.height - local.y
            return CGPoint(x: local.x - frame.minX, y: top - frame.minY)
        }

        /// Puts the picture on the pasteboard as its own file has it, and as a picture that every app
        /// pastes.
        private func copy() {
            guard let entry = held, let image = whole[entry.id] else { return }
            Task {
                let data = try? await ChatPictureFile.read(chat.pictureFile(entry.picture))
                let item = NSPasteboardItem()
                if let data, let type = UTType(filenameExtension: (entry.id as NSString).pathExtension) {
                    item.setData(data, forType: NSPasteboard.PasteboardType(type.identifier))
                }
                if let tiff = NSImage(cgImage: image, size: .zero).tiffRepresentation {
                    item.setData(tiff, forType: .tiff)
                }
                NSPasteboard.general.clearContents()
                NSPasteboard.general.writeObjects([item])
                copied = true
            }
        }

        private func save() {
            guard let entry = held else { return }
            let panel = NSSavePanel()
            panel.nameFieldStringValue = entry.id
            if let type = UTType(filenameExtension: (entry.id as NSString).pathExtension) {
                panel.allowedContentTypes = [type]
            }
            guard panel.runModal() == .OK, let target = panel.url else { return }
            Task {
                do {
                    try await ChatPictureFile.copy(chat.pictureFile(entry.picture), to: target)
                } catch {
                    NSAlert(error: error).runModal()
                }
            }
        }
    }

    /// Reads and writes the files of pictures off the main thread.
    private enum ChatPictureFile {
        @concurrent
        static func read(_ file: URL) async throws -> Data {
            try Data(contentsOf: file)
        }

        @concurrent
        static func copy(_ file: URL, to target: URL) async throws {
            try Data(contentsOf: file).write(to: target, options: .atomic)
        }
    }
#endif
