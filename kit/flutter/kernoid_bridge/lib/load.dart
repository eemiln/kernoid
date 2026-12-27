// SPDX-License-Identifier: MIT
import 'dart:ffi';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';

import 'src/rust/frb_generated.dart';

/// What a program's library exports to register its part (`kernoid_bridge::program::register`) – called once, when
/// the library is loaded.
const programsSymbol = 'kernoid_programs';

/// Loads the Rust side (KPR 0008, 21): kernoid's own library `kernoid_bridge`, or – in a program's app, whose one native
/// library is its own crate on `kernoid_bridge` – the library named `library`, whose part registers itself through
/// [programsSymbol].
///
/// The library is the one the build hook of `kernoid_native`, or of the program's package, handed to Flutter
/// (`build.dart`). Flutter puts it beside the app's other libraries, on iOS and macOS as a framework of its name.
Future<void> loadKernoid({String? library}) async {
  final defaults = RustLib.kDefaultExternalLibraryLoaderConfig;
  final name = library ?? defaults.stem;
  if (Platform.isIOS || Platform.isMacOS) return loadKernoidFrom(ExternalLibrary.open('$name.framework/$name'));
  await loadKernoidFrom(
    await loadExternalLibrary(
      ExternalLibraryLoaderConfig(
        stem: name,
        ioDirectory: defaults.ioDirectory,
        webPrefix: defaults.webPrefix,
        wasmBindgenName: defaults.wasmBindgenName,
      ),
    ),
  );
}

/// [loadKernoid] from a library already opened.
@visibleForTesting
Future<void> loadKernoidFrom(ExternalLibrary library) async {
  await RustLib.init(externalLibrary: library);
  final native = library.ffiDynamicLibrary;
  if (native.providesSymbol(programsSymbol)) {
    native.lookupFunction<Void Function(), void Function()>(programsSymbol)();
  }
}
