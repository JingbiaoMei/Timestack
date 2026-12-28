// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "TimestackKit",
    platforms: [.iOS(.v17), .macOS(.v14)],
    products: [.library(name: "TimestackKit", targets: ["TimestackKit"])],
    targets: [
        .systemLibrary(name: "CTimestack"),
        .target(name: "TimestackKit", dependencies: ["CTimestack"]),
        .testTarget(name: "TimestackKitTests", dependencies: ["TimestackKit"])
    ]
)
