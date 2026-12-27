// SPDX-License-Identifier: MIT
// Draws the tree of a mail ([readHtml]) as Flutter widgets.
import 'dart:math';

import 'package:flutter/gestures.dart';
import 'package:kernoid_l10n/l10n/app_localizations.dart';
import 'package:kernoid_ui/ui.dart';

import '../l10n/mail_text.dart';
import 'boxes.dart';
import 'pictures.dart';
import 'reader.dart';
import 'style.dart';

/// The HTML of a mail. Nothing in it runs. Its pictures come from the mail itself (`data:`) and, only with [remote],
/// from the internet; files of the device are never opened. What a tap on a link does is up to [onLink].
class HtmlView extends StatefulWidget {
  const HtmlView({super.key, required this.tree, required this.remote, required this.onLink});

  final HtmlElement tree;
  final bool remote;
  final void Function(String url) onLink;

  @override
  State<HtmlView> createState() => _HtmlViewState();
}

class _HtmlViewState extends State<HtmlView> {
  final _links = <String, TapGestureRecognizer>{};
  var _room = PictureRoom();

  @override
  void didUpdateWidget(HtmlView old) {
    super.didUpdateWidget(old);
    if (old.tree == widget.tree) return;
    _room.close();
    _room = PictureRoom();
  }

  @override
  void dispose() {
    _room.close();
    for (final link in _links.values) {
      link.dispose();
    }
    super.dispose();
  }

  /// One recognizer per address, for as long as the mail is shown.
  TapGestureRecognizer link(String url) =>
      _links.putIfAbsent(url, () => TapGestureRecognizer()..onTap = () => widget.onLink(url));

  @override
  Widget build(BuildContext context) {
    final k = context.k;
    final look = Look(text: KText.body(k), page: k.surface);
    final drawing = _Drawing(this, k, widget.remote);
    // Whatever a mail says of itself, it is drawn within its own area: what stands around it – who wrote it, whether it
    // was encrypted – is the app's to say.
    return ClipRect(child: drawing.column(drawing.flow(widget.tree.children, look), look));
  }
}

/// Where the pictures of a mail that lie elsewhere are, `//host/…` completed; none for those within the mail. They are
/// asked for over TLS only, also where the mail says `http:`.
Uri? remotePicture(HtmlElement element) {
  final source = element.attributes['src']?.trim() ?? '';
  final uri = Uri.tryParse(source.startsWith('//') ? 'https:$source' : source);
  if (uri == null || uri.host.isEmpty) return null;
  if (uri.isScheme('https')) return uri;
  return uri.isScheme('http') ? uri.replace(scheme: 'https', port: uri.port == 80 ? 443 : uri.port) : null;
}

/// Whether a mail has pictures on the internet.
bool hasRemotePictures(HtmlElement tree) {
  final open = <HtmlNode>[tree];
  while (open.isNotEmpty) {
    final node = open.removeLast();
    if (node is! HtmlElement) continue;
    if (node.name == 'img' && remotePicture(node) != null) return true;
    open.addAll(node.children);
  }
  return false;
}

/// A block with the margins that meet those of its neighbours.
typedef _Block = ({Widget widget, double before, double after});

const _blocks = {
  'address',
  'article',
  'aside',
  'blockquote',
  'body',
  'caption',
  'center',
  'dd',
  'details',
  'dir',
  'div',
  'dl',
  'dt', //
  'fieldset',
  'figcaption',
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
  'legend',
  'li',
  'main',
  'menu',
  'nav',
  'ol',
  'p',
  'pre',
  'section',
  'summary',
  'table',
  'tbody',
  'td',
  'tfoot',
  'th',
  'thead',
  'tr',
  'ul',
};

class _Drawing {
  _Drawing(this.state, this.k, this.remote);

  final _HtmlViewState state;
  final KTokens k;
  final bool remote;

  /// Tables around the one being drawn: only the outermost scrolls.
  int _tables = 0;

  /// Raised and lowered text around the one being drawn.
  int _raised = 0;

  /// The blocks of a box that stands in a line of text. How wide it would like to be is asked before it is laid out:
  /// a table in it does not scroll by itself.
  List<_Block> flowInLine(List<HtmlNode> nodes, Look look) {
    _tables++;
    final blocks = flow(nodes, look);
    _tables--;
    return blocks;
  }

  /// How far the text of a `<sup>` or `<sub>` stands off its line: a little, and no further within another.
  double raise(Look look, {required bool up}) => _raised > 2 ? 0 : min(look.size, 30) * (up ? -0.35 : 0.2);

  /// Lists around the one being drawn, for its marks.
  int _lists = 0;

