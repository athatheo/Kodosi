// swift-tools-version: 6.4

import PackageDescription

let audioSettings: [SwiftSetting] = [
    .swiftLanguageMode(.v6),
    .enableUpcomingFeature("ExistentialAny"),
    .treatAllWarnings(as: .error),
]

let swiftSettings: [SwiftSetting] = audioSettings + [
    .defaultIsolation(MainActor.self),
    .enableUpcomingFeature("MemberImportVisibility"),
    .enableUpcomingFeature("NonisolatedNonsendingByDefault"),
    .enableUpcomingFeature("InferIsolatedConformances"),
    .enableUpcomingFeature("ImmutableWeakCaptures"),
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
        // FluidAudio text normalization would link a second Rust runtime into the app.
        .package(url: "https://github.com/FluidInference/FluidAudio", exact: "0.18.7", traits: ["Diarizer"]),
    ],
    targets: [
        .target(
            name: "KodosiListen",
            dependencies: [
                .product(name: "FluidAudio", package: "FluidAudio"),
                .product(name: "KodosiAudio", package: "apple"),
            ],
            path: "Listen/Sources/KodosiListen",
            swiftSettings: audioSettings,
        ),
        .testTarget(
            name: "KodosiListenTests",
            dependencies: ["KodosiListen"],
            path: "Listen/Tests/KodosiListenTests",
            swiftSettings: audioSettings,
        ),
        .target(
            name: "KodosiDesktopCore",
            dependencies: [
                "KodosiListen",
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
