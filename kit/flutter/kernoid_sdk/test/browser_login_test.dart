// SPDX-License-Identifier: MIT
// The browser's part of a login: what may come back, from where, and for how long.
@TestOn('vm')
library;

import 'dart:async';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kernoid_sdk/browser_login.dart';

/// A login's page as a server names it.
Uri _page(Object redirectUri, {String? state = 's3cret'}) => Uri.https('id.example', '/authorize', {
  'client_id': 'kernoid',
  'redirect_uri': '$redirectUri',
  'state': ?state,
  'code_challenge': 'c',
  'code_challenge_method': 'S256',
});

/// What a browser asks for, and the status it gets.
Future<int> _get(Uri url, {String method = 'GET'}) async {
  final client = HttpClient();
  try {
    final response = await (await client.openUrl(method, url)).close();
    await response.drain<void>();
    return response.statusCode;
  } finally {
    client.close(force: true);
  }
}

Matcher _fails(String message) => throwsA(
  isA<BrowserLoginException>()
      .having((e) => '$e', 'message', message)
      .having((e) => '$e', 'secrets', isNot(contains('s3cret'))),
);

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  // Real requests, to this machine alone: the binding would answer them itself.
  HttpOverrides.global = null;

  group('by a port of this machine', () {
    final address = Uri.parse('http://127.0.0.1/oauth');

    test('only the answer to this login is let in, and then nothing listens any more', () async {
      final statuses = <int>[];
      late Uri answer;
      final login = await BrowserLogin.prepare(
        address,
        openBrowser: (url) async {
          final back = Uri.parse(url.queryParameters['redirect_uri']!);
          answer = back.replace(queryParameters: {'code': 'c0de', 'state': 's3cret'});
          for (final wrong in [
            back,
            back.replace(queryParameters: {'code': 'x'}),
            back.replace(queryParameters: {'code': 'x', 'state': 'other'}),
            answer.replace(path: '/oauth/'),
            answer.replace(path: '/'),
          ]) {
            statuses.add(await _get(wrong));
          }
          statuses.add(await _get(answer, method: 'POST'));
          statuses.add(await _get(answer));
        },
      );
      expect(login.redirectUri.host, '127.0.0.1');
      expect(login.redirectUri.port, greaterThan(1023));
      expect(await login.open(_page(login.redirectUri)), answer);
      expect(statuses, [404, 404, 404, 404, 404, 404, 200]);
      await expectLater(_get(answer), throwsA(isA<SocketException>()));
      expect('$login', isNot(contains('${login.redirectUri.port}')));
    });

    test('it is reached from this machine alone, at another port each time', () async {
      final ports = <int>{};
      for (var i = 0; i < 4; i++) {
        final login = await BrowserLogin.prepare(address);
        ports.add(login.redirectUri.port);
        // The other loopback address is not bound, so neither is every address of the machine.
        await expectLater(
          Socket.connect(InternetAddress.loopbackIPv6, login.redirectUri.port),
          throwsA(isA<SocketException>()),
        );
        await login.close();
      }
      expect(ports.length, greaterThan(1));
    });

    test('nobody comes back: it ends by itself, or when the app gives up', () async {
      final slow = await BrowserLogin.prepare(address, openBrowser: (_) async {});
      await expectLater(
        slow.open(_page(slow.redirectUri), timeLimit: const Duration(milliseconds: 50)),
        throwsA(isA<TimeoutException>().having((e) => '$e', 'message', isNot(contains('s3cret')))),
      );
      await expectLater(_get(slow.redirectUri), throwsA(isA<SocketException>()));

      final given = await BrowserLogin.prepare(address, openBrowser: (_) async {});
      final answer = given.open(_page(given.redirectUri));
      await given.close();
      expect(await answer, isNull);
      expect(() => given.open(_page(given.redirectUri)), throwsStateError);
    });

    test('a browser started for the login may stay open; one that is not there is said', () async {
      final login = await BrowserLogin.prepare(
        address,
        openBrowser: (url) async {
          await _get(_accepted(url));
          await Completer<void>().future;
        },
      );
      expect((await login.open(_page(login.redirectUri)))?.queryParameters['code'], 'c0de');

      final none = await BrowserLogin.prepare(address, openBrowser: (_) async => throw const OSError('no browser'));
      await expectLater(none.open(_page(none.redirectUri)), throwsA(isA<OSError>()));
      await expectLater(_get(none.redirectUri), throwsA(isA<SocketException>()));
    });

    test('no other address is listened at', () async {
      for (final wrong in [
        'http://localhost/oauth',
        'http://0.0.0.0/oauth',
        'http://192.0.2.1/oauth',
        'http://127.0.0.1:8080/oauth',
        'http://user@127.0.0.1/oauth',
        'http://127.0.0.1/oauth?a=b',
        'http://127.0.0.1/oauth#a',
      ]) {
        await expectLater(BrowserLogin.prepare(Uri.parse(wrong)), throwsArgumentError, reason: wrong);
      }
      await expectLater(BrowserLogin.prepare(Uri.parse('https://app.example/oauth')), throwsUnsupportedError);
    });

    test('no page is opened that is not a login coming back here', () async {
      Future<void> refuse(Uri Function(Uri redirectUri) page, String why) async {
        final login = await BrowserLogin.prepare(address, openBrowser: (_) async => fail('opened'));
        await expectLater(login.open(page(login.redirectUri)), _fails(why));
        await expectLater(_get(login.redirectUri), throwsA(isA<SocketException>()));
      }

      const elsewhere = 'the login comes back to another address';
      await refuse((back) => _page(back, state: null), 'the login has no state');
      await refuse((back) => _page(back, state: ''), 'the login has no state');
      await refuse((back) => Uri.parse('${_page(back)}&state=b'), 'the login has no state');
      await refuse((back) => _page(back.replace(path: '/other')), elsewhere);
      await refuse((back) => _page(back.replace(port: 1)), elsewhere);
      await refuse((back) => Uri.parse('${_page(back)}&redirect_uri=https://evil.example/'), elsewhere);
      await refuse((back) => _page(back).replace(scheme: 'file'), 'the login is no page of the web');
    });
  });

  group('by the app\'s own scheme', () {
    const channel = MethodChannel('dev.kernoid.sdk');
    final messenger = TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    final address = Uri.parse('org.example.app:/oauth');
    tearDown(() => messenger.setMockMethodCallHandler(channel, null));

    Future<Uri?> comes(String? callback) async {
      messenger.setMockMethodCallHandler(channel, (call) async {
        if (call.method != 'authenticate') return null;
        expect((call.arguments as Map)['scheme'], 'org.example.app');
        return callback;
      });
      return (await BrowserLogin.prepare(address)).open(_page(address));
    }

    test('the answer comes back as it is, also one that declines', () async {
      for (final answer in [
        'org.example.app:/oauth?code=c0de&state=s3cret&iss=https%3A%2F%2Fid.example',
        'org.example.app:/oauth?error=access_denied&state=s3cret',
      ]) {
        expect('${await comes(answer)}', answer);
      }
      expect(await comes(null), isNull);
    });

    test('nothing else is taken for it', () async {
      for (final wrong in [
        'org.example.app:/oauth?code=c0de&state=other',
        'org.example.app:/oauth?code=c0de',
        'org.example.app:/oauth?code=c0de&state=s3cret&state=other',
        'org.example.app:/other?code=c0de&state=s3cret',
        'org.example.app:/oauth/?code=c0de&state=s3cret',
        'org.example.app://host/oauth?code=c0de&state=s3cret',
        'org.example.app:///oauth?code=c0de&state=s3cret',
        'org.example.other:/oauth?code=c0de&state=s3cret',
        'org.example.app:/oauth?code=c0de&state=%zz',
      ]) {
        await expectLater(comes(wrong), _fails('something else than this login came back'), reason: wrong);
      }
    });

    test('after the time limit the window is closed', () async {
      final asked = <String>[];
      final forever = Completer<String?>();
      messenger.setMockMethodCallHandler(channel, (call) async {
        asked.add(call.method);
        if (call.method == 'authenticate') return forever.future;
        forever.complete(null);
        return null;
      });
      final login = await BrowserLogin.prepare(address);
      await expectLater(
        login.open(_page(address), timeLimit: const Duration(milliseconds: 20)),
        throwsA(isA<TimeoutException>()),
      );
      expect(asked, ['authenticate', 'cancel']);
    });
  }, skip: Platform.isLinux || Platform.isWindows ? 'the systems with a login window' : null);
}

/// The answer of a person who logged in at once.
Uri _accepted(Uri page) =>
    Uri.parse(page.queryParameters['redirect_uri']!)
        .replace(queryParameters: {'code': 'c0de', 'state': page.queryParameters['state']!});
