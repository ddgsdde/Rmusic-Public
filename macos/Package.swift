// swift-tools-version: 6.2
import PackageDescription
let package = Package(
    name: "RMusicMac",
    platforms: [.macOS("27.0")],
    products: [
        .executable(name: "RMusicDesktop", targets: ["RMusicDesktop"]),
        .executable(name: "RMusicBridge", targets: ["RMusicBridge"])
    ],
    targets: [
        .target(name: "RMusicKit"),
        .executableTarget(name: "RMusicDesktop", dependencies: ["RMusicKit"]),
        .executableTarget(name: "RMusicBridge", dependencies: ["RMusicKit"]),
        .testTarget(name: "RMusicKitTests", dependencies: ["RMusicKit"])
    ]
)