  Widget column(List<_Block> blocks, Look look) {
    if (blocks.length == 1) return blocks.single.widget;
    final children = <Widget>[];
    var last = 0.0;
    for (final (index, block) in blocks.indexed) {
      final gap = index == 0 ? 0.0 : max(last, block.before);
      if (gap > 0) children.add(SizedBox(height: gap));
      children.add(block.widget);
      last = block.after;
    }
    return Column(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.stretch, children: children);
  }

  /// The blocks `nodes` make: text and what stands in it together, everything else on its own.
  List<_Block> flow(List<HtmlNode> nodes, Look look) {
    final flow = _Flow(this, look);
    for (final node in nodes) {
      flow.add(node, look);
    }
    return flow.finish();
  }

  static bool isHidden(HtmlElement element, Map<String, String> css) {
    if (element.attributes.containsKey('hidden')) return true;
    if (css.isEmpty) return false;
    bool none(String name) => length(css[name], 0)?.value == 0;
    return css['display']?.toLowerCase() == 'none' ||
        css['visibility']?.toLowerCase() == 'hidden' ||
        none('opacity') ||
        ((none('max-height') || none('height')) && css['overflow']?.toLowerCase() == 'hidden');
  }

  Look lookWithin(HtmlElement element, Map<String, String> css, Look look) =>
      lookOf(element, css, look, linkColour: k.accentSmall, mono: k.mono);

  static EdgeInsets _ownMargin(String name, double em) => switch (name) {
    'p' || 'dl' || 'pre' || 'ul' || 'ol' || 'menu' || 'dir' => EdgeInsets.symmetric(vertical: em),
    'h1' || 'h2' || 'h3' || 'h4' || 'h5' || 'h6' => EdgeInsets.only(top: em, bottom: em * 0.6),
    'blockquote' => EdgeInsets.fromLTRB(4, em, 0, em),
    'figure' => EdgeInsets.symmetric(vertical: em, horizontal: 40),
    'dd' => const EdgeInsets.only(left: 40),
    _ => EdgeInsets.zero,
  };

  _Block block(HtmlElement element, Map<String, String> css, Look outer) {
    final look = lookWithin(element, css, outer);
    final name = element.name;
    if (name == 'table') return _table(element, css, look, outer);
    if (name == 'hr') return _rule(element, css, look);
    var own = _ownMargin(name, look.size);
    if (_lists > 0 && const {'ul', 'ol', 'menu', 'dir'}.contains(name)) own = EdgeInsets.zero;
    var box = Box.of(css, element, look, margin: own);
    // A quotation as mail programs show it: a line at its side – unless the mail draws its own.
    if (name == 'blockquote' && box.decoration == null) {
      box = Box(
        margin: box.margin,
        padding: EdgeInsets.only(left: max(12, box.padding.left)) + box.padding.copyWith(left: 0),
        decoration: BoxDecoration(
          border: Border(left: BorderSide(color: k.lineStrong, width: 2)),
        ),
        width: box.width,
        maxWidth: box.maxWidth,
      );
    }
    final inner = switch (name) {
      'ul' || 'ol' || 'menu' || 'dir' => _list(element, look),
      'details' => [(widget: _details(element, look), before: 0.0, after: 0.0)],
      _ => flow(element.children, look),
    };
    return _boxed(inner, box, look, outer);
  }

  _Block _boxed(List<_Block> inner, Box box, Look look, Look outer) {
    var before = box.margin.top;
    var after = box.margin.bottom;
    var within = box.inner;
    if (inner.isNotEmpty) {
      // Margins of the first and the last block reach out of a box that has no edge there.
      final (first, last) = (inner.first.before, inner.last.after);
      final (top, bottom) = (within.top == 0, within.bottom == 0);
      if (top) before = max(before, first);
      if (bottom) after = max(after, last);
      within += EdgeInsets.only(top: top ? 0 : first, bottom: bottom ? 0 : last);
    }
    var widget = inner.isEmpty ? const SizedBox.shrink() : column(inner, look);
    if (within != EdgeInsets.zero) widget = Padding(padding: within, child: widget);
    if (box.decoration case final decoration?) widget = DecoratedBox(decoration: decoration, child: widget);
    if (box.width != null || box.maxWidth != null || box.height != null) {
      widget = SizedBlock(
        // CSS counts the edges beside the width.
        width: box.width == null || box.width!.isPart ? box.width : Length(box.width!.value + box.inner.horizontal),
        maxWidth: box.maxWidth,
        minHeight: box.height ?? 0,
        align: box.centred ? Alignment.topCenter : outer.blockAlign ?? Alignment.topLeft,
        child: widget,
      );
    }
    if (box.margin.horizontal > 0) {
      widget = Padding(
        padding: EdgeInsets.only(left: box.margin.left, right: box.margin.right),
        child: widget,
      );
    }
    return (widget: widget, before: before, after: after);
  }

