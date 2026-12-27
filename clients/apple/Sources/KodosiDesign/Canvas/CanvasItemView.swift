import CoreGraphics
import KodosiBridge
import KodosiLinks
import SwiftUI

public struct CanvasItemView: View {
    @AppStorage(DocumentViewers.storageKey) private var viewers = DocumentViewers()
    let session: RuntimeSession
    let shown: CanvasShown
    let store: CanvasStore
    let frames: CanvasFrames
    let pages: CanvasDocumentPages
    let marks: CanvasMarksPages
    let links: SessionLinks
    let typing: Bool
    let ask: CanvasAsk?
    let sent: () -> Void

    private struct File: Hashable {
        let store: ObjectIdentifier
        let session: String
        let key: String
    }

    /// `sent` runs once a question about marks has gone out.
    public init(session: RuntimeSession, shown: CanvasShown, store: CanvasStore, frames: CanvasFrames, pages: CanvasDocumentPages,
                marks: CanvasMarksPages, links: SessionLinks, typing: Bool, ask: CanvasAsk?, sent: @escaping () -> Void)
    {
        self.session = session
        self.shown = shown
        self.store = store
        self.frames = frames
        self.pages = pages
        self.marks = marks
        self.links = links
        self.typing = typing
        self.ask = ask
        self.sent = sent
    }

    public var body: some View {
        let thing = MarkedThing(session: session, shown: shown, store: store, pages: marks, sent: sent)
        switch shown {
        case let .browser(browser):
            let feed = store.feed(session.id)
            CanvasBrowserView(browser: browser, feed: feed, thing: thing, typing: typing, ask: ask)
                .id(ObjectIdentifier(feed))
        case .screen:
            let feed = store.screenFeed(session.id)
            CanvasScreenView(session: session, feed: feed, typing: typing)
                .id(ObjectIdentifier(feed))
        #if os(macOS)
            case .code:
                let code = store.codeSession(session)
                CanvasCodeView(session: session, store: store, code: code)
                    .terminalScope(session.terminalLook)
                    .id(ObjectIdentifier(code))
        #endif
        case let .item(item):
            Group {
                if let view = item.view, !item.missing, viewers.shows(view) {
                    CanvasDocumentView(thing: thing, item: item, view: view, pages: pages, links: links)
                } else {
                    CanvasFileItem(thing: thing, item: item, frames: frames, links: links, ask: ask)
                }
            }
            .id(File(store: ObjectIdentifier(store), session: session.id, key: item.key))
        }
    }
}

private struct CanvasFileItem: View {
    @Environment(\.theme) private var theme
    let thing: MarkedThing
    let item: CanvasItem
    let frames: CanvasFrames
    let links: SessionLinks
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
                CanvasFailure(message: failure) { Task { await load() } }
            } else if item.isPage {
                let page = held
                CanvasPageView(thing: thing, frames: frames, content: page?.data, revision: item.revision, links: links, ask: ask)
            } else if let content = held {
                if item.kind == .picture {
                    file(content).marked(thing, by: PictureCamera(shows: .revision(content.revision)) { content.data })
                } else {
                    file(content)
                }
            } else {
                CanvasLoading(kind: item.kind)
            }
        }
        .task(id: item.missing ? nil : item.revision) { await load() }
    }

    @ContentBuilder private func file(_ content: Content) -> some View {
        #if os(macOS)
            if let picture = content.picture {
                CanvasPictureView(image: picture, data: content.data, name: item.name).transition(.opacity)
            } else {
                CanvasFileView(content: content.data, name: item.name, revision: content.revision).transition(.opacity)
            }
        #else
            CanvasFileView(content: content.data, name: item.name, revision: content.revision).transition(.opacity)
        #endif
    }

    private var files: CanvasFiles {
        thing.store.files
    }

    private var held: Content? {
        if let content, content.revision == item.revision {
            return content
        }
        #if os(macOS)
            guard item.isPage || item.kind != .picture else { return nil }
        #endif
        return files.stored(item, in: thing.session.id).map { Content(revision: item.revision, data: $0, picture: nil) }
    }

    private func load() async {
        failure = nil
        guard !item.missing else {
            content = nil
            return
        }
        guard content?.revision != item.revision else { return }
        let waited = !item.isPage && files.stored(item, in: thing.session.id) == nil
        do {
            let (revision, data) = try await files.content(of: item, in: thing.session.id)
            guard !Task.isCancelled else { return }
            #if os(macOS)
                let picture = item.kind == .picture && !item.isPage ? await CanvasPicture.decoder.decode(data) : nil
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

struct CanvasFailure: View {
    var message: String?
    let retry: () -> Void

    var body: some View {
        SessionStateCard(symbol: .warning, title: String(localized: "This did not load", bundle: .module), message: message) {
            Button(action: retry) { Text("Try again", bundle: .module) }
                .buttonStyle(.kodosi(.secondary))
                .accessibilityIdentifier("canvas.retry")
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
                    SkeletonBlock(height: 84, radius: Radius.md).padding(.bottom, 8)
                    bar(0.9, 8)
                    bar(0.6, 8)
                }
                .padding(.horizontal, 32).padding(.top, 34)
                .frame(maxWidth: 660, maxHeight: .infinity, alignment: .topLeading)
            } else {
                SkeletonBlock(height: nil, radius: Radius.sm)
                    .aspectRatio(kind == .picture ? 4 / 3 : 3 / 4, contentMode: .fit)
                    .overlay {
                        Image(icon: kind.symbol)
                            .font(.system(size: 26, weight: .medium)).foregroundStyle(theme.colors.inkFaint.opacity(0.6))
                    }
                    .padding(36)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .accessibilityElement()
        .accessibilityLabel(Text("Loading", bundle: .module))
    }

    private func bar(_ part: CGFloat, _ height: CGFloat) -> some View {
        GeometryReader { geometry in
            SkeletonBlock(width: geometry.size.width * part, height: height, radius: height / 2)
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
            Text("\(item.name) is missing", bundle: .module)
                .appTextStyle(.footnote).fontWeight(.medium).foregroundStyle(theme.colors.inkMuted)
                .multilineTextAlignment(.center).lineLimit(3).truncationMode(.middle)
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
