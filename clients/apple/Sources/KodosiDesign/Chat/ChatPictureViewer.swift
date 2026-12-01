import KodosiBridge
import SwiftUI
#if os(macOS)
    import AppKit
    import ImageIO
    import UniformTypeIdentifiers
#endif

/// How far a picture is zoomed, and where it moved to while zoomed.
private struct PictureZoom: Equatable {
    var scale: CGFloat = 1
    var offset: CGSize = .zero

    var zoomed: Bool {
        scale > 1.01
    }
}

/// Where a picture lies unzoomed: its room between the viewer's keys, and its size there.
private struct PicturePlace {
    let room: CGRect
    let fitted: CGSize

    /// How far the picture zoomed to `scale` moves each way, so that its edges stop at its room's.
    func reach(at scale: CGFloat) -> CGSize {
        CGSize(width: max(0, (fitted.width * scale - room.width) / 2), height: max(0, (fitted.height * scale - room.height) / 2))
    }
}

/// The whole picture that the viewer shows, for the name that it came for.
private struct WholePicture {
    let name: String
    let image: CGImage
}

/// The pictures of a chat large, over the window on a Mac and over the whole screen on an iPhone or
/// iPad, from the one that a person opened through all of the chat's pictures. A pinch, a double
/// click or a scroll with Command zooms a picture, and a drag or a scroll moves a zoomed one. Each
/// picture shows its small copy until the whole picture takes its place.
struct ChatPictureViewer: View {
    @Environment(\.theme) private var theme
    @Environment(\.displayScale) private var scale
    let chat: SessionChat
    let close: () -> Void
    @State private var current: String
    /// The picture that the viewer shows, which it keeps showing once the chat no longer lists it.
    @State private var held: ViewerPicture?
    @State private var shown = false
    @State private var leaving = false
    @State private var frame = CGRect.zero
    @State private var zoom = PictureZoom()
    /// The zoom when a pinch started, and where a zoomed picture would be without the drag that
    /// moves it, so that a drag that goes on after a pinch takes up from there.
    @State private var pinch: PictureZoom?
    @State private var pan: CGSize?
    /// The small copies of the current picture and of those beside it.
    @State private var small: [String: CGImage] = [:]
    @State private var whole: WholePicture?
    @State private var lost: Set<String> = []
    /// A swipe between pictures, and one down that closes the viewer.
    @State private var slide: CGFloat = 0
    @State private var fall = CGSize.zero
    @State private var swiping: Axis?
    #if os(iOS)
        /// The file of the current picture, which Share gives.
        @State private var file: URL?
        /// The viewer takes the arrow keys of an iPad's keyboard.
        @FocusState private var focused: Bool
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
        _current = State(initialValue: start)
    }

    var body: some View {
        let pictures = pictures
        let index = pictures.firstIndex { $0.id == current }
        let place = index.map { place(of: pictures[$0], several: pictures.count > 1) }
        ZStack {
            backdrop
            if let index {
                pages(pictures, index: index)
            }
            chrome(pictures, index: index, place: place)
                .opacity(shown && fall == .zero ? 1 : 0)
                .animation(theme.motion.fade, value: fall == .zero)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .coordinateSpace(.named(Self.space))
        .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { frame = $0 }
        .simultaneousGesture(pinching)
        .simultaneousGesture(dragging)
        .task(id: current) { await load(around: current) }
        .onAppear {
            held = pictures.first { $0.id == current }
            withAnimation(theme.motion.spring) { shown = true }
            #if os(macOS)
                listen()
            #else
                focused = true
            #endif
        }
        #if os(macOS)
        .onDisappear(perform: stopListening)
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(2))
            copied = false
        }
        #else
        .focusable()
        .focused($focused)
        .focusEffectDisabled()
        .onKeyPress(.leftArrow) {
            go(-1)
            return .handled
        }
        .onKeyPress(.rightArrow) {
            go(1)
            return .handled
        }
        #endif
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
        .accessibilityAction(.escape) { dismiss() }
        .accessibilityIdentifier("chat.picture.viewer")
    }

    /// The chat's pictures in the order that the viewer goes through them, or only the one that it
    /// shows once the chat no longer lists that one.
    private var pictures: [ViewerPicture] {
        let listed = chat.viewerPictures
        return listed.contains { $0.id == current } ? listed : held.map { [$0] } ?? []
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
            ForEach(near, id: \.element.id) { offset, entry in
                page(entry, current: offset == index, place: offset + 1, of: pictures.count)
                    .offset(x: CGFloat(offset - index) * pitch + slide)
            }
        }
        .offset(fall)
        .scaleEffect(shown ? 1 - falling * 0.2 : 0.95)
        .offset(y: shown ? 0 : 18)
        .opacity(shown ? 1 : 0)
    }

    private func page(_ entry: ViewerPicture, current: Bool, place index: Int, of count: Int) -> some View {
        let image = image(of: entry)
        let place = place(of: entry, several: count > 1)
        let zoom = current ? zoom : PictureZoom()
        let shape = RoundedRectangle(cornerRadius: Radius.md, style: .continuous)
        return ZStack {
            // The whole picture takes the place of its small copy at once: the same picture, sharper.
            if let image {
                Image(decorative: image, scale: 1).resizable().interpolation(.high).transition(.opacity)
            } else if lost.contains(entry.id) {
                ChatPictureSign(side: min(place.fitted.width, place.fitted.height)).transition(.opacity)
            }
        }
        .frame(width: place.fitted.width * zoom.scale, height: place.fitted.height * zoom.scale)
        .clipShape(shape)
        .background { RaisedBackground(shape: shape, fill: theme.colors.surface, elevation: .floating) }
        .animation(theme.motion.fade, value: image != nil)
        .contentShape(shape)
        .onTapGesture(count: 2, coordinateSpace: .named(Self.space)) { point in
            withAnimation(theme.motion.spring) { toggleZoom(at: point) }
        }
        #if os(macOS)
        .pointerStyle(zoom.zoomed ? (pan == nil ? .grabIdle : .grabActive) : nil)
        #endif
        .offset(zoom.offset)
        .position(x: place.room.midX, y: place.room.midY)
        .accessibilityElement()
        .accessibilityLabel(entry.caption.isEmpty ? Text("Picture", bundle: .module) : Text(verbatim: entry.caption))
        .accessibilityValue(count > 1 ? Text("\(index) of \(count)", bundle: .module) : Text(verbatim: ""))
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

    /// The sharpest picture that the viewer has for `entry`: the whole picture, else its small copy.
    private func image(of entry: ViewerPicture) -> CGImage? {
        if let whole, whole.name == entry.id {
            return whole.image
        }
        return chat.keptPicture(entry.picture, small: false) ?? small[entry.id] ?? chat.keptPicture(entry.picture, small: true)
    }

    /// Where `entry` lies unzoomed: in the part of the viewer between the keys and above its caption,
    /// whole, at most a few times its own size, and a square while neither the chat nor a copy of it
    /// says its shape.
    private func place(of entry: ViewerPicture, several: Bool) -> PicturePlace {
        #if os(iOS)
            var insets = EdgeInsets(top: 56, leading: 8, bottom: 16, trailing: 8)
        #else
            var insets = EdgeInsets(top: 60, leading: several ? 76 : 28, bottom: 28, trailing: several ? 76 : 28)
        #endif
        if !entry.caption.isEmpty {
            insets.bottom += Self.captionRoom
        }
        let room = CGRect(x: insets.leading, y: insets.top, width: max(frame.width - insets.leading - insets.trailing, 1),
                          height: max(frame.height - insets.top - insets.bottom, 1))
        let picture = entry.picture
        let known = picture.width > 0 && picture.height > 0
        let shape = known ? CGSize(width: picture.width, height: picture.height)
            : image(of: entry).map { CGSize(width: $0.width, height: $0.height) }
        guard let shape else {
            let side = min(room.width, room.height) / 2
            return PicturePlace(room: room, fitted: CGSize(width: side, height: side))
        }
        let fit = min(room.width / shape.width, room.height / shape.height, known ? Self.mostStretch / scale : .infinity)
        return PicturePlace(room: room, fitted: CGSize(width: shape.width * fit, height: shape.height * fit))
    }

    /// Where the current picture lies unzoomed.
    private var place: PicturePlace? {
        let pictures = pictures
        return pictures.first { $0.id == current }.map { place(of: $0, several: pictures.count > 1) }
    }

    /// Loads the whole current picture after its small copy, then the small copies of the pictures
    /// beside it, and lets go of the others.
    private func load(around name: String) async {
        let pictures = pictures
        guard let index = pictures.firstIndex(where: { $0.id == name }) else { return }
        let near = pictures[max(0, index - 1) ... min(pictures.count - 1, index + 1)]
        let kept = Set(near.map(\.id))
        small = small.filter { kept.contains($0.key) }
        let entry = pictures[index]
        await loadSmall(entry)
        if whole?.name != name {
            if let image = await chat.picture(entry.picture, small: false) {
                whole = WholePicture(name: name, image: image)
            } else if !Task.isCancelled {
                lost.insert(name)
            }
        }
        #if os(iOS)
            if whole?.name == name, let file = try? await chat.pictureFile(entry.picture), !Task.isCancelled {
                self.file = file
            }
        #endif
        for entry in near where entry.id != name {
            await loadSmall(entry)
        }
    }

    private func loadSmall(_ entry: ViewerPicture) async {
        guard small[entry.id] == nil, let image = await chat.picture(entry.picture, small: true) else { return }
        small[entry.id] = image
    }

    // MARK: - Keys

    private func chrome(_ pictures: [ViewerPicture], index: Int?, place: PicturePlace?) -> some View {
        let several = pictures.count > 1
        let entry = index.map { pictures[$0] }
        return ZStack(alignment: .top) {
            ZStack {
                HStack(spacing: 8) {
                    #if os(iOS)
                        keys { closeKey }
                        Spacer(minLength: 0)
                        keys { shareKey(entry) }
                    #else
                        Spacer(minLength: 0)
                        keys {
                            copyKey
                            saveKey
                        }
                        keys { closeKey }
                    #endif
                }
                if let index, several {
                    counter(index + 1, of: pictures.count)
                }
            }
            .padding(.horizontal, 14).padding(.top, 12)
            if let entry, let place, !entry.caption.isEmpty {
                caption(entry.caption)
                    .padding(.top, place.room.midY + place.fitted.height / 2 + 12)
                    .opacity(zoom.zoomed ? 0 : 1)
                    .animation(theme.motion.fade, value: zoom.zoomed)
            }
            #if os(macOS)
                if let index, several {
                    HStack {
                        keys { stepKey(-1, enabled: index > 0) }
                        Spacer(minLength: 0)
                        keys { stepKey(1, enabled: index < pictures.count - 1) }
                    }
                    .padding(.horizontal, 16)
                    .frame(maxHeight: .infinity)
                }
            #endif
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }

    private func keys(@ContentBuilder _ content: () -> some View) -> some View {
        HStack(spacing: 2) { content() }
            .padding(3)
            .raisedCapsule(fill: theme.colors.raised, elevation: .lifted)
    }

    /// Where the picture is among the chat's pictures, which accessibility says with the picture.
    private func counter(_ place: Int, of count: Int) -> some View {
        Text("\(place) of \(count)", bundle: .module)
            .appTextStyle(.footnote).monospacedDigit().foregroundStyle(theme.colors.inkMuted)
        #if os(macOS)
            // The dimmed window behind the viewer shows through, so its words stand on a surface.
            .padding(.horizontal, 12).frame(height: Self.key + 6)
            .raisedCapsule(fill: theme.colors.raised, elevation: .lifted)
        #else
            .frame(height: Self.key + 6)
        #endif
            .accessibilityHidden(true)
    }

    /// What the agent said that the picture shows, which accessibility says with the picture.
    private func caption(_ text: String) -> some View {
        Text(verbatim: text).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
            .lineLimit(3).multilineTextAlignment(.center)
        #if os(macOS)
            .padding(.horizontal, 12).padding(.vertical, 8)
            .raised(Radius.md, fill: theme.colors.raised, elevation: .lifted)
        #endif
            .frame(maxWidth: 560)
            .padding(.horizontal, 24)
            .accessibilityHidden(true)
    }

    private var closeKey: some View {
        IconButton(title: "Close", bundle: .module, symbol: .close, identifier: "chat.picture.viewer.close", size: Self.key) {
            dismiss()
        }
        #if os(iOS)
        .keyboardShortcut(.cancelAction)
        #endif
    }

    #if os(iOS)
        @ContentBuilder
        private func shareKey(_ entry: ViewerPicture?) -> some View {
            if let file, let entry, let preview = small[entry.id] ?? whole?.image {
                ShareLink(item: file, preview: SharePreview(
                    entry.caption.isEmpty ? Text("Picture", bundle: .module) : Text(verbatim: entry.caption),
                    image: Image(decorative: preview, scale: 1),
                )) {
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
        private func stepKey(_ step: Int, enabled: Bool) -> some View {
            IconButton(
                title: step < 0 ? "Previous picture" : "Next picture", bundle: .module, symbol: step < 0 ? .chevronLeft : .chevronRight,
                identifier: step < 0 ? "chat.picture.viewer.previous" : "chat.picture.viewer.next", size: Self.key,
            ) {
                go(step)
            }
            .disabled(!enabled)
        }

        private var copyKey: some View {
            IconButton(
                title: copied ? "Copied" : "Copy picture", bundle: .module, symbol: copied ? .check : .copy,
                identifier: "chat.picture.viewer.copy", size: Self.key, active: copied,
            ) {
                copy()
            }
            .disabled(whole?.name != current)
        }

        private var saveKey: some View {
            IconButton(title: "Save picture…", bundle: .module, symbol: .save, identifier: "chat.picture.viewer.save", size: Self.key) {
                save()
            }
            .disabled(whole?.name != current)
        }
    #endif

    // MARK: - Moves

    private func go(_ step: Int) {
        let pictures = pictures
        guard step != 0, let index = pictures.firstIndex(where: { $0.id == current }), pictures.indices.contains(index + step) else {
            withAnimation(theme.motion.spring) { slide = 0 }
            return
        }
        pan = nil
        held = pictures[index + step]
        #if os(iOS)
            file = nil
        #endif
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
                guard let place else { return }
                if pinch == nil {
                    pinch = zoom
                    pan = nil
                    withAnimation(theme.motion.spring) {
                        slide = 0
                        fall = .zero
                    }
                }
                let start = pinch ?? zoom
                let scale = Self.resisted(start.scale * value.magnification)
                let anchor = CGSize(width: value.startLocation.x - place.room.midX, height: value.startLocation.y - place.room.midY)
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
                let pictures = pictures
                let edge = translation.width > 0 ? pictures.first : pictures.last
                slide = edge?.id == current ? Self.rubber(translation.width, 0, frame.width) : translation.width
            } else {
                fall = CGSize(width: translation.width,
                              height: translation.height > 0 ? translation.height : Self.rubber(translation.height, 0, frame.height))
            }
        }
    #endif

    private func move(by translation: CGSize) {
        guard let place else { return }
        let base = pan ?? CGSize(width: zoom.offset.width - translation.width, height: zoom.offset.height - translation.height)
        pan = base
        let reach = place.reach(at: zoom.scale)
        zoom.offset = CGSize(width: Self.rubber(base.width + translation.width, reach.width, place.room.width),
                             height: Self.rubber(base.height + translation.height, reach.height, place.room.height))
    }

    private func moveEnded(from base: CGSize, by translation: CGSize) {
        guard let place else { return }
        let reach = place.reach(at: zoom.scale)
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
        guard let place else { return }
        let scale = min(max(scale, 1), Self.mostZoom)
        let anchor = CGSize(width: point.x - place.room.midX, height: point.y - place.room.midY)
        let ratio = scale / zoom.scale
        let reach = place.reach(at: scale)
        zoom = PictureZoom(scale: scale, offset: CGSize(
            width: Self.clamp(anchor.width - (anchor.width - zoom.offset.width) * ratio, reach.width),
            height: Self.clamp(anchor.height - (anchor.height - zoom.offset.height) * ratio, reach.height),
        ))
    }

    /// Brings a zoom that a pinch took too far back within its limits.
    private func settle() {
        guard let place, zoom.zoomed else {
            zoom = PictureZoom()
            return
        }
        let scale = min(zoom.scale, Self.mostZoom)
        let reach = place.reach(at: scale)
        zoom = PictureZoom(scale: scale, offset: CGSize(width: Self.clamp(zoom.offset.width, reach.width),
                                                        height: Self.clamp(zoom.offset.height, reach.height)))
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
                    if modifiers == .command, key == "c" || event.keyCode == Self.keyOfC && !key.allSatisfy(\.isASCII) {
                        copy()
                    } else if modifiers.contains(.command) {
                        // The app's menus keep their keys; any other key would act on the window under the viewer.
                        return false
                    }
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
            } else if zoom.zoomed, let place {
                let reach = place.reach(at: zoom.scale)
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

        /// Puts the picture on the pasteboard as its file has it, and as a PNG, which every app pastes.
        private func copy() {
            guard let whole, whole.name == current, let entry = pictures.first(where: { $0.id == current }) else { return }
            Task {
                guard let file = try? await chat.pictureFile(entry.picture) else { return }
                let item = NSPasteboardItem()
                for (type, data) in await ChatPictureFile.copies(of: file, image: whole.image) {
                    item.setData(data, forType: NSPasteboard.PasteboardType(type))
                }
                NSPasteboard.general.clearContents()
                NSPasteboard.general.writeObjects([item])
                copied = true
            }
        }

        private func save() {
            guard let entry = pictures.first(where: { $0.id == current }) else { return }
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
        /// The bytes of the file by the type of their picture, and a PNG of `image` when the file is
        /// not one.
        @concurrent
        static func copies(of file: URL, image: CGImage) async -> [(type: String, data: Data)] {
            var copies: [(type: String, data: Data)] = []
            if let type = UTType(filenameExtension: file.pathExtension), let data = try? Data(contentsOf: file) {
                copies.append((type.identifier, data))
                if type == .png {
                    return copies
                }
            }
            let png = NSMutableData()
            if let destination = CGImageDestinationCreateWithData(png, UTType.png.identifier as CFString, 1, nil) {
                CGImageDestinationAddImage(destination, image, nil)
                if CGImageDestinationFinalize(destination) {
                    copies.append((UTType.png.identifier, png as Data))
                }
            }
            return copies
        }

        @concurrent
        static func copy(_ file: URL, to target: URL) async throws {
            try Data(contentsOf: file).write(to: target, options: .atomic)
        }
    }
#endif