  _Block _rule(HtmlElement element, Map<String, String> css, Look look) {
    final box = Box.of(css, element, look, margin: EdgeInsets.symmetric(vertical: look.size / 2));
    final line = box.decoration?.border;
    final colours = colour(css['color'] ?? element.attributes['color']) ?? box.decoration?.color ?? k.lineStrong;
    final height = min(box.height ?? length('${element.attributes['size']}', 1)?.value ?? 1, 50.0);
    return (
      widget: SizedBlock(
        width: box.width,
        align: alignOf(element) ?? Alignment.topCenter,
        child: line == null
            ? SizedBox(
                height: max(1, height),
                child: ColoredBox(color: colours),
              )
            : DecoratedBox(
                decoration: BoxDecoration(border: line),
                child: SizedBox(height: line.dimensions.vertical),
              ),
      ),
      before: box.margin.top,
      after: box.margin.bottom,
    );
  }

  Widget _details(HtmlElement element, Look look) {
    final summary = element.children.whereType<HtmlElement>().where((child) => child.name == 'summary').firstOrNull;
    return _Details(
      isOpen: element.attributes.containsKey('open'),
      style: look.drawn,
      summary: summary == null
          ? Text('…', style: look.drawn)
          : column(flow(summary.children, lookWithin(summary, const {}, look)), look),
      content: () => column(flow([...element.children.where((child) => child != summary)], look), look),
    );
  }

  // Lists

