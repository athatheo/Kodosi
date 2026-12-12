// swift-tools-version: 6.4

import PackageDescription

let swiftSettings: [SwiftSetting] = [
    .swiftLanguageMode(.v6),
    .enableUpcomingFeature("ExistentialAny"),
    .treatAllWarnings(as: .error),
]

let package = Package(
    name: "KodosiListen",
    platforms: [
        .macOS("26.0"),
    ],
    products: [
        .library(name: "KodosiListen", targets: ["KodosiListen"]),
    ],
    dependencies: [
        .package(path: "../../apple"),
        // Without the text-normalization trait the library links no Rust code of its own, which
        // would collide with Kodosi's runtime in one app.
        .package(url: "https://github.com/FluidInference/FluidAudio", exact: "0.18.6", traits: ["Diarizer"]),
    ],
    targets: [
        .target(
            name: "KodosiListen",
            dependencies: [
                .product(name: "FluidAudio", package: "FluidAudio"),
                .product(name: "KodosiAudio", package: "apple"),
            ],
            swiftSettings: swiftSettings,
        ),
        .testTarget(
            name: "KodosiListenTests",
            dependencies: ["KodosiListen"],
            swiftSettings: swiftSettings,
        ),
    ],
)
