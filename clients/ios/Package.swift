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
    name: "KodosiMobileCore",
    defaultLocalization: "en",
    platforms: [
        .iOS("26.0"),
    ],
    products: [
        .library(name: "KodosiMobileCore", targets: ["KodosiMobileCore"]),
    ],
    dependencies: [
        .package(path: "../apple"),
    ],
    targets: [
        .target(
            name: "KodosiMobileCore",
            dependencies: [
                .product(name: "KodosiKit", package: "apple"),
                .product(name: "KodosiBridge", package: "apple"),
                .product(name: "KodosiDesign", package: "apple"),
                .product(name: "KodosiTerminal", package: "apple"),
                .product(name: "KodosiTerminalSessions", package: "apple"),
            ],
            path: "Sources",
            swiftSettings: swiftSettings,
        ),
    ],
)