  List<_Block> _list(HtmlElement element, Look look) {
    _lists++;
    final ordered = element.name == 'ol';
    final items = element.children.whereType<HtmlElement>().where((child) => child.name == 'li').length;
    final reversed = element.attributes.containsKey('reversed');
    var number = int.tryParse(element.attributes['start']?.trim() ?? '') ?? (reversed ? items : 1);
    final result = <_Block>[];
    final css = stylesOf(element);
    final kind = _listKind(css) ?? _listTypes[element.attributes['type']?.trim()];
    for (final child in element.children) {
      if (child is HtmlText && child.text.trim().isEmpty) continue;
      final isItem = child is HtmlElement && child.name == 'li';
      final own = isItem ? stylesOf(child) : const <String, String>{};
      if (child is HtmlElement && isHidden(child, own)) continue;
      final within = isItem ? lookWithin(child, own, look) : look;
      final content = isItem ? flow(child.children, within) : flow([child], look);
      var mark = '';
      if (isItem) {
        number = int.tryParse(child.attributes['value']?.trim() ?? '') ?? number;
        final marked = _listKind(own) ?? kind ?? (ordered ? 'decimal' : _bullets[min(_lists, 3) - 1]);
        mark = _mark(marked, number);
        number += reversed ? -1 : 1;
      }
      // Nobody nests lists this deep by hand; there would be no room left for what they say.
      final item = _lists > 8
          ? column(content, within)
          : Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                SizedBox(
                  width: ordered ? 32 : 24,
                  child: Padding(
                    padding: const EdgeInsets.only(right: 8),
                    // Not part of the text a person copies.
                    child: SelectionContainer.disabled(
                      child: _bullets.contains(mark)
                          ? _Bullet(mark, within.drawn)
                          : Text(
                              mark,
                              style: within.drawn.copyWith(decoration: TextDecoration.none),
                              textAlign: TextAlign.end,
                              softWrap: false,
                              overflow: TextOverflow.visible,
                            ),
                    ),
                  ),
                ),
                Expanded(child: content.isEmpty ? Text('', style: within.drawn) : column(content, within)),
              ],
            );
      final margin = isItem ? Box.of(own, child, within).margin : EdgeInsets.zero;
      result.add((
        widget: item,
        before: max(margin.top, content.firstOrNull?.before ?? 0),
        after: max(margin.bottom, content.lastOrNull?.after ?? 0),
      ));
    }
    _lists--;
    return result;
  }

  static const _bullets = ['disc', 'circle', 'square'];
  static const _listTypes = {
    '1': 'decimal', 'a': 'lower-alpha', 'A': 'upper-alpha', 'i': 'lower-roman', 'I': 'upper-roman', //
    'disc': 'disc', 'circle': 'circle', 'square': 'square',
  };

  static String? _listKind(Map<String, String> css) =>
      css['list-style-type']?.toLowerCase() ??
      css['list-style']?.toLowerCase().split(' ').where((word) => word == 'none' || _marks.contains(word)).firstOrNull;

  static const _marks = {
    'disc', 'circle', 'square', 'decimal', 'lower-alpha', 'lower-latin', 'upper-alpha', 'upper-latin', 'lower-roman', //
    'upper-roman',
  };

  static String _mark(String kind, int number) => switch (kind) {
    'none' => '',
    'disc' || 'circle' || 'square' => kind,
    'lower-alpha' || 'lower-latin' => '${_letters(number)}.',
    'upper-alpha' || 'upper-latin' => '${_letters(number).toUpperCase()}.',
    'lower-roman' => '${_roman(number).toLowerCase()}.',
    'upper-roman' => '${_roman(number)}.',
    _ => '$number.',
  };

  static String _letters(int number) {
    if (number < 1) return '$number';
    var text = '';
    for (var rest = number; rest > 0; rest = (rest - 1) ~/ 26) {
      text = String.fromCharCode(0x61 + (rest - 1) % 26) + text;
    }
    return text;
  }

  static String _roman(int number) {
    if (number < 1 || number > 3999) return '$number';
    const parts = {
      1000: 'M', 900: 'CM', 500: 'D', 400: 'CD', 100: 'C', 90: 'XC', 50: 'L', 40: 'XL', 10: 'X', 9: 'IX', 5: 'V', //
      4: 'IV', 1: 'I',
    };
    final text = StringBuffer();
    var rest = number;
    for (final MapEntry(key: value, value: sign) in parts.entries) {
      for (; rest >= value; rest -= value) {
        text.write(sign);
      }
    }
    return '$text';
  }

  // Tables

  _Block _table(HtmlElement table, Map<String, String> css, Look look, Look outer) {
    _tables++;
    // Lists in a cell begin anew.
    final lists = _lists;
    _lists = 0;
    // The text of a table stands as the text around it, but not its alignment (`align` places the table itself).
    final base = look.copyWith(align: css.containsKey('text-align') ? null : TextAlign.start);
    final box = Box.of(css, table, look);
    final joined = css['border-collapse']?.toLowerCase() == 'collapse';
    final spacing = joined
        ? 0.0
        : (length(css['border-spacing']?.split(' ').first, look.size) ?? length(table.attributes['cellspacing'], 1))
                  ?.value
                  .clamp(0.0, 100.0) ??
              2.0;
    final padding = length(table.attributes['cellpadding'], 1)?.value.clamp(0.0, 200.0) ?? 1.0;
    final lines =
        (length(table.attributes['border'], 1)?.value ?? (table.attributes.containsKey('border') ? 1 : 0)) > 0;

    final cells = <TableCellBox>[];
    final captions = <_Block>[];
    // Until which row the cells above reach, by column.
    final taken = <int>[];
    var row = 0;
    var columns = 0;

    void addCell(HtmlElement cell, Look within, Color? behind, int column, double least) {
      final own = stylesOf(cell);
      if (isHidden(cell, own)) return;
      final cellLook = lookWithin(cell, own, within);
      var inner = Box.of(own, cell, cellLook);
      final hasPadding = own.keys.any((name) => name.startsWith('padding'));
      final sides = hasPadding ? inner.padding : EdgeInsets.all(padding);
      var border = inner.decoration?.border as Border?;
      if (border == null && lines) border = Border.all(color: k.lineStrong);
      if (border != null && joined) {
        // Neighbours share a line: each draws those at its end.
        border = Border(
          top: row == 0 ? border.top : BorderSide.none,
          left: column == 0 ? border.left : BorderSide.none,
          right: border.right,
          bottom: border.bottom,
        );
      }
      final background = inner.decoration?.color ?? behind;
      final edges = sides + (border?.dimensions.resolve(TextDirection.ltr) ?? EdgeInsets.zero);
      final content = flow(cell.children, cellLook);
      final wide = _span(cell, 'colspan', 100);
      final high = _span(cell, 'rowspan', 1000);
      while (taken.length < column + wide) {
        taken.add(0);
      }
      for (var i = column; i < column + wide; i++) {
        taken[i] = row + high;
      }
      columns = max(columns, column + wide);
      final width = inner.width;
      cells.add(
        TableCellBox(
          row: row,
          column: column,
          columns: wide,
          rows: high,
          width: width == null || width.isPart ? width : Length(width.value + (hasPadding ? edges.horizontal : 0)),
          height: max(inner.height ?? 0, least),
          vertical: switch ((own['vertical-align'] ?? cell.attributes['valign'] ?? '').trim().toLowerCase()) {
            'top' || 'baseline' => 0,
            'bottom' => 1,
            _ => 0.5,
          },
          decoration: background == null && border == null
              ? null
              : BoxDecoration(
                  color: background,
                  border: border,
                  borderRadius: border == null || border.isUniform ? inner.decoration?.borderRadius : null,
                ),
          child: Padding(padding: edges, child: content.isEmpty ? const SizedBox.shrink() : _filled(content, cellLook)),
        ),
      );
    }

    void addRow(List<HtmlNode> nodes, Look within, Color? behind, double least) {
      var column = 0;
      final before = cells.length;
      for (final node in nodes) {
        if (node is HtmlText && node.text.trim().isEmpty) continue;
        while (column < taken.length && taken[column] > row) {
          column++;
        }
        // What stands in a row beside its cells gets one of its own.
        final cell = node is HtmlElement && (node.name == 'td' || node.name == 'th')
            ? node
            : (HtmlElement('td')..children.add(node));
        addCell(cell, within, behind, column, least);
        column += _span(cell, 'colspan', 100);
      }
      if (cells.length > before) row++;
    }

    void addAll(HtmlElement group, Look within, Color? behind) {
      for (final node in group.children) {
        if (node is HtmlText) {
          if (node.text.trim().isNotEmpty) addRow([node], within, behind, 0);
          continue;
        }
        final element = node as HtmlElement;
        final own = stylesOf(element);
        if (isHidden(element, own)) continue;
        final next = lookWithin(element, own, within);
        final background = backgroundOf(own, element) ?? behind;
        switch (element.name) {
          case 'tr':
            final height = length(own['height'] ?? element.attributes['height'], next.size);
            addRow(element.children, next, background, height == null || height.isPart ? 0 : max(0, height.value));
          case 'tbody' || 'thead' || 'tfoot':
            addAll(element, next, background);
          case 'caption':
            captions.addAll(flow(element.children, next.copyWith(align: TextAlign.center)));
          case 'col' || 'colgroup':
            break;
          default:
            addRow([element], within, behind, 0);
        }
      }
    }

    addAll(table, base, null);
    _tables--;
    _lists = lists;
    if (cells.isEmpty && captions.isEmpty) return (widget: const SizedBox.shrink(), before: 0, after: 0);

    final rows = max(row, 1);
    Widget grid(double? room) => HtmlTable(
      columns: max(columns, 1),
      rows: rows,
      width: box.width,
      spacing: spacing,
      room: room,
      children: [
        for (final cell in cells)
          if (cell.row + cell.rows > rows) _shorter(cell, rows) else cell,
      ],
    );
    final edges = box.inner;
    Widget framed(double? room) {
      var widget = grid(room == null ? null : max(0, room - edges.horizontal));
      if (edges != EdgeInsets.zero) widget = Padding(padding: edges, child: widget);
      final decoration = box.decoration;
      if (decoration != null) widget = DecoratedBox(decoration: decoration, child: widget);
      return widget;
    }

    final align = alignOf(table) ?? (box.centred ? Alignment.topCenter : outer.blockAlign ?? Alignment.topLeft);
    // A table that cannot be as narrow as the screen is pushed sideways, the outermost with all in it.
    Widget widget = _tables > 0
        ? SizedBlock(
            width: box.width,
            maxWidth: box.maxWidth,
            shrink: box.width == null,
            align: align,
            child: framed(null),
          )
        : Align(
            alignment: align,
            heightFactor: 1,
            child: LayoutBuilder(
              builder: (context, constraints) {
                final room = box.maxWidth?.within(constraints.maxWidth) ?? constraints.maxWidth;
                return _Sideways(child: framed(min(constraints.maxWidth, room)));
              },
            ),
          );
    if (captions.isNotEmpty) {
      widget = Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [_filled(captions, base), widget]);
    }
    if (box.margin.horizontal > 0) {
      widget = Padding(
        padding: EdgeInsets.only(left: box.margin.left, right: box.margin.right),
        child: widget,
      );
    }
    return (widget: widget, before: box.margin.top, after: box.margin.bottom);
  }

  /// [column], with the room its first and last margins ask for within it.
  Widget _filled(List<_Block> blocks, Look look) {
    final first = blocks.first.before;
    final last = blocks.last.after;
    final widget = column(blocks, look);
    return first == 0 && last == 0
        ? widget
        : Padding(
            padding: EdgeInsets.only(top: first, bottom: last),
            child: widget,
          );
  }

  static int _span(HtmlElement cell, String name, int most) =>
      (int.tryParse(cell.attributes[name]?.trim() ?? '') ?? 1).clamp(1, most);

  static TableCellBox _shorter(TableCellBox cell, int rows) => TableCellBox(
    row: cell.row,
    column: cell.column,
    columns: cell.columns,
    rows: rows - cell.row,
    width: cell.width,
    height: cell.height,
    vertical: cell.vertical,
    decoration: cell.decoration,
    child: cell.child,
  );

  // Pictures

  /// What an `<img>` shows; null for nothing at all.
  Widget? picture(HtmlElement element, Map<String, String> css, Look look) {
    final em = look.size;
    final width = length(css['width'], em) ?? attributeLength(element, 'width');
    // `height: auto` takes back what the attribute says.
    final said = length(css['height'], em) ?? (css.containsKey('height') ? null : attributeLength(element, 'height'));
    final height = switch (said) {
      Length(isPart: false, :final value) when value > 0 => value,
      _ => null,
    };
    final alt = (element.attributes['alt'] ?? '').trim();
    final source = _source(element);
    // A dot that only counts who reads.
    final isDot = (width?.value ?? 2) <= 1 && !(width?.isPart ?? false) && (height ?? 2) <= 1;
    Widget instead() => alt.isEmpty || isDot
        ? const SizedBox.shrink()
        : Text(alt, style: look.drawn.copyWith(fontStyle: FontStyle.italic));
    if (source == null) return alt.isEmpty || isDot ? null : instead();
    final pixels = width == null || width.isPart ? null : width.value;
    Widget widget = Image(
      image: source,
      width: pixels,
      height: height,
      fit: BoxFit.fill,
      semanticLabel: alt.isEmpty ? null : alt,
      excludeFromSemantics: alt.isEmpty,
      loadingBuilder: (context, child, progress) =>
          progress == null ? child : const Padding(padding: EdgeInsets.all(8), child: KSpinner(size: 18)),
      errorBuilder: (context, error, stack) => error is PictureTooLarge && alt.isEmpty && !isDot
          ? Text(
              AppLocalizations.of(context).mailText.pictureTooLarge,
              style: look.drawn.copyWith(fontStyle: FontStyle.italic),
            )
          : instead(),
    );
    if (pixels != null && height != null && pixels > 0) {
      // Where there is less room than it says, a picture keeps its shape.
      widget = SizedBox(
        width: pixels,
        child: AspectRatio(aspectRatio: pixels / height, child: widget),
      );
    }
    widget = PictureBox(child: widget);
    if ((width?.isPart ?? false) || css.containsKey('max-width')) {
      widget = SizedBlock(width: width, maxWidth: length(css['max-width'], em), shrink: width == null, child: widget);
    }
    return _titled(element, widget);
  }

  ImageProvider? _source(HtmlElement element) {
    final source = element.attributes['src']?.trim() ?? '';
    if (source.length > 5 && source.substring(0, 5).toLowerCase() == 'data:') {
      return DataPicture.of(source, state._room);
    }
    final uri = remote ? remotePicture(element) : null;
    return uri == null ? null : RemotePicture(uri, state._room);
  }

  /// What `title` says, on one line and in short: it is shown on top of the app.
  static String titleOf(HtmlElement element) {
    final title = (element.attributes['title'] ?? '').split(RegExp(r'\s+')).where((word) => word.isNotEmpty).join(' ');
    return title.characters.length > 200 ? '${title.characters.take(200)}…' : title;
  }

  static Widget _titled(HtmlElement element, Widget child) {
    final title = titleOf(element);
    return title.isEmpty ? child : KTooltip(message: title, child: child);
  }
}

