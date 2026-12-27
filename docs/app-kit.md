---
title: App kit
nav_order: 8.75
permalink: /app-kit/
---

# The app kit

kernoid's apps, and the apps of other programs, are put together from Flutter packages in `kit/flutter/` (MIT). The
rules are in [KPR 0008](https://github.com/kernoid/kernoid/blob/main/kpr/0008-suite-and-building-blocks.md), 18 to 23;
this page shows how an app is built from the packages.

For an app of your own that only works with people's data there is the [Flutter SDK]({{ '/flutter/' | relative_url }}),
`kernoid_sdk`: Dart alone, from pub.dev. The kit is for apps that take over whole features of kernoid's app, with its
design, end-to-end encryption and Rust core; its packages come from git, at a release's tag. Of the SDK the kit
takes the login window alone.

## Packages

| Package | Holds |
|---|---|
| `kernoid_ui` | the design system: `KApp`, `KTheme`/`KTokens`, text input, dialogs, menus, pickers, controls; IBM Plex and Lucide |
| `kernoid_bridge` | the Rust crate `kernoid_bridge` (on the kit's crates) and the Dart code flutter_rust_bridge generates from it; a program's part (`program`); the core of the system file-manager integrations (`provider`). No native build |
| `kernoid_native` | builds the bridge's crate into kernoid's app with a build hook of Dart's (`hook/build.dart`), and Android's key store. No Dart in the app |
| `kernoid_l10n` | the shared strings of the kit, English and German, as `KernoidLocalizations` |
| `kernoid_shell` | the frame of an app: login (OpenID Connect, app passwords, kept login), the home with its side bar built from features, the account page, appearance, the inbox of notices, what the server offers, files dropped onto the window (`KFileDrop`), the window hidden when it is closed (`AppWindow`) |
| `kernoid_mail` | mail: folders, list, reading (HTML, end to end), writing |
| `kernoid_calendar` | calendars and events |
| `kernoid_tasks` | task lists, tasks with subtasks and repetitions, reminders while the app is open |
| `kernoid_contacts` | address books and contacts |
| `kernoid_files` | file stores, drives, sharing, links, versions, vaults, the viewer, folders kept in step with an icon in the menu bar meanwhile (`Tray`; its picture is the app's `assets/tray/tray.png`), the Dart side of the file-manager integrations |
| `kernoid_credentials` | digital credentials held on the device |

kernoid's app repository keeps only what belongs to one app bundle: `lib/main.dart` (which features, which brand),
the platform folders with their native parts (Apple File Provider extension, Android DocumentsProvider, Windows Cloud
Files registration, icons, entitlements), the integration tests, the release workflow and the changelog.

## An app is a list of features

```dart
abstract class KFeature {
  String get id;                                   // "mail"
  IconData get icon;
  String label(AppLocalizations l);
  bool offeredBy(Kernoid account);                 // from the JMAP session and GET /v1/services
  Widget page(Kernoid account);
  Widget? pageFor(Kernoid account, Notice notice) => null;  // what a notice of the inbox is about
}

void main() => runKernoidApp(
  features: [MailFeature(), CalendarFeature(), TasksFeature(), ContactsFeature(), FilesFeature()],
);
```

Where the server keeps notices (KPR 0019), the frame shows the account's inbox behind a bell and lets one choose by kind
how else one hears of them. A tap on a notice opens the page of the first feature that answers `pageFor`, otherwise the
notice's link in the browser.

A feature works on the server's data, on the device alone (`onDevice`), or both. `runKernoidApp(…, brand: KBrand(…))`
gives the app its name, tokens and word mark. A brand whose accent fills surfaces well but is hard to read as small text
sets `accentSmall` beside it, the colour of icons and labels in the accent.

An app with features on the device shows the login where the account would be. `runKernoidApp(…, offersLogin: false)`
puts the settings of the device (the appearance) there instead; `KernoidApp.signIn(context)` opens the login from a
place of the app's own.

## A program's own Rust

An app contains exactly one Rust library. A program's Rust is therefore built together with `kernoid_bridge`
(`kernoid_bridge::program`):

- kernoid's app uses `kernoid_bridge` as it is. A program's crate depends on `kernoid_bridge` and is built as the app's
  library; kernoid's generated symbols come with it (in both `cdylib` and `staticlib`).
- The program's crate implements `Program` – `call` answers bytes, `watch` sends bytes to a `Sink` – and exports
  `kernoid_programs`, a C function without arguments that registers it (`program::register("<name>", …)`).
- Dart calls it with `programCall`/`programWatch` before anyone signs in, and with `Kernoid.programCall`/
  `programWatch` for an account; then the program's Rust is handed the `Kernoid` of that login. The format of the bytes
  is the program's.
- `runKernoidApp(features: …, library: '<library>')` loads that library (`loadKernoid`): kernoid's `RustLib` from it –
  flutter_rust_bridge's content hash refuses a library built on another version of the bridge – then
  `kernoid_programs`, if present. kernoid's own app names no library.
- **Versions.** `kernoid_bridge` names its dependencies as a library does – minimum versions, the exact ones pinned in
  its `Cargo.lock` – so that a program needing newer versions of shared crates still resolves; only
  `flutter_rust_bridge` is exact, as the generated Dart needs. It names the kit's crates by version, so that a program
  taking `kernoid_bridge` from git and kit crates from crates.io gets each kit crate once. kernoid builds the bridge
  against the kit's paths through `[patch.crates-io]` in the bridge's own `Cargo.toml`, which applies only when the
  bridge's workspace is the root. A program needs no patch of its own.
- A program's crate takes `kernoid_bridge` from git at the tag of the release whose Dart packages the app uses.

**Dart code apart from the native build.** A package's build hook runs for every app that depends on the package. So
`kernoid_bridge` holds the crate and the generated Dart code and has no hook; `kernoid_native` builds the crate into
kernoid's app. kernoid's app depends on both; a program's app depends on `kernoid_bridge` and on a package of its own
that builds its crate – never on `kernoid_native`. The hook is one line, as `package:kernoid_bridge/build.dart` holds
what it does (`buildRustLibrary`): cargo builds the crate as a dynamic library, with the Rust its `rust-toolchain.toml`
names, always optimised, and Flutter puts it into the app and signs it with the app. `loadKernoid` opens it by its name
– on iOS and macOS as the framework Flutter makes of it.

What an app has to know about the hook:

- **Processors.** It builds for arm64 on macOS, iOS and Android, for x64 and arm64 on Linux and for x64 on Windows, and
  stops at others, which Flutter asks for unless the app leaves them out: `ARCHS = arm64` in `macos/Runner/Configs/`,
  `EXCLUDED_ARCHS[sdk=iphonesimulator*] = i386 x86_64` in `ios/Flutter/Debug.xcconfig` and `Release.xcconfig`, and
  `flutter build apk --target-platform android-arm64`.
- **Environment.** Dart hands a hook only some variables: among them `PATH`, `HOME` and those that begin with `CARGO_` or
  `RUSTUP_` – not `RUSTFLAGS`, `CC` or `CFLAGS`. Flags for Rust, such as `--remap-path-prefix` in a release, go into
  `CARGO_ENCODED_RUSTFLAGS`, separated by the character U+001F.
- **Place.** cargo's target folder is `.dart_tool/hooks_runner/shared/<package>/build/cargo` in the app: what a cache in
  CI has to keep.
- **No CocoaPods, no WebKitGTK.** Every plugin of the kit is a Swift package; an app whose other plugins are, too, needs
  no Podfile. On Linux `libgtk-3-dev` is enough.

## Building from two repositories

- **Releases:** kernoid's app depends on the packages by git – this repository at a release tag, with `path:
  kit/flutter/<package>`. kernoid and its app are released together, in one version. The bridge depends on the kit's
  crates by path inside this repository.
- **Development:** a `pubspec_overrides.yaml` in the app repository (not tracked) points every package at a checkout
  of this repository.
- **CI:** this repository checks the packages (`dart format`, `flutter analyze`, `flutter test`, the bridge's Rust
  checks and its generated code); the app repository checks out this repository at `KERNOID_REF` and builds the apps.
