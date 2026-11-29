import SwiftUI
import WebKit

/// Serves the files of one bundled view only, with no network access.
struct ViewBundleHandler: URLSchemeHandler {
    private static let types = [
        "html": "text/html; charset=utf-8", "js": "text/javascript", "mjs": "text/javascript", "css": "text/css",
        "wasm": "application/wasm", "json": "application/json", "svg": "image/svg+xml", "woff2": "font/woff2",
    ]

    let folder: String
    /// A view that states its policy in its own page takes none here.
    var policy: String?

    func reply(for request: URLRequest) -> AsyncThrowingStream<URLSchemeTaskResult, any Error> {
        AsyncThrowingStream { continuation in
            guard let url = request.url, let root = Bundle.main.url(forResource: folder, withExtension: nil) else {
                continuation.finish(throwing: URLError(.resourceUnavailable))
                return
            }
            let file = root.appending(path: String(url.path().dropFirst())).standardizedFileURL
            var headers = ["Content-Type": Self.types[file.pathExtension] ?? "application/octet-stream"]
            headers["Content-Security-Policy"] = policy
            guard file.path().hasPrefix(root.standardizedFileURL.path()), let content = try? Data(contentsOf: file),
                  let response = HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: headers)
            else {
                continuation.finish(throwing: URLError(.fileDoesNotExist))
                return
            }
            continuation.yield(.response(response))
            continuation.yield(.data(content))
            continuation.finish()
        }
    }
}

/// The wait before a bundled view loads again after the OS ended its WebKit process: longer after
/// each failure in a row, and for as long as nobody looks at the view.
@MainActor
final class ReloadPause {
    static let longest = Duration.seconds(60)

    private(set) var watched = false
    private var seenAgain = false
    private var waking: AsyncStream<Void>.Continuation?

    func watch(_ watched: Bool) {
        let again = watched && !self.watched
        self.watched = watched
        if again {
            seenAgain = true
            waking?.finish()
        }
    }

    func wait(after failures: Int) async {
        if !seenAgain {
            await sleep(atMost: min(Self.longest, .seconds(1 << min(failures - 1, 6))))
        }
        while !watched, !Task.isCancelled {
            await sleep(atMost: nil)
        }
        seenAgain = false
    }

    private func sleep(atMost pause: Duration?) async {
        let (wakes, waking) = AsyncStream.makeStream(of: Void.self)
        self.waking = waking
        let alarm = pause.map { pause in
            Task {
                try? await Task.sleep(for: pause)
                waking.finish()
            }
        }
        for await _ in wakes {}
        alarm?.cancel()
        self.waking = nil
    }
}

extension AppTheme {
    /// The app's colors for a bundled view, under the names of its style sheet.
    @MainActor
    func look(in environment: EnvironmentValues) -> [String: String] {
        let named = [
            "surface": colors.surface, "surface-behind": colors.well, "raised": colors.raised,
            "lifted": colors.lifted, "well": colors.well, "ink": colors.ink,
            "ink-soft": colors.inkMuted, "ink-faint": colors.inkFaint, "line": colors.hairline,
            "accent": colors.accentStrong,
        ]
        var look = named.mapValues { color in
            let color = color.resolve(in: environment)
            let parts = [color.red, color.green, color.blue].map { Int(($0 * 255).rounded()) }
            return String(format: "#%02X%02X%02X", parts[0], parts[1], parts[2])
        }
        look["scheme"] = isDark ? "dark" : "light"
        look["motion"] = motion.reduced ? "reduce" : "full"
        return look
    }
}
