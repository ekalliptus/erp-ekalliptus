import 'package:flutter/material.dart';

import '../../core/theme/eucalyptus_theme.dart';
import '../../core/utils/formatters.dart';
import 'pos_cart.dart';
import 'pos_register_screen.dart' show posPaymentMethods;

/// The cart pulled up from the bottom of the cashier screen.
///
/// Occupies most of the screen so the list of items, the total and the payment buttons are all
/// visible together; only the list of items scrolls.
class PosCartPanel extends StatelessWidget {
  const PosCartPanel({
    super.key,
    required this.lines,
    required this.canCreate,
    required this.flashKey,
    required this.onClose,
    required this.onQuantity,
    required this.onPay,
    this.onAddManualItem,
    this.onEditAddon,
    this.onEditJob,
  });

  final List<PosLine> lines;
  final bool canCreate;
  final String flashKey;
  final VoidCallback onClose;
  final void Function(PosLine line, int qty) onQuantity;
  final void Function(String method) onPay;

  /// Adds an item typed in by the cashier; absent when the user may not create sales.
  final VoidCallback? onAddManualItem;
  final void Function(PosLine line)? onEditAddon;

  /// Lets the cashier change the options of a job on the cart.
  final void Function(PosLine line)? onEditJob;

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    final totals = posTotals(lines);
    return Positioned.fill(
      child: Material(
        color: Colors.black.withValues(alpha: 0.45),
        child: Align(
          alignment: Alignment.bottomCenter,
          child: Material(
            color: t.surface,
            borderRadius:
                BorderRadius.vertical(top: Radius.circular(t.radiusXl)),
            clipBehavior: Clip.antiAlias,
            // Fills the screen it is shown in, which may be shorter than the device.
            child: FractionallySizedBox(
              heightFactor: 0.92,
              child: Column(
                children: [
                  _buildHeader(context),
                  Expanded(
                      child: lines.isEmpty
                          ? _buildEmpty(context)
                          : _buildList(context)),
                  _buildFooter(context, totals),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildHeader(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 10, 8, 6),
      child: Row(
        children: [
          Expanded(
            child: Text('Keranjang',
                style: Theme.of(context)
                    .textTheme
                    .titleLarge
                    ?.copyWith(fontWeight: FontWeight.w700)),
          ),
          if (onAddManualItem != null)
            IconButton(
                tooltip: 'Item manual',
                onPressed: onAddManualItem,
                icon: const Icon(Icons.playlist_add_rounded)),
          IconButton(
              tooltip: 'Tutup keranjang',
              onPressed: onClose,
              icon: const Icon(Icons.keyboard_arrow_down_rounded)),
        ],
      ),
    );
  }

  Widget _buildEmpty(BuildContext context) {
    return Center(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          Icon(Icons.shopping_bag_outlined,
              size: 40, color: EucalyptusTokens.of(context).textMuted),
          const SizedBox(height: 8),
          Text('Keranjang kosong',
              style: Theme.of(context).textTheme.titleSmall),
          Text('Tutup panel ini lalu tekan produk.',
              style: Theme.of(context).textTheme.bodySmall),
        ],
      ),
    );
  }

  Widget _buildList(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    return ListView.separated(
      padding: const EdgeInsets.fromLTRB(16, 4, 8, 8),
      itemCount: lines.length,
      separatorBuilder: (_, __) => Divider(height: 1, color: t.border),
      itemBuilder: (context, index) {
        final line = lines[index];
        return Container(
          color: flashKey == line.key ? t.accentSoft : null,
          padding: const EdgeInsets.symmetric(vertical: 6),
          child: Row(
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(line.name,
                        maxLines: 2,
                        overflow: TextOverflow.ellipsis,
                        style: Theme.of(context)
                            .textTheme
                            .bodyLarge
                            ?.copyWith(fontWeight: FontWeight.w600)),
                    Text('${formatRupiah(line.price)} / ${line.unit}',
                        style: Theme.of(context).textTheme.bodySmall),
                    if (line.customAddon > 0)
                      Text(
                        'Patokan ${formatRupiah(line.basePrice)} + ${formatRupiah(line.customAddon)}',
                        style: Theme.of(context)
                            .textTheme
                            .labelSmall
                            ?.copyWith(color: t.textSecondary),
                      ),
                    if (line.allowCustomPrice && onEditAddon != null)
                      Align(
                        alignment: Alignment.centerLeft,
                        child: TextButton.icon(
                          onPressed: () => onEditAddon!(line),
                          style: TextButton.styleFrom(
                            padding: const EdgeInsets.symmetric(horizontal: 6),
                            minimumSize: const Size(44, 36),
                            tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                          ),
                          icon: const Icon(Icons.edit_outlined, size: 15),
                          label: const Text('Ubah tambahan'),
                        ),
                      ),
                    if (line.job != null) ...[
                      if (line.job!.summary.isNotEmpty)
                        Text(line.job!.summary,
                            maxLines: 2,
                            overflow: TextOverflow.ellipsis,
                            style: Theme.of(context)
                                .textTheme
                                .labelSmall
                                ?.copyWith(color: t.textSecondary)),
                      if (line.job!.error != null)
                        Text(line.job!.error!,
                            style: Theme.of(context)
                                .textTheme
                                .labelSmall
                                ?.copyWith(color: t.danger)),
                      if (onEditJob != null)
                        Align(
                          alignment: Alignment.centerLeft,
                          child: TextButton.icon(
                            onPressed: () => onEditJob!(line),
                            style: TextButton.styleFrom(
                              padding:
                                  const EdgeInsets.symmetric(horizontal: 6),
                              minimumSize: const Size(44, 36),
                              tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                            ),
                            icon: const Icon(Icons.tune_rounded, size: 15),
                            label: const Text('Ubah opsi'),
                          ),
                        ),
                    ],
                  ],
                ),
              ),
              // A job is one piece of work: it has no quantity, only its options can change.
              if (line.job != null)
                const SizedBox.shrink()
              else
                _QuantityButtons(line: line, onQuantity: onQuantity),
              // As wide as the amount, up to a share of the row, so that a large text size
              // cannot break it across lines.
              ConstrainedBox(
                constraints: BoxConstraints(
                    maxWidth: MediaQuery.sizeOf(context).width * 0.42),
                child: FittedBox(
                  fit: BoxFit.scaleDown,
                  alignment: Alignment.centerRight,
                  child: Text(
                    formatRupiah(line.total),
                    maxLines: 1,
                    style: Theme.of(context).textTheme.bodyLarge?.copyWith(
                        fontWeight: FontWeight.w700,
                        fontFeatures: const [FontFeature.tabularFigures()]),
                  ),
                ),
              ),
            ],
          ),
        );
      },
    );
  }

  Widget _buildFooter(BuildContext context, PosTotals totals) {
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 8, 16, 12),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.baseline,
            textBaseline: TextBaseline.alphabetic,
            children: [
              Text('Total', style: Theme.of(context).textTheme.bodyLarge),
              const Spacer(),
              Text(
                formatRupiah(totals.total),
                style: Theme.of(context).textTheme.headlineMedium?.copyWith(
                    fontWeight: FontWeight.w800,
                    fontFeatures: const [FontFeature.tabularFigures()]),
              ),
            ],
          ),
          const SizedBox(height: 10),
          Row(
            children: [
              for (final (index, method) in posPaymentMethods.indexed) ...[
                if (index > 0) const SizedBox(width: 8),
                Expanded(
                  child: _PayButton(
                    label: method.$2,
                    icon: method.$3,
                    enabled: canCreate && lines.isNotEmpty,
                    onTap: () => onPay(method.$1),
                  ),
                ),
              ],
            ],
          ),
        ],
      ),
    );
  }
}

