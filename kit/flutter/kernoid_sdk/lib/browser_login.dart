// SPDX-License-Identifier: MIT
/// The browser's part of a login alone, for apps whose login protocol runs elsewhere – kernoid's own apps speak OpenID
/// Connect in Rust. Everyone else takes `AppLogin` of `package:kernoid_sdk/kernoid_sdk.dart`, which does all of it.
library;

import 'dart:async';

import 'src/platform/platform.dart';

/// One login in the system's browser (RFC 8252): ASWebAuthenticationSession on Apple's systems, the browser's tab over
/// the app on Android, the browser itself on Linux and Windows, where it comes back to a port of this machine.
///
/// [prepare] first, as only then is there a [redirectUri] to begin the login with; then [open]. What comes back is the
/// answer to this login and no other: the redirect URI is the same to the letter, and so is the `state`. PKCE and
/// redeeming the code are up to whoever speaks the protocol.
class BrowserLogin {
  final LoginWindow _window;
  final Uri _asked;
  bool _opened = false;

  BrowserLogin._(this._window, this._asked);

  /// Gets ready for a login that comes back to [redirectUri]: `<the app's scheme>:/…` where the system hands the app's
  /// scheme back to it, `http://127.0.0.1/…` or `http://[::1]/…` elsewhere. The system then picks a free port, at which
  /// the app listens from now on: [open] or [close] has to follow.
  ///
  /// [doneMessage]: what the page says that the browser is left with on Linux and Windows. [openBrowser]: how to open a
  /// page there, in place of the system's way.
  static Future<BrowserLogin> prepare(
    Uri redirectUri, {
    String doneMessage = 'You are logged in. You can close this page and go back to the app.',
    Future<void> Function(Uri url)? openBrowser,
  }) async {
    // Never a name: `localhost` may lead elsewhere (RFC 8252, 8.3).
    if (redirectUri.isScheme('http') && (!_loopback.contains(redirectUri.host) || redirectUri.hasPort)) {
      throw ArgumentError.value('$redirectUri', 'redirectUri', 'http://127.0.0.1/… or http://[::1]/…, without a port');
    }
    if (redirectUri.hasQuery || redirectUri.hasFragment || redirectUri.userInfo.isNotEmpty) {
      throw ArgumentError.value('$redirectUri', 'redirectUri', 'an address alone');
    }
    final options = LoginWindowOptions(private: false, doneMessage: doneMessage, openBrowser: openBrowser);
    return BrowserLogin._(await platform.window(redirectUri, options), redirectUri);
  }

  static const _loopback = {'127.0.0.1', '::1'};

  /// Where the browser comes back, with the port: what the login has to name as its `redirect_uri`.
  Uri get redirectUri => _window.redirectUri;

  /// Shows the login at [url] and returns the callback, or null if the person closed the window or [close] was called.
  /// Everything is over after that, also after [timeLimit], with a [TimeoutException].
  ///
  /// Throws a [BrowserLoginException] if [url] is not a login that comes back to [redirectUri], or if something else
  /// than its answer came back. No message holds an address: they carry the login's secrets.
  Future<Uri?> open(Uri url, {Duration timeLimit = const Duration(minutes: 10)}) async {
    if (_opened) throw StateError('a login is opened once');
    _opened = true;
    try {
      final state = _only(url, 'state');
      if (!(url.isScheme('https') || url.isScheme('http')) || url.host.isEmpty) {
        throw const BrowserLoginException('the login is no page of the web');
      }
      if (state == null || state.isEmpty) throw const BrowserLoginException('the login has no state');
      if (_only(url, 'redirect_uri') != '$redirectUri') {
        throw const BrowserLoginException('the login comes back to another address');
      }
      const other = BrowserLoginException('something else than this login came back');
      final Uri? callback;
      try {
        callback = await withoutAddress(
          () => _window.open(url),
          instead: const BrowserLoginException('the browser could not be opened'),
        ).timeout(timeLimit, onTimeout: () => throw TimeoutException('the login took too long', timeLimit));
      } on FormatException {
        throw other;
      }
      if (callback == null) return null;
      if (!_isAnswer(callback, state)) throw other;
      return callback;
    } finally {
      await _window.close();
    }
  }

  /// Gives up: an [open] that waits returns null, and nothing listens any more.
  Future<void> close() => _window.close();

  bool _isAnswer(Uri callback, String state) =>
      callback.scheme == redirectUri.scheme &&
      callback.userInfo.isEmpty &&
      callback.hasAuthority == redirectUri.hasAuthority &&
      callback.host == redirectUri.host &&
      callback.port == redirectUri.port &&
      callback.path == redirectUri.path &&
      _only(callback, 'state') == state &&
      // Two values for one name: whoever reads it next may take the other one.
      callback.queryParametersAll.values.every((values) => values.length == 1);

  /// The value of a parameter given once; null for one that is missing or given twice.
  static String? _only(Uri uri, String name) {
    try {
      return switch (uri.queryParametersAll[name]) {
        [final value] => value,
        _ => null,
      };
    } on FormatException {
      return null;
    } on ArgumentError {
      return null;
    }
  }

  @override
  String toString() => 'BrowserLogin($_asked)';
}

/// A login in the browser that did not come to an answer, for another reason than the person closing it.
class BrowserLoginException implements Exception {
  /// Why, without any address.
  final String message;

  /// Fails with [message].
  const BrowserLoginException(this.message);

  @override
  String toString() => message;
}
