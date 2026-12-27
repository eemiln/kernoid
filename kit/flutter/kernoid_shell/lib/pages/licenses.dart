// SPDX-License-Identifier: MIT
import 'package:flutter/foundation.dart';
import 'package:kernoid_l10n/l10n/app_localizations.dart';
import 'package:kernoid_ui/ui.dart';

/// The way to the licences of what the app is made of ([LicensesPage]), for a page of settings.
class LicensesSection extends StatelessWidget {
  const LicensesSection({super.key});

  @override
  Widget build(BuildContext context) {
    final l = AppLocalizations.of(context);
    return KSection(
      title: l.licenses,
      icon: KIcons.fileText,
      description: l.licensesHint,
      child: Align(
        alignment: Alignment.centerLeft,
        child: KButton(
          key: const ValueKey('licenses'),
          label: l.licensesShow,
          onPressed: () => Navigator.of(context).push(KPageRoute<void>(builder: (_) => const LicensesPage())),
        ),
      ),
    );
  }
}

/// Everything others made that is in the app, by name, each with its licences: what Flutter's [LicenseRegistry] holds –
/// the Dart packages', and with them those the kit's packages name for the Rust side, the fonts and the icons
/// (`scripts/app-licenses.py` in kernoid/kernoid).
class LicensesPage extends StatefulWidget {
  const LicensesPage({super.key});

  @override
  State<LicensesPage> createState() => _LicensesPageState();
}

class _LicensesPageState extends State<LicensesPage> {
  List<MapEntry<String, List<LicenseEntry>>>? _packages;
  bool _failed = false;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    try {
      final packages = <String, List<LicenseEntry>>{};
      await for (final entry in LicenseRegistry.licenses) {
        for (final package in entry.packages) {
          (packages[package] ??= []).add(entry);
        }
      }
      final sorted = packages.entries.toList()..sort((a, b) => a.key.toLowerCase().compareTo(b.key.toLowerCase()));
      if (mounted) setState(() => _packages = sorted);
    } catch (_) {
      if (mounted) setState(() => _failed = true);
    }
  }

  @override
  Widget build(BuildContext context) {
    final l = AppLocalizations.of(context);
    final k = context.k;
    final packages = _packages;
    return KScaffold(
      background: k.bg,
      topBar: KTopBar(title: l.licenses),
      body: _failed
          ? Center(child: Text(l.licensesFailed, style: KText.body(k)))
          : packages == null
          ? const KLoading()
          : ListView.builder(
              itemCount: packages.length,
              itemBuilder: (context, i) {
                final MapEntry(key: name, value: entries) = packages[i];
                return KTappable(
                  key: ValueKey('licenses-$name'),
                  onTap: () => Navigator.of(context).push(
                    KPageRoute<void>(
                      builder: (_) => _LicensePage(name: name, entries: entries),
                    ),
                  ),
                  child: Padding(
                    padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 12),
                    child: Text(name, style: KText.body(k)),
                  ),
                );
              },
            ),
    );
  }
}

/// The licences of one package.
class _LicensePage extends StatelessWidget {
  const _LicensePage({required this.name, required this.entries});

  final String name;
  final List<LicenseEntry> entries;

  @override
  Widget build(BuildContext context) {
    final k = context.k;
    final paragraphs = [
      for (final (i, entry) in entries.indexed) ...[if (i > 0) null, ...entry.paragraphs],
    ];
    return KScaffold(
      background: k.bg,
      topBar: KTopBar(title: name),
      body: ListView.builder(
        padding: const EdgeInsets.all(20),
        itemCount: paragraphs.length,
        itemBuilder: (context, i) => switch (paragraphs[i]) {
          null => Container(height: 1, margin: const EdgeInsets.symmetric(vertical: 20), color: k.line),
          final paragraph => Padding(
            padding: EdgeInsetsDirectional.only(start: 16.0 * paragraph.indent.clamp(0, 6), bottom: 10),
            child: Text(
              paragraph.text,
              style: KText.small(k),
              textAlign: paragraph.indent == LicenseParagraph.centeredIndent ? TextAlign.center : null,
            ),
          ),
        },
      ),
    );
  }
}
