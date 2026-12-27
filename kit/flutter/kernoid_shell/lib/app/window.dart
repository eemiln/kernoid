// SPDX-License-Identifier: MIT
import 'dart:ui' show AppExitResponse, AppExitType;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

const _channel = MethodChannel('dev.kernoid.kernoid_shell/window');

Future<void> _ask(String what, [Object? argument]) async {
  try {
    await _channel.invokeMethod<void>(what, argument);
  } on PlatformException {
    // The person finds the window by themselves.
  } on MissingPluginException {
    // A test, or an app without the plugin's part for its system.
  }
}

/// Brings the app's window to the front, on Linux and Windows: after a login the browser lies over it. Elsewhere the
/// system does so itself. A desktop may only mark the window as one that wants attention.
Future<void> bringToFront() async {
  if (defaultTargetPlatform != TargetPlatform.linux && defaultTargetPlatform != TargetPlatform.windows) return;
  await _ask('front');
}

/// The app's window on desktops, for an app that goes on without it: with an icon in the menu bar.
abstract final class AppWindow {
  static _LinuxClose? _linux;

  /// Shows the window, hidden or not, in front of the others.
  static Future<void> show() => _ask('front');

  /// Whether closing the window only hides it, until [show]; the app ends with [quit] – or as macOS ends an app, with ⌘Q.
  ///
  /// [reachable] says when the window is closed whether there is something to show it again with; a desktop on Linux may
  /// have no place for icons, and there the window is minimised instead.
  static Future<void> hideOnClose(bool on, {bool Function()? reachable}) async {
    if (defaultTargetPlatform != TargetPlatform.linux) return _ask('hideOnClose', on);
    // On Linux Flutter takes the closing of the window itself and asks the app whether to end. On macOS it asks so for
    // every end of the app, and on Windows not while the icon has a window of its own.
    final before = _linux;
    if (before != null) WidgetsBinding.instance.removeObserver(before);
    _linux = on ? _LinuxClose(reachable ?? () => true) : null;
    if (_linux case final now?) WidgetsBinding.instance.addObserver(now);
  }

  /// Ends the app, whatever [hideOnClose] says.
  static Future<void> quit() async {
    await ServicesBinding.instance.exitApplication(AppExitType.required);
  }
}

class _LinuxClose with WidgetsBindingObserver {
  _LinuxClose(this.reachable);

  final bool Function() reachable;

  @override
  Future<AppExitResponse> didRequestAppExit() async {
    await _ask(reachable() ? 'hide' : 'minimise');
    return AppExitResponse.cancel;
  }
}
