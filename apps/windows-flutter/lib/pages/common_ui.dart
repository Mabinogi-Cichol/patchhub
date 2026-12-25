import 'package:flutter/material.dart';

import '../i18n/app_i18n.dart';

ListView settingsList(BuildContext context, String id, String title, String description, List<Widget> children) =>
    ListView(
      key: PageStorageKey('settings-$id'),
      padding: const EdgeInsets.all(28),
      children: [
        Text(title, style: Theme.of(context).textTheme.headlineSmall),
        const SizedBox(height: 8),
        Text(description),
        ...children,
      ],
    );

void showSnack(BuildContext context, String text) {
  if (!context.mounted) return;
  ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(text)));
}

Future<bool> confirmDialog(
  BuildContext context, {
  required String title,
  required Widget content,
  required String confirmLabel,
}) async =>
    await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: Text(title),
        content: content,
        actions: [
          TextButton(onPressed: () => Navigator.pop(ctx, false), child: Text(tr('windows.common.cancel'))),
          FilledButton(onPressed: () => Navigator.pop(ctx, true), child: Text(confirmLabel)),
        ],
      ),
    ) ==
    true;

String formatBinaryBytes(num bytes, {int decimals = 2}) {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  var value = bytes.toDouble();
  var unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return '${value.toStringAsFixed(unit == 0 ? 0 : decimals)} ${units[unit]}';
}

Widget borderedBox(
  BuildContext context, {
  Key? key,
  EdgeInsetsGeometry padding = const EdgeInsets.all(16),
  double radius = 12,
  Color? color,
  Color? borderColor,
  required Widget child,
}) => Container(
  key: key,
  padding: padding,
  decoration: BoxDecoration(
    color: color,
    borderRadius: BorderRadius.circular(radius),
    border: Border.all(color: borderColor ?? Theme.of(context).colorScheme.outlineVariant),
  ),
  child: child,
);

Widget paddedCard({
  Key? key,
  EdgeInsetsGeometry padding = const EdgeInsets.all(24),
  Color? color,
  EdgeInsetsGeometry? margin,
  required Widget child,
}) => Card(
  key: key,
  color: color,
  margin: margin,
  child: Padding(padding: padding, child: child),
);

Widget refreshActionButton({
  Key? key,
  required VoidCallback? onPressed,
  required String label,
  bool loading = false,
  TextStyle? textStyle,
}) => OutlinedButton.icon(
  key: key,
  onPressed: onPressed,
  icon: loading
      ? const SizedBox.square(dimension: 16, child: CircularProgressIndicator(strokeWidth: 2))
      : const Icon(Icons.refresh, size: 18),
  label: Text(label, style: textStyle),
);

Widget leftAligned(Widget child) => Align(alignment: Alignment.centerLeft, child: child);

Widget borderlessExpansionTile({
  Key? key,
  required Widget title,
  Widget? subtitle,
  Widget? trailing,
  EdgeInsetsGeometry? tilePadding,
  EdgeInsetsGeometry? childrenPadding,
  Alignment? expandedAlignment,
  CrossAxisAlignment? expandedCrossAxisAlignment,
  bool initiallyExpanded = false,
  bool maintainState = false,
  ValueChanged<bool>? onExpansionChanged,
  required List<Widget> children,
}) => ExpansionTile(
  key: key,
  shape: const Border(),
  collapsedShape: const Border(),
  tilePadding: tilePadding,
  childrenPadding: childrenPadding,
  expandedAlignment: expandedAlignment,
  expandedCrossAxisAlignment: expandedCrossAxisAlignment,
  initiallyExpanded: initiallyExpanded,
  maintainState: maintainState,
  onExpansionChanged: onExpansionChanged,
  title: title,
  subtitle: subtitle,
  trailing: trailing,
  children: children,
);
