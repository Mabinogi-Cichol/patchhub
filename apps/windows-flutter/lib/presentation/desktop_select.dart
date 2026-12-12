import 'package:flutter/material.dart';

class DesktopSelect extends StatefulWidget {
  const DesktopSelect({
    super.key,
    required this.label,
    required this.value,
    required this.options,
    required this.onSelected,
  });
  final String label, value;
  final List<({String value, String label})> options;
  final ValueChanged<String> onSelected;
  @override
  State<DesktopSelect> createState() => _DesktopSelectState();
}

class _DesktopSelectState extends State<DesktopSelect> {
  final menu = MenuController();
  final focus = FocusNode(), selectedFocus = FocusNode();

  @override
  void dispose() {
    focus.dispose();
    selectedFocus.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final reducedMotion = MediaQuery.disableAnimationsOf(context);
    return LayoutBuilder(
      builder: (ctx, constraints) => MenuAnchor(
        controller: menu,
        childFocusNode: focus,
        animated: !reducedMotion,
        crossAxisUnconstrained: false,
        reservedPadding: EdgeInsets.zero,
        onOpen: () {
          setState(() {});
          WidgetsBinding.instance.addPostFrameCallback((_) {
            if (mounted && menu.isOpen) selectedFocus.requestFocus();
          });
        },
        onClose: () => setState(() {}),
        alignmentOffset: const Offset(0, 8),
        style: MenuStyle(
          alignment: AlignmentDirectional.bottomStart,
          minimumSize: WidgetStatePropertyAll(Size(constraints.maxWidth, 0)),
          maximumSize: WidgetStatePropertyAll(Size(constraints.maxWidth, double.infinity)),
          backgroundColor: WidgetStatePropertyAll(
            scheme.brightness == Brightness.dark ? scheme.surfaceContainerHigh : scheme.surface,
          ),
          surfaceTintColor: const WidgetStatePropertyAll(Colors.transparent),
          elevation: const WidgetStatePropertyAll(8),
          shape: WidgetStatePropertyAll(
            RoundedRectangleBorder(
              borderRadius: BorderRadius.circular(10),
              side: BorderSide(color: scheme.outline),
            ),
          ),
        ),
        menuChildren: [
          for (final o in widget.options)
            MenuItemButton(
              focusNode: o.value == widget.value ? selectedFocus : null,
              onPressed: () => widget.onSelected(o.value),
              trailingIcon: o.value == widget.value ? const Icon(Icons.check, size: 18) : const SizedBox(width: 18),
              style: MenuItemButton.styleFrom(
                foregroundColor: scheme.onSurface,
                backgroundColor: o.value == widget.value ? scheme.primaryContainer : null,
                overlayColor: scheme.onSurface.withValues(alpha: 0.12),
                padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
              ),
              child: Text(o.label),
            ),
        ],
        builder: (ctx, controller, _) => Semantics(
          label: widget.label,
          expanded: controller.isOpen,
          child: SizedBox(
            width: constraints.maxWidth,
            child: OutlinedButton(
              key: const ValueKey('desktop-select-field'),
              focusNode: focus,
              onPressed: () => controller.isOpen ? controller.close() : controller.open(),
              style: ButtonStyle(
                foregroundColor: WidgetStatePropertyAll(scheme.onSurface),
                backgroundColor: WidgetStatePropertyAll(scheme.surfaceContainer),
                padding: const WidgetStatePropertyAll(EdgeInsets.all(14)),
                shape: WidgetStatePropertyAll(RoundedRectangleBorder(borderRadius: BorderRadius.circular(10))),
                side: WidgetStateProperty.resolveWith(
                  (states) => BorderSide(
                    color: states.contains(WidgetState.focused) ? scheme.secondary : scheme.outlineVariant,
                    width: states.contains(WidgetState.focused) ? 2 : 1,
                  ),
                ),
              ),
              child: Row(
                children: [
                  Expanded(
                    child: Text(
                      widget.options.firstWhere((o) => o.value == widget.value).label,
                      style: Theme.of(ctx).textTheme.bodyLarge,
                    ),
                  ),
                  const SizedBox(width: 12),
                  AnimatedRotation(
                    turns: controller.isOpen ? 0.5 : 0,
                    duration: reducedMotion ? Duration.zero : const Duration(milliseconds: 180),
                    curve: Curves.easeOutCubic,
                    child: const Icon(Icons.expand_more, size: 20),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
