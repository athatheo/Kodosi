// swift-tools-version: 6.4

import PackageDescription

let swiftSettings: [SwiftSetting] = [
    .swiftLanguageMode(.v6),
    .defaultIsolation(MainActor.self),
    .enableUpcomingFeature("MemberImportVisibility"),
    .enableUpcomingFeature("NonisolatedNonsendingByDefault"),
    .enableUpcomingFeature("InferIsolatedConformances"),
    .enableUpcomingFeature("ExistentialAny"),
    .enableUpcomingFeature("ImmutableWeakCaptures"),
    .treatAllWarnings(as: .error),
]

let package = Package(
    name: "KodosiDesktopCore",
    defaultLocalization: "en",
    platforms: [
        .macOS("26.0"),
    ],
    products: [
        .library(name: "KodosiDesktopCore", targets: ["KodosiDesktopCore"]),
    ],
    dependencies: [
        .package(path: "../apple"),
    ],
    targets: [
        .target(
            name: "KodosiDesktopCore",
            dependencies: [
                .product(name: "KodosiKit", package: "apple"),
                .product(name: "KodosiBridge", package: "apple"),
                .product(name: "KodosiDesign", package: "apple"),
                .product(name: "KodosiLinks", package: "apple"),
                .product(name: "KodosiTerminal", package: "apple"),
                .product(name: "KodosiTerminalSessions", package: "apple"),
            ],
            path: "Sources",
            swiftSettings: swiftSettings,
        ),
        .testTarget(
            name: "KodosiDesktopTests",
            dependencies: [
                "KodosiDesktopCore",
                .product(name: "KodosiKit", package: "apple"),
                .product(name: "KodosiBridge", package: "apple"),
                .product(name: "KodosiDesign", package: "apple"),
                .product(name: "KodosiTerminal", package: "apple"),
                .product(name: "KodosiTerminalSessions", package: "apple"),
            ],
            path: "Tests",
            swiftSettings: swiftSettings,
            linkerSettings: [
                .unsafeFlags(["-Xlinker", "-undefined", "-Xlinker", "dynamic_lookup"]),
            ],
        ),
    ],
)
