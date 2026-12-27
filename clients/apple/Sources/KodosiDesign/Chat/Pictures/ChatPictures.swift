import KodosiBridge
import SwiftUI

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
    private static let thinnest: CGFloat = 24

    func room(within box: CGSize, tile: CGFloat, scale: CGFloat) -> CGSize {
        guard !name.isEmpty else { return CGSize(width: tile, height: tile) }
        guard width > 0, height > 0 else {
            let side = min(box.width, box.height)
            return CGSize(width: side, height: side)
        }
        let own = CGSize(width: CGFloat(width) / scale, height: CGFloat(height) / scale)
        let fit = min(1, box.width / own.width, box.height / own.height)
        let (wide, tall) = ((own.width * fit).rounded(), (own.height * fit).rounded())
        // A long note would be a strip here. Its upper part says more.
        return CGSize(width: max(wide, tall / 2, Self.thinnest), height: max(tall, wide / 4, Self.thinnest))
    }

    func room(tall side: CGFloat) -> CGSize {
        guard !name.isEmpty, width > 0, height > 0 else { return CGSize(width: side, height: side) }
        let wide = (side * CGFloat(width) / CGFloat(height)).rounded()
        return CGSize(width: min(max(wide, Self.thinnest), side * 4), height: side)
    }
}

struct ChatPictureThumb: View {
    private struct Wanted: Equatable {
        let name: String
        let scale: CGFloat
    }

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
    var label = ""
    @State private var came: Came?
    @State private var seen = false

    private nonisolated static let ahead: CGFloat = 240

    var body: some View {
        let chat = pictures?.chat
        let opens = chat != nil && !picture.name.isEmpty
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

    private func tile(_ image: CGImage?, sign: Bool) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        return WellBackground(shape: shape)
            .aspectRatio(size.width / size.height, contentMode: .fit)
            .frame(idealWidth: size.width, maxWidth: size.width)
            // A picture that is longer than its place shows its upper part.
            .overlay(alignment: .top) {
                if let image {
                    Image(decorative: image, scale: 1).resizable().interpolation(.high).scaledToFill().transition(.opacity)
                }
            }
            .overlay {
                if image == nil, sign { ChatPictureSign(side: min(size.width, size.height)).transition(.opacity) }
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

struct ChatPictureSign: View {
    @Environment(\.theme) private var theme
    let side: CGFloat

    var body: some View {
        Image(icon: .picture).font(.system(size: min(side * 0.48, 22).rounded(), weight: .medium))
            .foregroundStyle(theme.colors.inkMuted)
    }
}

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

struct ChatWorkPictures: View {
    @Environment(\.chatPictures) private var viewer
    @Environment(\.theme) private var theme
    private var pictures: [ViewerPicture] = []
    private var references: [String] = []

    init(items: [ChatItem], showReferences: Bool) {
        var seen = Set<String>()
        for item in items {
            guard case let .tool(tool) = item.body else { continue }
            if tool.pictureReference {
                if showReferences, let caption = tool.caption, seen.insert(caption).inserted {
                    references.append(caption)
                }
                continue
            }
            for picture in tool.pictures where !picture.name.isEmpty && seen.insert(picture.name).inserted {
                pictures.append(ViewerPicture(picture: picture, caption: tool.caption ?? ""))
            }
        }
    }

    var body: some View {
        if !pictures.isEmpty {
            FlowLayout(spacing: 6) {
                ForEach(pictures.prefix(2)) { item in
                    let width = item.picture.room(tall: 56).width
                    ChatPictureThumb(picture: item.picture, size: CGSize(width: min(96, max(48, width)), height: 56),
                                     radius: Radius.xs, label: item.caption)
                        .help(item.caption)
                }
                if pictures.count > 2, let viewer {
                    let count = "+\(pictures.count - 2)"
                    Button { viewer.open(pictures[2].picture) } label: {
                        Text(verbatim: count).appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                            .padding(.horizontal, 8).frame(minWidth: 48, minHeight: 56)
                            .well(Radius.xs).touchTarget()
                    }
                    .buttonStyle(PressScaleStyle(scale: 0.97))
                    .accessibilityLabel(Text("Next picture", bundle: .module))
                    .accessibilityValue(Text(verbatim: count))
                    .accessibilityIdentifier("chat.pictures.more")
                }
            }
        }
        if !references.isEmpty {
            HStack(spacing: 6) {
                Image(icon: .picture).accessibilityHidden(true)
                Text(verbatim: references.joined(separator: " · ")).lineLimit(1).truncationMode(.middle)
            }
            .appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkMuted)
        }
    }
}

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

struct ChatShownPictures: View {
    @Environment(\.reportContent) private var reportContent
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
                        .contextMenu {
                            Button { reportContent(.image, "") } label: { Label("Report…", icon: .flag) }
                        }
                }
            }
            if !text.isEmpty {
                Text(verbatim: text).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    .lineLimit(4).textSelection(.enabled).accessibilityHidden(true)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
