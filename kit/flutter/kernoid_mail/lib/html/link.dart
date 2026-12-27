// SPDX-License-Identifier: MIT
// Where a link of a mail leads, so that the person can judge it.
import 'dart:convert';

/// What is worth knowing of a web address.
class LinkTarget {
  LinkTarget._(this.uri, this.host, this.hasUser);

  /// Null for an address whose site has no name that can be one: with a sign in it that ends the name for others, is
  /// not seen or turns the text around, nobody can tell where it leads.
  static LinkTarget? of(Uri uri) {
    var host = uri.host;
    // The brackets of an address of IPv6 are gone here; in a name a colon has a percent sign.
    if (!host.contains(':')) {
      try {
        // Dart keeps characters outside of ASCII with percent signs.
        host = Uri.decodeComponent(host);
      } on ArgumentError {
        return null;
      } on FormatException {
        return null;
      }
      if (!_name.hasMatch(host)) return null;
    } else if (!_address6.hasMatch(host)) {
      return null;
    }
    return LinkTarget._(uri, host.split('.').map(_readable).join('.'), uri.userInfo.isNotEmpty);
  }

  /// Letters, marks and digits of any script, but none that is blank or not drawn at all, or only another width of one
  /// of ASCII.
  static final _name = RegExp(
    r'^(?:(?![\p{Default_Ignorable_Code_Point}\uFF00-\uFFEF])[\p{L}\p{M}\p{N}._-])+$',
    unicode: true,
  );
  static final _address6 = RegExp(r'^[0-9a-fA-F:.]+$');

  final Uri uri;

  /// The site the address leads to, as a browser would show it.
  final String host;

  /// There is something before an `@`, which looks like the site but is not.
  final bool hasUser;

  /// The name of the site has characters that may look just like others.
  bool get isInternational => host.codeUnits.any((unit) => unit > 0x7E) || uri.host.toLowerCase().contains('xn--');

  /// The address itself, in short where it is long.
  String get address {
    final all = '$uri';
    return all.length > 1000 ? '${all.substring(0, 1000)}…' : all;
  }
}

String _readable(String label) {
  if (!label.toLowerCase().startsWith('xn--') || label.length > 63) return label;
  final readable = decodePunycode(label.substring(4));
  return readable != null && LinkTarget._name.hasMatch(readable) ? readable : label;
}

/// The label `text` stands for (RFC 3492, 6.2), without its `xn--`; null for what is none, or has characters that are
/// not shown.
String? decodePunycode(String text) {
  final dash = text.lastIndexOf('-');
  final points = dash > 0 ? ascii.encode(text.substring(0, dash)).toList() : <int>[];
  var (code, index, bias) = (128, 0, 72);
  for (var at = dash > 0 ? dash + 1 : 0; at < text.length;) {
    final before = index;
    var weight = 1;
    for (var step = 36; ; step += 36) {
      if (at >= text.length) return null;
      final digit = switch (text.codeUnitAt(at++)) {
        final c when c >= 0x30 && c <= 0x39 => c - 0x30 + 26,
        final c when (c | 0x20) >= 0x61 && (c | 0x20) <= 0x7A => (c | 0x20) - 0x61,
        _ => -1,
      };
      if (digit < 0) return null;
      index += digit * weight;
      final least = (step - bias).clamp(1, 26);
      if (digit < least) break;
      weight *= 36 - least;
      if (index > 0x7FFFFFFF || weight > 0x7FFFFFFF) return null;
    }
    final length = points.length + 1;
    var delta = before == 0 ? (index - before) ~/ 700 : (index - before) ~/ 2;
    delta += delta ~/ length;
    var steps = 0;
    for (; delta > 455; steps += 36) {
      delta ~/= 35;
    }
    bias = steps + 36 * delta ~/ (delta + 38);
    code += index ~/ length;
    index %= length;
    // Control characters, those that turn the direction of text, and what is no character.
    if (code < 0xA1 || code > 0x10FFFF || (code >= 0xD800 && code < 0xE000) || (code >= 0x2000 && code < 0x2070)) {
      return null;
    }
    points.insert(index++, code);
  }
  return String.fromCharCodes(points);
}