/// Minus, the quantity, and plus: large enough to hit without looking.
class _QuantityButtons extends StatelessWidget {
  const _QuantityButtons({required this.line, required this.onQuantity});

  final PosLine line;
  final void Function(PosLine line, int qty) onQuantity;

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    Widget step(String tooltip, IconData icon, int next) => IconButton(
          tooltip: tooltip,
          onPressed: () => onQuantity(line, next),
          iconSize: 22,
          style: IconButton.styleFrom(
            minimumSize: const Size(48, 48),
            side: BorderSide(color: t.borderStrong),
            shape: RoundedRectangleBorder(
                borderRadius: BorderRadius.circular(t.radiusMd)),
          ),
          icon: Icon(icon),
        );
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        step('Kurangi ${line.name}', Icons.remove_rounded, line.qty - 1),
        SizedBox(
          width: 40,
          child: Text(
            '${line.qty}',
            textAlign: TextAlign.center,
            style: Theme.of(context).textTheme.titleMedium?.copyWith(
                fontWeight: FontWeight.w800,
                fontFeatures: const [FontFeature.tabularFigures()]),
          ),
        ),
        step('Tambah ${line.name}', Icons.add_rounded, line.qty + 1),
      ],
    );
  }
}

class _PayButton extends StatelessWidget {
  const _PayButton(
      {required this.label,
      required this.icon,
      required this.enabled,
      required this.onTap});

  final String label;
  final IconData icon;
  final bool enabled;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    final style = OutlinedButton.styleFrom(
      minimumSize: const Size.fromHeight(60),
      // Four buttons share a row, so the padding leaves the label most of the width.
      padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 8),
      foregroundColor: t.textPrimary,
      side: BorderSide(color: t.borderStrong),
      shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(t.radiusMd)),
    );
    // The icon above the label: side by side they do not fit in a quarter of a narrow phone.
    return OutlinedButton(
      style: style,
      onPressed: enabled ? onTap : null,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          Icon(icon, size: 20, color: enabled ? t.accent : null),
          const SizedBox(height: 4),
          FittedBox(fit: BoxFit.scaleDown, child: Text(label)),
        ],
      ),
    );
  }
}
