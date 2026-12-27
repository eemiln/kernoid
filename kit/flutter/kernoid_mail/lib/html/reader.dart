// SPDX-License-Identifier: MIT
// Reads the HTML of a mail into a tree: the syntax of the HTML standard (13.2) as far as mail needs it. The work is
// linear in the input, whatever it holds, and the tree is never deeper than [maxDepth].
import 'names.dart';

/// Elements nested deeper stand beside their parent: drawing is recursive, and no mail that is one needs more.
const maxDepth = 120;

/// A piece of a mail: an [HtmlElement] or an [HtmlText].
sealed class HtmlNode {
  const HtmlNode();
}

/// Text, its character references read.
class HtmlText extends HtmlNode {
  const HtmlText(this.text);

  final String text;
}

/// An element, its name and its attributes' names in lower case.
class HtmlElement extends HtmlNode {
  HtmlElement(this.name, [this.attributes = const {}]);

  final String name;
  final Map<String, String> attributes;
  final List<HtmlNode> children = [];
}

/// Elements that are nothing but their tag.
const _void = {
  'area',
  'base',
  'basefont',
  'bgsound',
  'br',
  'col',
  'embed',
  'frame',
  'hr',
  'img',
  'input',
  'link',
  'meta',
  'param', //
  'source', 'track', 'wbr',
};

/// Elements whose content is text up to their end tag. None of them is ever shown, but for `textarea` and `xmp`.
const _raw = {'script', 'style', 'title', 'textarea', 'xmp', 'iframe', 'noembed', 'noframes'};

/// Elements left out with all they hold: what runs, embeds or describes.
const _dropped = {
  'applet', 'area', 'audio', 'base', 'basefont', 'bgsound', 'canvas', 'embed', 'frame', 'frameset', 'iframe', 'link', //
  'math', 'meta', 'noembed', 'noframes', 'object', 'param', 'script', 'select', 'source', 'style', 'svg', 'template',
  'title', 'track', 'video',
};

/// Begins a block, and ends a paragraph that is open.
const _endsParagraph = {
  'address', 'article', 'aside', 'blockquote', 'center', 'details', 'dir', 'div', 'dl', 'fieldset', 'figcaption', //
  'figure',
  'footer',
  'form',
  'h1',
  'h2',
  'h3',
  'h4',
  'h5',
  'h6',
  'header',
  'hr',
  'main',
  'menu',
  'nav',
  'ol',
  'p',
  'pre',
  'section', 'summary', 'table', 'ul', 'li', 'dt', 'dd',
};

/// Goes on in the next block when a tag that does not fit ends it.
const _formatting = {
  'a', 'b', 'big', 'code', 'em', 'font', 'i', 's', 'small', 'span', 'strike', 'strong', 'tt', 'u', //
};

/// What an open element's end is looked for within: an end tag in a cell does not end the table around it.
const _boundaries = {'table', 'td', 'th', 'caption'};

/// As much of a mail is drawn; a long newsletter has a third of it. All of it is laid out at once, and more would keep
/// the app from answering meanwhile.
const maxNodes = 10000;
const maxText = 200000;

/// The tree of a mail.
class HtmlTree extends HtmlElement {
  HtmlTree() : super('body');

  /// The mail has more than was to be read; what is here ends somewhere.
  bool isCut = false;
}

/// The tree of `html`: the content of its body, without anything that runs or loads by itself. It is read up to
/// `nodes` elements and pieces of text and `text` characters.
HtmlTree readHtml(String html, {int? nodes, int? text}) => _Reader(html, nodes, text).read();

class _Reader {
  _Reader(this.html, this._nodesLeft, this._textLeft);

  final String html;
  int? _nodesLeft;
  int? _textLeft;
  int _at = 0;

  final _root = HtmlTree();
  late final _open = <HtmlElement>[_root];

  HtmlTree read() {
    final length = html.length;
    while (_at < length && !_root.isCut) {
      final tag = html.indexOf('<', _at);
      if (tag < 0) {
        _text(html.substring(_at));
        break;
      }
      if (tag > _at) _text(html.substring(_at, tag));
      _at = tag;
      _markup();
    }
    return _root;
  }

  void _add(HtmlNode node) {
    if (node is HtmlText && node.text.trim().isEmpty) {
      // The white space between tags costs next to nothing – unless it is all there is.
      _count(text: node.text.length);
    } else {
      _count(nodes: 1, text: node is HtmlText ? node.text.length : 0);
    }
    if (!_root.isCut) _top.children.add(node);
  }

  void _count({int nodes = 0, int text = 0}) {
    if (_nodesLeft case final left?) _nodesLeft = left - nodes;
    if (_textLeft case final left?) _textLeft = left - text;
    if ((_nodesLeft ?? 0) < 0 || (_textLeft ?? 0) < 0) _root.isCut = true;
  }

