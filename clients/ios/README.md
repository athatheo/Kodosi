# Kodosi for iPhone and iPad

Native iOS app for monitoring and controlling remote sessions and projects. It embeds the viewer
build of the Rust runtime and Ghostty's terminal view, sharing core Swift code with macOS via the
[shared Swift package](../apple/Package.swift).

## Build and run

In addition to the [shared toolchains](../../docs/DEVELOPMENT.md#toolchains), you need Xcode
27.2+ with the iOS simulator and the pinned Rust toolchain with iOS targets installed
(`rustup target add aarch64-apple-ios aarch64-apple-ios-sim`). The first build installs pinned SwiftLint, SwiftFormat, and
XcodeGen versions (from [Tools.env](../apple/Tools.env)) into `clients/apple/.tools/`.

```sh
clients/ios/scripts/build.sh
```

Then run the `KodosiMobile` scheme in Xcode. Debug builds target a
[local backend](../../docs/DEVELOPMENT.md#local-backend--isolated-validation) at `127.0.0.1:5180` with the
disposable Keycloak from `server/sign-in/keycloak.sh` at `localhost:8284` (override via
`KODOSI__AUTH__ISSUER`). Note that the iOS Simulator can reach loopback addresses, while a
physical device cannot.

## Checks and distribution

Run `clients/ios/scripts/lint.sh` for Swift formatting, SwiftLint, and icons, `clients/ios/scripts/test.sh` for unit tests (runs against a lightweight Rust-less test host on `KODOSI_IOS_SIMULATOR`), `clients/ios/scripts/build.sh --check-strings` to compile for the iOS simulator and verify string catalogs, and `clients/ios/scripts/build.sh device` to build the Release app for devices.

Device builds require the App IDs `com.kodosi.mobile` and `com.kodosi.mobile.notifications` with
Push Notifications enabled and the App Group `group.com.kodosi.mobile`. The share extension’s
App ID `com.kodosi.mobile.share` needs the same App Group. The lock-screen talk extension uses
`com.kodosi.mobile.talk`. All these targets use automatic signing. App Store Connect accepts each
build number for a version only once; set `KODOSI_BUILD` (defaults to `1`) and increment it when
re-uploading the same version. Update [PrivacyInfo.xcprivacy](Resources/PrivacyInfo.xcprivacy)
whenever the app starts using a new
[required reason API](https://developer.apple.com/documentation/bundleresources/describing-use-of-required-reason-api)
or sending new categories of data to the server.
