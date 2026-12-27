// SPDX-License-Identifier: MIT
import 'package:flutter_test/flutter_test.dart';
import 'package:kernoid_files/pdf_view.dart';

void main() {
  test('only the pages that reach into the view are drawn', () {
    // Three pages of 100, 16 apart, and where the last one ends.
    const tops = [16.0, 132.0, 248.0, 364.0];
    expect(pagesBetween(tops, -50, 10), (0, 0));
    expect(pagesBetween(tops, -50, 50), (0, 1));
    expect(pagesBetween(tops, 0, 1000), (0, 3));
    expect(pagesBetween(tops, 140, 200), (1, 2));
    expect(pagesBetween(tops, 140, 248), (1, 3));
    expect(pagesBetween(tops, 300, 5000), (2, 3));
  });

  test('of many pages few are drawn', () {
    final tops = [for (var i = 0; i <= 20000; i++) 16.0 + i * 116];
    expect(pagesBetween(tops, 1160000, 1161000), (9999, 10009));
    expect(pagesBetween(tops, 1e9, 2e9), (19999, 20000));
  });
}
