import KodosiBridge
import SwiftUI

/// What the views of a session's chat need for its pictures: the chat that fetches them, and what
/// opens one large.
struct ChatPictureShow: Equatable {
    let chat: SessionChat
    let open: @MainActor (ChatPicture) -> Void

    static func == (left: Self, right: Self) -> Bool {
        left.chat === right.chat
    }
}

extension EnvironmentValues {
    @Entry var chatPictures: ChatPictureShow?
}

extension ChatPicture {
    /// No side of a picture's room is thinner, so that a long picture stays a mark that opens it.
    private static let thinnest: CGFloat = 24

    /// The room that shows the picture whole within `box`, at most at its own size on a screen of
    /// `scale`, and square while the chat does not know its size. A picture whose bytes the chat never
    /// got keeps a `tile`.
    func room(within box: CGSize, tile: CGFloat, scale: CGFloat) -> CGSize {
        guard !name.isEmpty else { return CGSize(width: tile, height: tile) }
        guard width > 0, height > 0 else {
            let side = min(box.width, box.height)
            return CGSize(width: side, height: side)
        }
        let own = CGSize(width: CGFloat(width) / scale, height: CGFloat(height) / scale)
        let fit = min(1, box.width / own.width, box.height / own.height)
        return CGSize(width: max((own.width * fit).rounded(), Self.thinnest), height: max((own.height * fit).rounded(), Self.thinnest))
    }

    /// The room of the picture in a row of pictures `tall`: as wide as its shape, but at most a few
    /// times as wide as tall, and square while the chat does not know its shape.
    func room(tall side: CGFloat) -> CGSize {
        guard !name.isEmpty, width > 0, height > 0 else { return CGSize(width: side, height: side) }
        let wide = (side * CGFloat(width) / CGFloat(height)).rounded()
        return CGSize(width: min(max(wide, Self.thinnest), side * 4), height: side)
    }
}

/// A picture of the chat in the room that its place keeps for it: the picture once it came, a quiet
/// well until then, and the sign of a picture when the chat cannot show it. It comes only when it is
/// in sight, or nearly, decoded for its room on this screen, and a click opens it large.
struct ChatPictureThumb: View {
    private struct Wanted: Equatable {
        let name: String
        let scale: CGFloat
    }

    /// The picture that came for a name, or `nil` when it did not come.
    private struct Came {
        let name: String
        let image: CGImage?
    }

    @Environment(\.theme) private var theme
    @Environment(\.displayScale) private var scale
    @Environment(\.chatPictures) private var pictures
    let picture: ChatPicture
    let size: CGSize
    var radius = Radius.sm
    /// What the picture shows, which accessibility says in place of "Picture".
    var label = ""
    @State private var came: Came?
    @State private var seen = false

    /// How far beyond the part of the conversation in sight a picture already comes.
    private nonisolated static let ahead: CGFloat = 240

    var body: some View {
        let chat = pictures?.chat
        let opens = chat != nil && !picture.name.isEmpty
        // A view in a list may get another picture in its place, and never shows the one before.
        let came = came?.name == picture.name ? came : nil
        let image = came?.image ?? chat?.keptPicture(picture, small: true)
        Group {
            if opens {
                Button { pictures?.open(picture) } label: { tile(image, sign: came != nil && image == nil) }
                    .buttonStyle(PressScaleStyle(scale: 0.97))
                    .accessibilityLabel(words)
            } else {
                tile(nil, sign: true).accessibilityElement().accessibilityLabel(words)
            }
        }
        .accessibilityAddTraits(.isImage)
        .accessibilityIdentifier(picture.name.isEmpty ? "chat.picture" : "chat.picture.\(picture.name)")
        .animation(theme.motion.fade, value: came != nil)
        .onGeometryChange(for: Bool.self) { proxy in
            guard let sight = proxy.bounds(of: .scrollView) else { return true }
            return sight.insetBy(dx: 0, dy: -Self.ahead).intersects(proxy.frame(in: .local))
        } action: { seen = $0 }
        .onChange(of: seen) { _, seen in
            if !seen {
                self.came = nil
            }
        }
        // A picture waits for the chat's pipe, rather than failing while the pipe comes back.
        .task(id: opens && seen && chat?.linked == true ? Wanted(name: picture.name, scale: scale) : nil) {
            guard let chat, opens, seen else { return }
            let pixels = CGSize(width: size.width * scale, height: size.height * scale)
            let image = await chat.picture(picture, small: true, filling: pixels)
            guard !Task.isCancelled else { return }
            self.came = Came(name: picture.name, image: image)
        }
    }