/// Text and what stands in it, until a block comes.
class _Flow {
  _Flow(this.drawing, this.look);

  final _Drawing drawing;
  final Look look;
  final _done = <_Block>[];

  final _spans = <InlineSpan>[];

  /// A space is still to be written, before the next word on this line.
  TextStyle? _space;
  String? _spaceLink;

  /// Nothing stands on this line yet.
  bool _isStart = true;

  /// The last line was ended by a `<br>` with nothing after it: the line's end that is not drawn.
  bool _hasBreak = false;

  void add(HtmlNode node, Look look) {
    switch (node) {
      case HtmlText(:final text):
        _text(text, look);
      case HtmlElement():
        _element(node, look);
    }
  }

  void _element(HtmlElement element, Look look) {
    final css = stylesOf(element);
    if (_Drawing.isHidden(element, css)) return;
    final name = element.name;
    switch (name) {
      case 'br':
        _break(look);
        return;
      case 'img':
        final picture = drawing.picture(element, css, look);
        if (picture == null) return;
        if (css['display']?.toLowerCase() == 'block') {
          _flush();
          final centred = Box.of(css, element, look).centred;
          final align = centred ? Alignment.topCenter : look.blockAlign ?? Alignment.topLeft;
          _done.add((
            widget: SizedBlock(
              align: align,
              child: Align(alignment: align, heightFactor: 1, child: _tapped(picture, look)),
            ),
            before: 0,
            after: 0,
          ));
        } else {
          _inline(_tapped(picture, look), look, element.attributes['align'] ?? css['vertical-align']);
        }
        return;
      case 'wbr':
        _spans.add(const TextSpan(text: '\u200B'));
        return;
      case 'input' || 'col' || 'colgroup' || 'param' || 'source' || 'area' || 'map':
        return;
    }
    final display = css['display']?.toLowerCase();
    if (_blocks.contains(name) ? display != 'inline' && display != 'inline-block' : _isBlock(display)) {
      _flush();
      _done.add(drawing.block(element, css, look));
      return;
    }
    final within = drawing.lookWithin(element, css, look);
    if (display == 'inline-block' || display == 'inline-table' || _hasEdges(element, css, within)) {
      _boxed(element, css, within, look);
      return;
    }
    final title = _Drawing.titleOf(element);
    if (title.isNotEmpty && const {'abbr', 'acronym', 'dfn'}.contains(name)) {
      final content = drawing.flowInLine(element.children, within);
      if (content.isNotEmpty) {
        _inline(
          KTooltip(
            message: title,
            child: SizedBlock(shrink: true, child: drawing.column(content, within)),
          ),
          look,
        );
      }
      return;
    }
    var inner = within;
    if (name != 'mark' && name != 'a') {
      // The background of a piece of a line.
      if (backgroundOf(css, element) case final colour?) {
        inner = within.copyWith(text: within.text.copyWith(backgroundColor: colour));
      }
    }
    if (name == 'q') _text('“', inner);
    if (name == 'sub' || name == 'sup') {
      _raised(element, inner, look, up: name == 'sup');
    } else {
      for (final child in element.children) {
        add(child, inner);
      }
    }
    if (name == 'q') _text('”', inner);
  }

