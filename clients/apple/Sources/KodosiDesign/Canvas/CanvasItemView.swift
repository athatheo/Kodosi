import CoreGraphics
import KodosiBridge
import SwiftUI

public struct CanvasItemView: View {
    @AppStorage(DocumentViewers.storageKey) private var viewers = DocumentViewers()
    let session: RuntimeSession
    let shown: CanvasShown
    let store: CanvasStore
    let frames: CanvasFrames
    let pages: CanvasDocumentPages
    var typing = false
    var ask: CanvasAsk?

    private struct File: Hashable {
        let store: ObjectIdentifier
        let session: String
        let key: String
    }

    public init(session: RuntimeSession, shown: CanvasShown, store: CanvasStore, frames: CanvasFrames, pages: CanvasDocumentPages,
                typing: Bool = false, ask: CanvasAsk? = nil)
    {
        self.session = session
        self.shown = shown
        self.store = store
        self.frames = frames
        self.pages = pages
        self.typing = typing
        self.ask = ask
    }

    public var body: some View {
        switch shown {
        case let .browser(browser):
            let feed = store.feed(session.id)
            CanvasBrowserView(browser: browser, feed: feed, computer: session.hostLabel, typing: typing, ask: ask)
                .id(ObjectIdentifier(feed))
        case .screen:
            let feed = store.screenFeed(session.id)
            CanvasScreenView(session: session, feed: feed, typing: typing)
                .id(ObjectIdentifier(feed))
        case let .item(item):
            Group {
                if let view = item.view, !item.missing, viewers.shows(view) {
                    CanvasDocumentView(session: session.id, item: item, view: view, store: store, pages: pages,
                                       otherComputer: session.otherComputer)
                } else {
                    CanvasFileItem(session: session, item: item, store: store, frames: frames, ask: ask)
                }
            }
            .id(File(store: ObjectIdentifier(store), session: session.id, key: item.key))
        }
    }
}

private struct CanvasFileItem: View {
    @Environment(\.theme) private var theme
    let session: RuntimeSession
    let item: CanvasItem
    let store: CanvasStore
    let frames: CanvasFrames
    let ask: CanvasAsk?
    @State private var content: Content?
    @State private var failure: String?

    private struct Content {
        let revision: UInt64
        let data: Data
        let picture: CGImage?
    }

    var body: some View {
        Group {
            if item.missing {
                CanvasMissing(item: item)
            } else if let failure, held == nil {
                SessionStateCard(symbol: .warning, title: String(localized: "This did not load", bundle: .module),
                                 message: failure, working: false)
                {
                    Button { Task { await load() } } label: { Text("Try again", bundle: .module) }.buttonStyle(.kodosi(.secondary))
                }
            } else if item.kind == .page {
                let page = held
                CanvasPageView(key: item.key, frames: frames, content: page?.data, revision: item.revision,
                               otherComputer: session.otherComputer, ask: ask)
            } else if let content = held {
                #if os(macOS)
                    if let picture = content.picture {
                        CanvasPictureView(image: picture, data: content.data, name: item.name).transition(.opacity)
                    } else {
                        CanvasFileView(content: content.data, name: item.name, revision: content.revision).transition(.opacity)
                    }
                #else
                    CanvasFileView(content: content.data, name: item.name, revision: content.revision).transition(.opacity)
                #endif
            } else {
                CanvasLoading(kind: item.kind)
            }
        }
        .task(id: item.missing ? nil : item.revision) { await load() }
    }

    private var held: Content? {
        if let content, content.revision == item.revision {
            return content
        }
        #if os(macOS)
            guard item.kind != .picture else { return nil }
        #endif
        return store.stored(item, in: session.id).map { Content(revision: item.revision, data: $0, picture: nil) }
    }

    private func load() async {
        failure = nil
        guard !item.missing else {
            content = nil
            return
        }
        guard content?.revision != item.revision else { return }
        let waited = item.kind != .page && store.stored(item, in: session.id) == nil
        do {
            let (revision, data) = try await store.content(of: item, in: session.id)
            guard !Task.isCancelled else { return }
            #if os(macOS)
                let picture = item.kind == .picture ? await CanvasPicture.decoder.decode(data) : nil
                guard !Task.isCancelled else { return }
            #else
                let picture: CGImage? = nil
            #endif
            let loaded = Content(revision: revision, data: data, picture: picture)
            withAnimation(waited ? theme.motion.fade : nil) { content = loaded }
        } catch is CancellationError {
            return
        } catch {
            if !Task.isCancelled {
                failure = error.localizedDescription
            }
        }
    }
}

struct CanvasLoading: View {
    @Environment(\.theme) private var theme
    let kind: CanvasItem.Kind

    var body: some View {
        Group {
            if kind == .page {
                VStack(alignment: .leading, spacing: 11) {
                    bar(0.52, 17)
                    bar(0.3, 9).padding(.bottom, 12)
                    bar(0.94, 8)
                    bar(0.88, 8)
                    bar(0.7, 8).padding(.bottom, 8)
                    RoundedRectangle(cornerRadius: Radius.md, style: .continuous).fill(theme.colors.well).frame(height: 84)
                        .padding(.bottom, 8)
                    bar(0.9, 8)
                    bar(0.6, 8)
                }
                .padding(.horizontal, 32).padding(.top, 34)
                .frame(maxWidth: 660, maxHeight: .infinity, alignment: .topLeading)
            } else {
                RoundedRectangle(cornerRadius: Radius.sm, style: .continuous).fill(theme.colors.well)
                    .aspectRatio(kind == .picture ? 4 / 3 : 3 / 4, contentMode: .fit)
                    .overlay {
                        Image(icon: kind.symbol)
                            .font(.system(size: 26, weight: .medium)).foregroundStyle(theme.colors.inkFaint.opacity(0.6))
                    }
                    .padding(36)
            }
        }
        .shimmer()
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .accessibilityElement()
        .accessibilityLabel(Text("Loading", bundle: .module))
    }

    private func bar(_ part: CGFloat, _ height: CGFloat) -> some View {
        GeometryReader { geometry in
            Capsule().fill(theme.colors.well).frame(width: geometry.size.width * part, height: height)
        }
        .frame(height: height)
    }
}

struct CanvasMissing: View {
    @Environment(\.theme) private var theme
    let item: CanvasItem

    var body: some View {
        VStack(spacing: 10) {
            FileIcon(name: item.name, kind: item.kind, size: 34, missing: true)
            Text(item.name).appTextStyle(.footnote).fontWeight(.medium).foregroundStyle(theme.colors.inkMuted)
                .lineLimit(1).truncationMode(.middle)
        }
        .padding(.horizontal, 20)
        .frame(width: 240, height: 170)
        .background {
            RoundedRectangle(cornerRadius: Radius.xl, style: .continuous)
                .strokeBorder(theme.colors.hairline, style: StrokeStyle(lineWidth: 1.5, dash: [6, 5]))
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .help(String(localized: "\(item.key) is missing", bundle: .module))
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("canvas.missing")
    }
}
