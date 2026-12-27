// SPDX-License-Identifier: MIT
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

const _channel = MethodChannel('dev.kernoid.kernoid_shell/window');

/// Brings the app's window to the front, on Linux and Windows: after a login the browser lies over it. Elsewhere the
/// system does so itself. A desktop may only mark the window as one that wants attention.
Future<void> bringToFront() async {
  if (defaultTargetPlatform != TargetPlatform.linux && defaultTargetPlatform != TargetPlatform.windows) return;
  try {
    await _channel.invokeMethod<void>('front');
  } on PlatformException {
    // The person finds the window by themselves.
  } on MissingPluginException {
    // A test, or an app without the plugin's part for its system.
  }
}