  static bool _isBlock(String? display) =>
      const {'block', 'flex', 'grid', 'table', 'list-item', 'flow-root'}.contains(display);

  /// A link drawn as a button is a box within the line.
  static bool _hasEdges(HtmlElement element, Map<String, String> css, Look look) {
    if (css.isEmpty) return false;
    final box = Box.of(css, element, look);
    return box.padding.vertical > 4 || (box.decoration?.border != null && box.padding != EdgeInsets.zero);
  }

  void _boxed(HtmlElement element, Map<String, String> css, Look within, Look look) {
    final box = Box.of(css, element, within);
    final inner = drawing.flowInLine(element.children, within);
    if (inner.isEmpty && box.width == null) return;
    Widget widget = inner.isEmpty ? const SizedBox.shrink() : drawing.column(inner, within);
    if (box.inner != EdgeInsets.zero) widget = Padding(padding: box.inner, child: widget);
    if (box.decoration case final decoration?) widget = DecoratedBox(decoration: decoration, child: widget);
    final width = box.width;
    widget = SizedBlock(
      shrink: width == null,
      width: width == null || width.isPart ? width : Length(width.value + box.inner.horizontal),
      maxWidth: box.maxWidth,
      minHeight: box.height ?? 0,
      child: widget,
    );
    if (box.margin != EdgeInsets.zero) widget = Padding(padding: box.margin, child: widget);
    // The whole box leads where its text does.
    _inline(within.link != look.link ? _tapped(widget, within) : widget, look, css['vertical-align']);
  }

