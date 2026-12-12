// swift-tools-version: 6.4

import PackageDescription

let swiftSettings: [SwiftSetting] = [
    .swiftLanguageMode(.v6),
    .enableUpcomingFeature("MemberImportVisibility"),
    .enableUpcomingFeature("NonisolatedNonsendingByDefault"),
    .enableUpcomingFeature("InferIsolatedConformances"),
    .enableUpcomingFeature("ExistentialAny"),
    .enableUpcomingFeature("ImmutableWeakCaptures"),
    .treatAllWarnings(as: .error),
]

let package = Package(
    name: "KodosiApple",
    defaultLocalization: "en",
    platforms: [
        .macOS("26.0"),
        .iOS("26.0"),
    ],
    products: [
        .library(name: "KodosiKit", targets: ["KodosiKit"]),
        .library(name: "KodosiAudio", targets: ["KodosiAudio"]),
        .library(name: "KodosiBridge", targets: ["KodosiBridge"]),
        .library(name: "KodosiDesign", targets: ["KodosiDesign"]),
        .library(name: "KodosiLinks", targets: ["KodosiLinks"]),
        .library(name: "KodosiTerminal", targets: ["KodosiTerminal"]),
        .library(name: "KodosiTerminalSessions", targets: ["KodosiTerminalSessions"]),
    ],
    dependencies: [
        .package(path: "../../third_party/ghostty"),
    ],
    targets: [
        .target(name: "KodosiAudio", swiftSettings: swiftSettings),
        .systemLibrary(name: "KodosiKit", path: "Sources/KodosiKit"),
        .target(
            name: "KodosiBridge",
            dependencies: ["KodosiKit"],
            resources: [.process("Resources")],
            swiftSettings: swiftSettings,
        ),
        .target(
            name: "KodosiLinks",
            dependencies: ["KodosiKit"],
            resources: [.process("Resources")],
            swiftSettings: swiftSettings,
        ),
        .target(
            name: "KodosiDesign",
            dependencies: ["KodosiAudio", "KodosiBridge", "KodosiLinks"],
            resources: [.process("Resources")],
            swiftSettings: swiftSettings,
        ),
        .target(
            name: "KodosiTerminal",
            dependencies: [
                "KodosiKit",
                "KodosiLinks",
                .product(name: "GhosttyTerminal", package: "ghostty"),
            ],
            resources: [.process("Resources")],
            swiftSettings: swiftSettings,
        ),
        .target(
            name: "KodosiTerminalSessions",
            dependencies: ["KodosiKit", "KodosiBridge", "KodosiTerminal"],
            resources: [.process("Resources")],
            swiftSettings: swiftSettings,
        ),
        .testTarget(
            name: "KodosiTerminalTests",
            dependencies: [
                "KodosiTerminal",
                "KodosiLinks",
                .product(name: "GhosttyTerminal", package: "ghostty"),
            ],
            swiftSettings: swiftSettings,
            linkerSettings: [
                .unsafeFlags(["-Xlinker", "-undefined", "-Xlinker", "dynamic_lookup"]),
            ],
        ),
        .testTarget(
            name: "KodosiBridgeTests",
            dependencies: ["KodosiAudio", "KodosiBridge", "KodosiDesign", "KodosiKit", "KodosiLinks", "KodosiTerminalSessions"],
            swiftSettings: swiftSettings,
            linkerSettings: [
                .unsafeFlags(["-Xlinker", "-undefined", "-Xlinker", "dynamic_lookup"]),
            ],
        ),
        .testTarget(
            name: "KodosiLinksTests",
            dependencies: ["KodosiLinks"],
            swiftSettings: swiftSettings,
            linkerSettings: [
                .unsafeFlags(["-Xlinker", "-undefined", "-Xlinker", "dynamic_lookup"]),
            ],
        ),
    ],
)
