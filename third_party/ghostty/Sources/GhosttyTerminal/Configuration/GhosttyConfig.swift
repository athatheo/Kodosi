import Foundation
import GhosttyKit
import os

final class GhosttyConfig {
    private static let logger = Logger(subsystem: Bundle.main.bundleIdentifier ?? "com.kodosi", category: "terminal")
    let rawValue: ghostty_config_t
    let contents: String

    init?(_ contents: String) {
        guard let config = ghostty_config_new() else {
            Self.logger.error("Could not allocate a Ghostty configuration")
            return nil
        }
        rawValue = config
        self.contents = contents
        let file = FileManager.default.temporaryDirectory.appending(path: "ghostty-config-\(UUID().uuidString).conf")
        do {
            try Data(contents.utf8).write(to: file, options: .withoutOverwriting)
        } catch {
            Self.logger.error("Could not write Ghostty configuration: \(error)")
            return nil
        }
        defer { try? FileManager.default.removeItem(at: file) }
        ghostty_config_load_file(config, file.path)
        ghostty_config_finalize(config)
        let count = ghostty_config_diagnostics_count(config)
        guard count == 0 else {
            for index in 0 ..< count {
                let message = String(cString: ghostty_config_get_diagnostic(config, index).message)
                Self.logger.warning("Invalid Ghostty configuration: \(message)")
            }
            return nil
        }
    }

    deinit {
        ghostty_config_free(rawValue)
    }
}
