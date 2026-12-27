// swift-tools-version: 5.9
// SPDX-License-Identifier: MIT
// The platform code for macOS with the Swift Package Manager.

import PackageDescription

let package = Package(
    name: "kernoid_shell",
    platforms: [
        .macOS("12.0")
    ],
    products: [
        .library(name: "kernoid-shell", targets: ["kernoid_shell"])
    ],
    dependencies: [
        .package(name: "FlutterFramework", path: "../FlutterFramework")
    ],
    targets: [
        .target(
            name: "kernoid_shell",
            dependencies: [
                .product(name: "FlutterFramework", package: "FlutterFramework")
            ]
        )
    ]
)
