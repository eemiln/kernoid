// SPDX-License-Identifier: MIT
import 'package:flutter_test/flutter_test.dart';
import 'package:kernoid_bridge/kernoid_bridge.dart';
import 'package:kernoid_files/explorer_files.dart';
import 'package:kernoid_files/space_vault.dart';

/// A login that tells what became of it.
class _Login implements Kernoid {
  _Login(this.username, {this.kept = 'kept', this.offline = false});

  @override
  final String username;
  final String? kept;
  final bool offline;
  final done = <String>[];

  @override
  String get server => 'https://kernoid.example';
  @override
  Future<void> signOut() async {
    done.add('signOut');
    if (offline) throw StateError('offline');
  }

  @override
  String? keptLogin() {
    done.add('keptLogin');
    return kept;
  }

  @override
  void dispose() => done.add('dispose');
  @override
  void giveShellVaults({required String directory, required List<int> key}) => done.add('vaults');
  @override
  void shareVaultsWithShell({required String directory, required List<int> key}) => done.add('share');
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

final _another = throwsA(
  isA<StateError>().having((e) => e.message, 'message', 'signed in as mallory@example.org, not as alice@example.org'),
);

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('Explorer gets no vaults and no login of somebody else', () async {
    final account = _Login('alice@example.org');
    final shell = _Login('mallory@example.org');
    await expectLater(ExplorerFiles(account).setUp(shell), _another);
    expect(shell.done, ['signOut', 'dispose']);
    expect(account.done, isEmpty);
  });

  test('a login of somebody else is ended, also when that cannot be told', () async {
    final shell = _Login('mallory@example.org', offline: true);
    await expectLater(
      loginForShell(_Login('alice@example.org'), shell, handVaults: (_, _) async => fail('handed over')),
      _another,
    );
    expect(shell.done, ['signOut', 'dispose']);
  });

  test('one of the same person is handed its vaults and let go of', () async {
    final account = _Login('alice@example.org');
    final shell = _Login('Alice@Example.org');
    final handed = <Object>[];
    expect(await loginForShell(account, shell, handVaults: (a, s) async => handed.addAll([a, s])), 'kept');
    expect(handed, [account, shell]);
    expect(shell.done, ['keptLogin', 'dispose']);

    final empty = _Login('alice@example.org', kept: null);
    await expectLater(loginForShell(account, empty, handVaults: (_, _) async {}), throwsStateError);
    expect(empty.done, ['keptLogin', 'dispose']);
  });
}
