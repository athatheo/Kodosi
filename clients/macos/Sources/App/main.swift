import AppKit
import Foundation
import KodosiKit
import SwiftUI

let cliStatus = UnsafeRawPointer(CommandLine.unsafeArgv).withMemoryRebound(
    to: UnsafePointer<CChar>?.self, capacity: Int(CommandLine.argc),
) { arguments in
    kodosi_cli_main(CommandLine.argc, arguments)
}

if cliStatus != KODOSI_CLI_NOT_INVOKED {
    exit(cliStatus)
}

if ProcessInfo.processInfo.environment[RuntimeStorageBootstrap.xctestEnvironmentKey] != nil {
    struct XCTestHostApp: App {
        var body: some Scene {
            Settings { EmptyView() }
        }
    }
    XCTestHostApp.main()
} else {
    KodosiDesktopApp.main()
}
