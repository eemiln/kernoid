// SPDX-License-Identifier: MIT
import 'package:flutter_test/flutter_test.dart';
import 'package:kernoid_bridge/src/one_at_a_time.dart';

void main() {
  test('asked many times at once, it runs once and once more', () async {
    var (runs, now, most) = (0, 0, 0);
    final work = OneAtATime(() async {
      runs++;
      most = ++now > most ? now : most;
      await Future<void>.delayed(const Duration(milliseconds: 5));
      now--;
    });
    final first = work();
    await Future<void>.delayed(const Duration(milliseconds: 1));
    await Future.wait([first, for (var i = 0; i < 9; i++) work()]);
    expect((runs, most), (2, 1));
    await work();
    expect(runs, 3);
  });

  test('what fails can be asked for again', () async {
    var runs = 0;
    final work = OneAtATime(() async => runs++ == 0 ? throw StateError('no') : null);
    await expectLater(work(), throwsStateError);
    await work();
    expect(runs, 2);
  });
}
