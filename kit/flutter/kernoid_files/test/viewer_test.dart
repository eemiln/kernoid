// SPDX-License-Identifier: MIT
import 'dart:math';

import 'package:flutter_test/flutter_test.dart';
import 'package:kernoid_files/viewer.dart';

void main() {
  test('the viewer shows text, pictures and PDFs, and hands the rest on', () {
    expect(viewKindOf('text/plain', 'a.txt'), ViewKind.text);
    expect(viewKindOf('text/markdown; charset=utf-8', 'a.md'), ViewKind.text);
    expect(viewKindOf('application/json', 'a'), ViewKind.text);
    expect(viewKindOf(null, 'notes.md'), ViewKind.text);
    expect(viewKindOf('application/octet-stream', 'config.toml'), ViewKind.text);
    // HTML is not shown as text, nor run: it goes to another app.
    expect(viewKindOf('text/html', 'page.html'), ViewKind.other);
    expect(viewKindOf('image/png', 'a.png'), ViewKind.image);
    expect(viewKindOf(null, 'photo.JPG'), ViewKind.image);
    expect(viewKindOf('image/svg+xml', 'logo.svg'), ViewKind.other);
    expect(viewKindOf('application/pdf', 'a'), ViewKind.pdf);
    expect(viewKindOf(null, 'Handbuch.PDF'), ViewKind.pdf);
    expect(viewKindOf('video/mp4', 'a.mp4'), ViewKind.other);
    expect(viewKindOf('audio/mpeg', 'a.mp3'), ViewKind.other);
    expect(viewKindOf(null, 'archive'), ViewKind.other);
  });

  test('what a desktop would run is known by its name, however that is written', () {
    for (final name in [
      'setup.exe', 'Invoice.pdf.exe', 'run.BAT', 'shortcut.lnk', 'macro.js', 'install.command', 'site.webloc', //
      'tool.desktop', 'image.dmg', 'trick.exe.', 'trick.exe ', r'trick.exe::$DATA',
    ]) {
      expect(isProgram(name), isTrue, reason: name);
    }
    for (final name in ['Invoice.pdf', 'exe', 'letter.docx', 'film.mp4', 'page.html', 'my.exe.txt', 'archive.zip']) {
      expect(isProgram(name), isFalse, reason: name);
    }
  });

  test('a long name takes time in proportion to its length', () {
    int time(int length) {
      final name = '${'.' * length}x';
      final watch = Stopwatch()..start();
      isProgram(name);
      return watch.elapsedMicroseconds;
    }

    // A machine that is busy may get in the way of one measurement, not of all of them.
    var factor = double.infinity;
    for (var i = 0; i < 12 && factor >= 24; i++) {
      final small = time(10000);
      final large = time(80000);
      factor = min(factor, large / max(small, 200));
    }
    expect(factor, lessThan(24));
  });
}