  void _raised(HtmlElement element, Look inner, Look look, {required bool up}) {
    drawing._raised++;
    final offset = drawing.raise(look, up: up);
    final content = drawing.flowInLine(element.children, inner);
    drawing._raised--;
    if (content.isEmpty) return;
    _writeSpace();
    _spans.add(
      WidgetSpan(
        alignment: PlaceholderAlignment.baseline,
        baseline: TextBaseline.alphabetic,
        child: Transform.translate(
          offset: Offset(0, offset),
          child: SizedBlock(shrink: true, child: drawing.column(content, inner)),
        ),
      ),
    );
    _isStart = false;
    _hasBreak = false;
  }

  Widget _tapped(Widget child, Look look) {
    final link = look.link;
    if (link == null) return child;
    return Semantics(
      link: true,
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: () => drawing.state.widget.onLink(link),
          child: child,
        ),
      ),
    );
  }

  void _inline(Widget child, Look look, [String? vertical]) {
    _writeSpace();
    _spans.add(
      WidgetSpan(
        alignment: switch (vertical?.trim().toLowerCase()) {
          'middle' || 'center' || 'absmiddle' => PlaceholderAlignment.middle,
          'top' || 'text-top' => PlaceholderAlignment.top,
          _ => PlaceholderAlignment.bottom,
        },
        child: child,
      ),
    );
    _isStart = false;
    _hasBreak = false;
  }

  void _text(String text, Look look) {
    // `font-size: 0` hides the space between pictures.
    if (look.size < 1) return;
    if (look.upperCase) text = text.toUpperCase();
    if (look.preformatted) {
      _writeSpace();
      final lines = text.replaceAll('\r\n', '\n').replaceAll('\r', '\n').replaceAll('\t', '    ');
      // The line's end right after `<pre>` is not part of it.
      final shown = _spans.isEmpty && _done.isEmpty && lines.startsWith('\n') ? lines.substring(1) : lines;
      if (shown.isEmpty) return;
      _write(shown, look);
      _isStart = shown.endsWith('\n');
      return;
    }
    final words = text.split(_white);
    if (words.length > 1 && words.first.isEmpty) _wantSpace(look);
    final joined = words.where((word) => word.isNotEmpty).join(' ');
    if (joined.isEmpty) return;
    _writeSpace();
    _write(joined, look);
    _isStart = false;
    if (words.last.isEmpty) _wantSpace(look);
  }

  static final _white = RegExp(r'[ \t\r\n\f]+');

  void _wantSpace(Look look) {
    if (_isStart || _space != null) return;
    _space = look.drawn;
    _spaceLink = look.link;
  }

  void _writeSpace() {
    if (_space case final style?) {
      _spans.add(TextSpan(text: ' ', style: style, recognizer: _recognizer(_spaceLink)));
    }
    _space = null;
  }

  void _write(String text, Look look) {
    _spans.add(
      TextSpan(
        text: text,
        style: look.drawn,
        recognizer: _recognizer(look.link),
        mouseCursor: look.link == null ? null : SystemMouseCursors.click,
      ),
    );
    _hasBreak = false;
  }

  TapGestureRecognizer? _recognizer(String? link) => link == null ? null : drawing.state.link(link);

  void _break(Look look) {
    _space = null;
    if (look.size < 1) return;
    _spans.add(TextSpan(text: '\n', style: look.drawn));
    _isStart = true;
    _hasBreak = true;
  }

  /// Ends the text before a block, or at the end.
  void _flush() {
    _space = null;
    _isStart = true;
    if (_spans.isEmpty) return;
    // A `<br>` at the end ends its line, but begins none.
    if (_hasBreak) {
      _spans.removeLast();
      if (_spans.isEmpty) _spans.add(const TextSpan(text: ' '));
    }
    _hasBreak = false;
    final spans = [..._spans];
    _spans.clear();
    // As high as a line of the text around, also for a `<br>` alone.
    final style = look.drawn;
    final hasText = spans.any((span) => span is TextSpan);
    _done.add((
      widget: Text.rich(
        TextSpan(children: spans),
        // Pictures alone stand without the room of a line of text.
        style: style.copyWith(decoration: TextDecoration.none, fontSize: hasText ? null : 1),
        textAlign: look.align,
      ),
      before: 0,
      after: 0,
    ));
  }

  List<_Block> finish() {
    _flush();
    return _done;
  }
}