    private var words: Text {
        label.isEmpty ? Text("Picture", bundle: .module) : Text(verbatim: label)
    }

    /// The picture fills its room, which keeps the room's shape and gives way to a narrower place.
    private func tile(_ image: CGImage?, sign: Bool) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        return WellBackground(shape: shape)
            .aspectRatio(size.width / size.height, contentMode: .fit)
            .frame(idealWidth: size.width, maxWidth: size.width)
            .overlay {
                if let image {
                    Image(decorative: image, scale: 1).resizable().interpolation(.high).scaledToFill()
                        .transition(.opacity)
                } else if sign {
                    ChatPictureSign(side: min(size.width, size.height)).transition(.opacity)
                }
            }
            .clipShape(shape)
            .overlay {
                if image != nil {
                    shape.strokeBorder(theme.colors.hairline, lineWidth: 0.5).transition(.opacity)
                }
            }
            .touchTarget(shape)
    }
}

/// The sign of a picture, in the place of one that the chat cannot show.
struct ChatPictureSign: View {
    @Environment(\.theme) private var theme
    let side: CGFloat

    var body: some View {
        Image(icon: .picture).font(.system(size: min(side * 0.48, 22).rounded(), weight: .medium))
            .foregroundStyle(theme.colors.inkMuted)
    }
}

/// The pictures that came with a person's words: one whole, several as square tiles.
struct MessagePictures: View {
    @Environment(\.displayScale) private var scale
    let pictures: [ChatPicture]

    private static let whole = CGSize(width: 240, height: 180)
    private static let tile: CGFloat = 88

    var body: some View {
        if pictures.count == 1, let picture = pictures.first {
            ChatPictureThumb(picture: picture, size: picture.room(within: Self.whole, tile: Self.tile, scale: scale))
        } else {
            FlowLayout(spacing: 4) {
                ForEach(Array(pictures.enumerated()), id: \.offset) { _, picture in
                    ChatPictureThumb(picture: picture, size: CGSize(width: Self.tile, height: Self.tile))
                }
            }
        }
    }
}

/// The pictures that a step gave the agent, small, once a person opened the step.
struct ChatStepPictures: View {
    let pictures: [ChatPicture]

    private static let tall: CGFloat = 60

    var body: some View {
        FlowLayout(spacing: 6) {
            ForEach(Array(pictures.enumerated()), id: \.offset) { _, picture in
                ChatPictureThumb(picture: picture, size: picture.room(tall: Self.tall), radius: Radius.xs)
            }
        }
    }
}

/// Pictures that the agent made or showed for the people of the chat, with what it said that they
/// show as a quiet caption under them.
struct ChatShownPictures: View {
    @Environment(\.theme) private var theme
    @Environment(\.displayScale) private var scale
    let pictures: [ChatPicture]
    let text: String

    private static let box = CGSize(width: 320, height: 240)
    private static let tile: CGFloat = 88

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            FlowLayout(spacing: 8, alignsTops: true) {
                ForEach(Array(pictures.enumerated()), id: \.offset) { _, picture in
                    ChatPictureThumb(picture: picture, size: picture.room(within: Self.box, tile: Self.tile, scale: scale),
                                     radius: Radius.md, label: text)
                }
            }
            if !text.isEmpty {
                // Each picture says these words to accessibility already.
                Text(verbatim: text).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    .lineLimit(4).textSelection(.enabled).accessibilityHidden(true)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
