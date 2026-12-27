// SPDX-License-Identifier: MIT

import 'package:url_launcher/url_launcher.dart';

import 'package:kernoid_l10n/l10n/app_localizations.dart';
import 'package:kernoid_ui/ui.dart';

import 'html/link.dart';
import 'html/reader.dart';
import 'html/view.dart';
import 'l10n/mail_text.dart';

/// The HTML of an email, drawn as Flutter widgets: nothing in it runs, and nothing is loaded from the internet until
/// the user asks for its images. Files and assets of the device are never shown; a link opens only after the user saw
/// where it goes.
class HtmlBody extends StatefulWidget {
  const HtmlBody({super.key, required this.html, this.onMailto, this.onText});

  final String html;

  /// A `mailto:` link was followed: write to its address.
  final void Function(String address)? onMailto;

  /// The mail is too large to draw, and its reader wants its text instead.
  final VoidCallback? onText;

  @override
  State<HtmlBody> createState() => _HtmlBodyState();
}

class _HtmlBodyState extends State<HtmlBody> {
  bool _remote = false;
  late HtmlTree _tree = _read();

  HtmlTree _read() => readHtml(widget.html, nodes: maxNodes, text: maxText);

  /// Whether the HTML has images from the internet, to offer loading them.
  late bool _hasRemote = hasRemotePictures(_tree);

  @override
  void didUpdateWidget(HtmlBody old) {
    super.didUpdateWidget(old);
    if (old.html == widget.html) return;
    // Another mail: what was allowed for the last one does not hold for it.
    _remote = false;
    _tree = _read();
    _hasRemote = hasRemotePictures(_tree);
  }

  Future<void> _tap(String url) async {
    final uri = Uri.tryParse(url.trim());
    if (uri == null) return;
    if (uri.scheme == 'mailto') {
      widget.onMailto?.call(_decoded(uri.path));
      return;
    }
    if (uri.scheme != 'https' && uri.scheme != 'http') return;
    final l = AppLocalizations.of(context);
    final target = LinkTarget.of(uri);
    if (target == null) return KToast.show(context, l.mailText.linkInvalid);
    final open = await showKDialog<bool>(
      context,
      builder: (context) => KDialog(
        title: l.mailText.openLink,
        scrollable: true,
        // The address itself: the text of a link may say anything.
        content: _Target(target),
        actions: [
          KButton(tone: KTone.quiet, onPressed: () => Navigator.of(context).pop(false), label: l.cancel),
          KButton(
            tone: KTone.primary,
            key: const ValueKey('open-link'),
            onPressed: () => Navigator.of(context).pop(true),
            label: l.open,
          ),
        ],
      ),
    );
    if (open ?? false) await launchUrl(target.uri, mode: LaunchMode.externalApplication);
    return;
  }

  @override
  Widget build(BuildContext context) {
    final l = AppLocalizations.of(context);
    if (_tree.isCut) {
      return KCard(
        child: _Notice(
          icon: KIcons.alignLeft,
          text: l.mailText.mailTooLarge,
          action: widget.onText == null
              ? null
              : KButton(
                  key: const ValueKey('show-text'),
                  tone: KTone.quiet,
                  onPressed: widget.onText,
                  label: l.mailText.asText,
                ),
        ),
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (_hasRemote && !_remote)
          KCard(
            margin: const EdgeInsets.only(bottom: 12),
            child: _Notice(
              icon: KIcons.imageOff,
              text: l.mailText.imagesBlocked,
              action: KButton(
                tone: KTone.quiet,
                key: const ValueKey('load-images'),
                onPressed: () => setState(() => _remote = true),
                label: l.mailText.loadImages,
              ),
            ),
          ),
        // In a frame: what a mail draws may look like the app, and is seen to be the mail's.
        KCard(
          padding: const EdgeInsets.all(12),
          child: HtmlView(tree: _tree, remote: _remote, onLink: _tap),
        ),
      ],
    );
  }
}

/// What the app says of the mail, and what to do about it: beside it, or below where the window is narrow.
class _Notice extends StatelessWidget {
  const _Notice({required this.icon, required this.text, this.action});

  final IconData icon;
  final String text;
  final Widget? action;

  @override
  Widget build(BuildContext context) => Row(
    children: [
      Icon(icon),
      const SizedBox(width: 12),
      Expanded(
        child: Wrap(
          alignment: WrapAlignment.spaceBetween,
          crossAxisAlignment: WrapCrossAlignment.center,
          spacing: 12,
          runSpacing: 8,
          children: [
            Text(text, style: KText.body(context.k).copyWith(fontWeight: FontWeight.w500)),
            ?action,
          ],
        ),
      ),
    ],
  );
}

/// Where a link leads: the site by itself, as the one thing to look at, what may deceive about it, and the address.
class _Target extends StatelessWidget {
  const _Target(this.target);

  final LinkTarget target;

  @override
  Widget build(BuildContext context) {
    final k = context.k;
    final l = AppLocalizations.of(context);
    Widget warning(String key, String text) => Padding(
      padding: const EdgeInsets.only(bottom: 10),
      child: Row(
        key: ValueKey(key),
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Icon(KIcons.shieldAlert, size: 16, color: k.error),
          const SizedBox(width: 8),
          Expanded(
            child: Text(text, style: KText.small(k).copyWith(color: k.error)),
          ),
        ],
      ),
    );
    return KSelectable(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(l.mailText.linkLeadsTo, style: KText.small(k)),
          Text(
            target.host,
            key: const ValueKey('link-host'),
            style: KText.body(k).copyWith(fontSize: 18, fontWeight: FontWeight.w700),
          ),
          const SizedBox(height: 10),
          if (target.hasUser) warning('link-user', l.mailText.linkHasUser(target.host)),
          if (target.isInternational) warning('link-international', l.mailText.linkIsInternational),
          Text(target.address, style: KText.small(k)),
        ],
      ),
    );
  }
}

/// `path` without its percent signs – as it is, where they stand for nothing.
String _decoded(String path) {
  try {
    return Uri.decodeComponent(path);
  } on ArgumentError {
    return path;
  } on FormatException {
    return path;
  }
}
