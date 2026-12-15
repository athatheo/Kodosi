import SwiftUI
import WebKit

struct ViewBundleHandler: URLSchemeHandler {
    private static let types = [
        "html": "text/html; charset=utf-8", "js": "text/javascript", "mjs": "text/javascript", "css": "text/css",
        "wasm": "application/wasm", "json": "application/json", "svg": "image/svg+xml", "woff2": "font/woff2", "otf": "font/otf",
    ]

    let folder: String
    var policy: String?

    private func resource(_ url: URL) -> URL? {
        let path = url.path()
        let name = url.deletingPathExtension().lastPathComponent
        if path == "/fonts/\(name).otf", let face = KodosiFont.Face(rawValue: "KodosiNF-\(name)") {
            return Bundle.module.url(forResource: face.rawValue, withExtension: "otf")
        }
        guard let root = Bundle.main.url(forResource: folder, withExtension: nil) else { return nil }
        let file = root.appending(path: String(path.dropFirst())).standardizedFileURL
        return file.path().hasPrefix(root.standardizedFileURL.path()) ? file : nil
    }

    func reply(for request: URLRequest) -> AsyncThrowingStream<URLSchemeTaskResult, any Error> {
        AsyncThrowingStream { continuation in
            guard let url = request.url, let file = resource(url) else {
                continuation.finish(throwing: URLError(.resourceUnavailable))
                return
            }
            var headers = ["Content-Type": Self.types[file.pathExtension] ?? "application/octet-stream"]
            headers["Content-Security-Policy"] = policy
            guard let content = try? Data(contentsOf: file),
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

@MainActor
extension AppTheme {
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
        look["typeface"] = appFont == .kodosi ? "app" : "system"
        look["motion"] = motion.reduced ? "reduce" : "full"
        return look
    }
}