  /// What begins with `<`: a tag, a comment – or the character itself.
  void _markup() {
    final next = _at + 1 < html.length ? html.codeUnitAt(_at + 1) : 0;
    if (_isLetter(next)) {
      _startTag();
    } else if (next == 0x2F && _at + 2 < html.length && _isLetter(html.codeUnitAt(_at + 2))) {
      final (name, _, _) = _tag(_at + 2);
      _endTag(name);
    } else if (html.startsWith('<!--', _at)) {
      // `<!-->` and `<!--->` are whole comments.
      final short = html.startsWith('>', _at + 4) ? 5 : (html.startsWith('->', _at + 4) ? 6 : 0);
      final end = short > 0 ? _at + short : html.indexOf('-->', _at + 4);
      _at = end < 0 ? html.length : (short > 0 ? end : end + 3);
    } else if (next == 0x21 || next == 0x3F || next == 0x2F) {
      final end = html.indexOf('>', _at);
      _at = end < 0 ? html.length : end + 1;
    } else {
      _text('<');
      _at++;
    }
  }

  /// The name, the attributes and whether it ends in `/>`, of a tag whose name begins at `at`; [_at] is behind it then.
  (String, Map<String, String>, bool) _tag(int at) {
    final length = html.length;
    final start = at;
    while (at < length && !_isSpace(html.codeUnitAt(at)) && !_isOneOf(html.codeUnitAt(at), 0x2F, 0x3E)) {
      at++;
    }
    final name = html.substring(start, at).toLowerCase();
    Map<String, String>? attributes;
    var closed = false;
    while (at < length) {
      final c = html.codeUnitAt(at);
      if (c == 0x3E) {
        _at = at + 1;
        return (name, attributes ?? const {}, closed);
      }
      if (_isSpace(c) || c == 0x2F) {
        closed = c == 0x2F || (closed && _isSpace(c));
        at++;
        continue;
      }
      closed = false;
      final from = at;
      at++;
      while (at < length && !_isSpace(html.codeUnitAt(at)) && !_endsName(html.codeUnitAt(at))) {
        at++;
      }
      final key = html.substring(from, at).toLowerCase();
      var after = at;
      while (after < length && _isSpace(html.codeUnitAt(after))) {
        after++;
      }
      var value = '';
      if (after < length && html.codeUnitAt(after) == 0x3D) {
        at = after + 1;
        while (at < length && _isSpace(html.codeUnitAt(at))) {
          at++;
        }
        if (at < length && _isOneOf(html.codeUnitAt(at), 0x22, 0x27)) {
          final end = html.indexOf(html[at], at + 1);
          if (end < 0) break;
          value = html.substring(at + 1, end);
          at = end + 1;
        } else {
          final from = at;
          while (at < length && !_isSpace(html.codeUnitAt(at)) && html.codeUnitAt(at) != 0x3E) {
            at++;
          }
          value = html.substring(from, at);
        }
      }
      (attributes ??= {}).putIfAbsent(key, () => decodeCharacters(value));
    }
    // A tag without an end is not one, nor is what follows it.
    _at = length;
    return ('', const {}, false);
  }

  void _startTag() {
    final (name, attributes, closed) = _tag(_at + 1);
    if (name.isEmpty || name == 'html' || name == 'head') return;
    if (name == 'body') {
      // The page's own colours hold for all of the mail.
      if (_root.attributes.isEmpty && attributes.isNotEmpty && _open.length == 1) {
        final body = HtmlElement('div', attributes);
        _root.children.add(body);
        _open.add(body);
      }
      return;
    }
    if (_raw.contains(name)) {
      final content = _rawText(name);
      if (name == 'textarea' || name == 'xmp') {
        _count(text: content.length);
        _add(HtmlElement('pre')..children.add(HtmlText(content)));
      }
      return;
    }
    if (_dropped.contains(name)) {
      if (!closed && !_void.contains(name)) _skip(name);
      return;
    }
    _makeRoom(name);
    final element = HtmlElement(name, attributes);
    _add(element);
    if (_void.contains(name)) return;
    if (_open.length < maxDepth) _open.add(element);
  }

  HtmlElement get _top => _open.last;

  /// Ends what the start of `name` ends without saying so (13.1.2.4).
  void _makeRoom(String name) {
    switch (name) {
      case 'li':
        _endWithin(const {'li'}, const {'ul', 'ol', 'menu', 'dir'});
      case 'dt' || 'dd':
        _endWithin(const {'dt', 'dd'}, const {'dl'});
      case 'td' || 'th':
        _endWithin(const {'td', 'th', 'caption'}, const {'table'});
      case 'tr':
        _endWithin(const {'tr', 'caption'}, const {'table'});
      case 'tbody' || 'thead' || 'tfoot' || 'colgroup':
        _endWithin(const {'tbody', 'thead', 'tfoot', 'colgroup', 'caption'}, const {'table'});
      case 'option':
        _endWithin(const {'option'}, const {});
    }
    if (_endsParagraph.contains(name)) _endWithin(const {'p'}, _boundaries, goOn: true);
    if (name == 'a') _endWithin(const {'a'}, _boundaries);
  }

