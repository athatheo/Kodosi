import KodosiBridge
import SwiftUI

struct BrowserPicture: View {
    let feed: BrowserFeed
    let shows: Bool
    let resting: Bool

    private var layerRatio: CGFloat? {
        feed.window.layer == nil ? nil : Self.ratio(of: feed.window.size)
    }

    private static func ratio(of size: CGSize) -> CGFloat? {
        size.width > 0 && size.height > 0 ? size.width / size.height : nil
    }

    var body: some View {
        GeometryReader { area in
            #if os(macOS)
                VideoView(feed: feed, resting: resting)
                    .aspectRatio(layerRatio ?? Self.ratio(of: area.size), contentMode: .fit)
                    .frame(width: area.size.width, height: area.size.height)
            #else
                VideoView(feed: feed, placement: feed.placement(in: area.size), resting: resting)
            #endif
        }
        .opacity(shows ? 1 : 0)
        #if os(macOS)
            if let layer = feed.window.layer, shows {
                BrowserLayerView(context: layer, page: feed.window.size)
            }
        #endif
    }
}