/// Scrolls what is wider than the room; nothing else.
class _Sideways extends StatelessWidget {
  const _Sideways({required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) => SingleChildScrollView(
    scrollDirection: Axis.horizontal,
    primary: false,
    physics: const ClampingScrollPhysics(),
    child: child,
  );
}

/// `<details>`: its summary, and the rest when it was tapped.
class _Details extends StatefulWidget {
  const _Details({required this.isOpen, required this.summary, required this.content, required this.style});

  final bool isOpen;
  final Widget summary;
  final Widget Function() content;
  final TextStyle style;

  @override
  State<_Details> createState() => _DetailsState();
}

class _DetailsState extends State<_Details> {
  late bool _isOpen = widget.isOpen;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      Semantics(
        button: true,
        expanded: _isOpen,
        child: MouseRegion(
          cursor: SystemMouseCursors.click,
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTap: () => setState(() => _isOpen = !_isOpen),
            child: Row(
              children: [
                Icon(_isOpen ? KIcons.chevronDown : KIcons.chevronRight, size: 16, color: widget.style.color),
                const SizedBox(width: 6),
                Expanded(child: widget.summary),
              ],
            ),
          ),
        ),
      ),
      if (_isOpen) widget.content(),
    ],
  );
}

/// The mark of a list without an order, drawn: not every font has all three.
class _Bullet extends StatelessWidget {
  const _Bullet(this.kind, this.style);

  final String kind;
  final TextStyle style;

  @override
  Widget build(BuildContext context) => SizedBox(
    height: MediaQuery.textScalerOf(context).scale(style.fontSize!) * (style.height ?? 1.2),
    child: Align(
      alignment: Alignment.centerRight,
      child: Container(
        width: 5,
        height: 5,
        decoration: BoxDecoration(
          color: kind == 'circle' ? null : style.color,
          border: kind == 'circle' ? Border.all(color: style.color!) : null,
          shape: kind == 'square' ? BoxShape.rectangle : BoxShape.circle,
        ),
      ),
    ),
  );
}