  void _endWithin(Set<String> names, Set<String> within, {bool goOn = false}) {
    for (var i = _open.length - 1; i > 0; i--) {
      if (names.contains(_open[i].name)) return _close(i, goOn: goOn);
      if (within.contains(_open[i].name)) return;
    }
  }

  void _endTag(String name) {
    if (name == 'br') {
      _add(HtmlElement('br'));
      return;
    }
    final isTable = const {'table', 'tr', 'td', 'th', 'tbody', 'thead', 'tfoot', 'caption'}.contains(name);
    _endWithin({name}, isTable ? const {'table'} : _boundaries, goOn: true);
  }

  /// Ends the element at `index` and all within it. Formatting within it that has not ended goes on after it.
  void _close(int index, {required bool goOn}) {
    final going = goOn
        ? [
            for (final element in _open.skip(index + 1))
              if (_formatting.contains(element.name)) element,
          ]
        : const <HtmlElement>[];
    _open.length = index;
    // No more than a few: `<p><b><p><b>…` would otherwise grow without end.
    for (final element in going.skip(going.length > 4 ? going.length - 4 : 0)) {
      final again = HtmlElement(element.name, element.attributes);
      _add(again);
      if (_open.length < maxDepth) _open.add(again);
    }
  }

  /// The text of a raw element, behind whose start tag the reader is.
  String _rawText(String name) {
    final start = _at;
    var at = start;
    while (true) {
      final end = html.indexOf('</', at);
      if (end < 0) {
        _at = html.length;
        return html.substring(start);
      }
      final after = end + 2 + name.length;
      if (after <= html.length && html.substring(end + 2, after).toLowerCase() == name) {
        final close = html.indexOf('>', after);
        _at = close < 0 ? html.length : close + 1;
        return html.substring(start, end);
      }
      at = end + 2;
    }
  }

  /// Leaves out all up to the end tag of `name`.
  void _skip(String name) {
    var depth = 1;
    while (_at < html.length) {
      final tag = html.indexOf('<', _at);
      if (tag < 0) break;
      _at = tag;
      final next = tag + 1 < html.length ? html.codeUnitAt(tag + 1) : 0;
      if (_isLetter(next)) {
        final (inner, _, closed) = _tag(tag + 1);
        if (inner == name && !closed) depth++;
        if (_raw.contains(inner) && !closed) _rawText(inner);
      } else if (next == 0x2F && tag + 2 < html.length && _isLetter(html.codeUnitAt(tag + 2))) {
        final (inner, _, _) = _tag(tag + 2);
        if (inner == name && --depth == 0) return;
      } else if (html.startsWith('<!--', tag)) {
        final end = html.indexOf('-->', tag + 4);
        _at = end < 0 ? html.length : end + 3;
      } else {
        _at++;
      }
    }
    _at = html.length;
  }

  void _text(String text) => _add(HtmlText(decodeCharacters(text)));
}

bool _isLetter(int c) => (c | 0x20) >= 0x61 && (c | 0x20) <= 0x7A;
bool _isSpace(int c) => c == 0x20 || (c >= 0x09 && c <= 0x0D);
bool _isOneOf(int c, int a, int b) => c == a || c == b;
bool _endsName(int c) => c == 0x3D || c == 0x2F || c == 0x3E;

final _reference = RegExp('&(?:#([0-9]{1,8});?|#[xX]([0-9a-fA-F]{1,7});?|([a-zA-Z][a-zA-Z0-9]{1,9});?)');

/// What Windows-1252 has where Unicode has control characters: mail means the former (13.2.5.80).
const _windows = '€\u0081‚ƒ„…†‡ˆ‰Š‹Œ\u008DŽ\u008F\u0090‘’“”•–—˜™š›œ\u009DžŸ';

/// `text` with its character references read; those that name nothing stay as they are.
String decodeCharacters(String text) {
  if (!text.contains('&')) return text;
  return text.replaceAllMapped(_reference, (match) {
    if (match[3] case final name?) {
      final whole = match[0]!;
      // Without its semicolon only as a word of its own: `&copy=1` in an address is none.
      if (!whole.endsWith(';') && match.end < text.length && _isOneOf(text.codeUnitAt(match.end), 0x3D, 0x5F)) {
        return whole;
      }
      return characters[name] ?? whole;
    }
    final code = match[1] != null ? int.parse(match[1]!) : int.parse(match[2]!, radix: 16);
    if (code >= 0x80 && code < 0xA0) return _windows[code - 0x80];
    if (code == 0 || code > 0x10FFFF || (code >= 0xD800 && code < 0xE000)) return '\uFFFD';
    return String.fromCharCode(code);
  });
}
