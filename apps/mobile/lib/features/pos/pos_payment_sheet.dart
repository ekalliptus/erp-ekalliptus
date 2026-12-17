import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/providers/app_providers.dart';
import '../../core/theme/eucalyptus_theme.dart';
import '../../core/utils/formatters.dart';
import 'pos_cart.dart';
import 'pos_qris_code.dart';
import 'pos_register_screen.dart' show posPaymentMethods;

/// Takes the payment for a sale and records it. Closes with the saved sale, for the receipt.
class PosPaymentSheet extends ConsumerStatefulWidget {
  const PosPaymentSheet(
      {super.key,
      required this.lines,
      required this.method,
      required this.accountId,
      required this.warehouseId,
      this.save});

  final List<PosLine> lines;
  final String method;
  final String? accountId;
  final String? warehouseId;

  /// Records the payment some other way than a plain sale, as on a work order. Receives what the
  /// customer pays and the QRIS payment that paid it, if any, and returns the saved answer.
  final Future<Map<String, dynamic>> Function(int paid, String? qrisPaymentId)?
      save;

  @override
  ConsumerState<PosPaymentSheet> createState() => _PosPaymentSheetState();
}

class _PosPaymentSheetState extends ConsumerState<PosPaymentSheet> {
  String _digits = '';
  bool _saving = false;

  bool get _isCash => widget.method == 'cash';
  int get _paid => moneyFromDigits(_digits);
  int get _total => posTotals(widget.lines).total;
  bool get _missingAccount =>
      widget.accountId == null || widget.accountId!.isEmpty;

  String? get _blockReason {
    if (_missingAccount) {
      return 'Tidak ada akun kas yang aktif. Tambahkan akun di modul Keuangan.';
    }
    // Cash must have an explicit amount: an empty field is not a payment.
    return blockReason(widget.lines, _total, widget.method,
        _isCash ? (_paid == 0 ? null : _paid) : null);
  }

  /// The QRIS payment open for this sale, once the server made one.
  Map<String, dynamic>? _qrisPayment;

  /// What the customer pays: what was typed for cash, the total less the QRIS unique code, or
  /// the total for the other methods.
  int get _amountDue => _isCash
      ? _paid
      : int.tryParse('${_qrisPayment?['gross_amount']}') ?? _total;

  /// The total itself, the next round figure above it, and the common notes that cover it.
  List<int> get _quickAmounts {
    final total = _total;
    final round = total <= 50000 ? 50000 : (total / 50000).ceil() * 50000;
    return {total, round, 100000, 150000, 200000}
        .where((amount) => amount >= total)
        .toList()
      ..sort();
  }

  void _press(String key) {
    setState(() {
      if (key == 'clear') {
        _digits = '';
      } else if (key == 'back') {
        _digits = _digits.substring(0, _digits.length - 1);
      } else {
        _digits = pushKey(_digits, key);
      }
    });
  }

  void _setAmount(int amount) => setState(() => _digits = '$amount');

  Future<void> _confirm() async {
    final reason = _blockReason;
    if (reason != null || _saving) return;
    final account = widget.accountId;
    setState(() => _saving = true);
    try {
      final api = ref.read(apiClientProvider);
      final save = widget.save;
      final qrisPaymentId = _qrisPayment?['id']?.toString();
      final response = await (save != null
          ? save(_amountDue, qrisPaymentId)
          : api.createPosSale({
              if (widget.warehouseId != null)
                'warehouse_id': widget.warehouseId,
              'account_id': account,
              'paid_amount': _amountDue,
              'payment_method': widget.method,
              if (qrisPaymentId != null) 'qris_payment_id': qrisPaymentId,
              'items': [
                for (final line in widget.lines)
                  {
                    if (line.inventoryItemId != null)
                      'inventory_item_id': line.inventoryItemId,
                    if (line.sku != null) 'sku': line.sku,
                    'item_name': line.name,
                    'unit': line.unit,
                    'qty': line.qty,
                    'unit_price': line.price,
                  },
              ],
            }));
      if (!mounted) return;
      // The caller shows the receipt from this, so hand back the sale itself.
      final sale = response['sale'];
      Navigator.of(context)
          .pop(sale is Map ? Map<String, dynamic>.from(sale) : response);
    } catch (err) {
      if (!mounted) return;
      setState(() => _saving = false);
      _showMessage(err.toString());
    }
  }

  void _showMessage(String message) {
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(SnackBar(content: Text(message)));
  }

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    final method = posPaymentMethods.firstWhere((m) => m.$1 == widget.method,
        orElse: () => posPaymentMethods.first);
    final change = changeFor(_total, _paid);
    final shortBy = _total > _paid ? _total - _paid : 0;
    final reason = _blockReason;
    final screen = MediaQuery.sizeOf(context).height;
    // Most of the screen, so the total stays near the top and the confirm button is always
    // visible. A short screen gives all it can, or the last row of keys starts out of sight.
    final sheetHeight = math.max(screen * 0.86,
        math.min(600.0, screen - MediaQuery.paddingOf(context).top - 24));
    // Shorter keys on a short screen, so that all four rows fit without scrolling.
    final keyHeight = screen < 720 ? 48.0 : 56.0;

    return PopScope(
      canPop: !_saving,
      child: Padding(
        // Keeps the sheet above the keyboard when digits are typed on a hardware keyboard.
        padding:
            EdgeInsets.only(bottom: MediaQuery.viewInsetsOf(context).bottom),
        child: SizedBox(
          height: sheetHeight,
          child: Padding(
            padding: const EdgeInsets.fromLTRB(16, 8, 16, 16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Row(
                  children: [
                    Icon(method.$3, color: t.accent),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(method.$2,
                          style: Theme.of(context)
                              .textTheme
                              .titleMedium
                              ?.copyWith(fontWeight: FontWeight.w700)),
                    ),
                    IconButton(
                      tooltip: 'Tutup pembayaran',
                      onPressed:
                          _saving ? null : () => Navigator.of(context).pop(),
                      icon: const Icon(Icons.close_rounded),
                    ),
                  ],
                ),
                Expanded(
                  child: SingleChildScrollView(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        Text('Total tagihan',
                            textAlign: TextAlign.center,
                            style: Theme.of(context).textTheme.bodyMedium),
                        Text(
                          formatRupiah(_total),
                          textAlign: TextAlign.center,
                          style: Theme.of(context)
                              .textTheme
                              .headlineMedium
                              ?.copyWith(
                                  fontWeight: FontWeight.w800,
                                  fontFeatures: const [
                                FontFeature.tabularFigures()
                              ]),
                        ),
                        const SizedBox(height: 12),
                        Container(
                          padding: const EdgeInsets.symmetric(
                              horizontal: 16, vertical: 8),
                          decoration: BoxDecoration(
                              color: t.surfaceSubtle,
                              borderRadius: BorderRadius.circular(t.radiusMd)),
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Text(_isCash ? 'Uang diterima' : 'Dibayar',
                                  style: Theme.of(context).textTheme.bodySmall),
                              Text(
                                // Cash shows what was typed; the other methods show what is
                                // to collect, which is the total.
                                _amountDue == 0
                                    ? 'Rp 0'
                                    : formatRupiah(_amountDue),
                                style: Theme.of(context)
                                    .textTheme
                                    .headlineSmall
                                    ?.copyWith(
                                  fontWeight: FontWeight.w800,
                                  color: _amountDue == 0
                                      ? t.textMuted
                                      : t.textPrimary,
                                  fontFeatures: const [
                                    FontFeature.tabularFigures()
                                  ],
                                ),
                              ),
                            ],
                          ),
                        ),
                        if (widget.method == 'qris') ...[
                          const SizedBox(height: 12),
                          PosQrisPanel(
                            amount: _total,
                            booking: _saving,
                            onPayment: (payment) =>
                                setState(() => _qrisPayment = payment),
                            // The phone saw the money: book it as if Terima was pressed.
                            onPaid: _confirm,
                          ),
                        ],
                        if (_isCash) ...[
                          const SizedBox(height: 8),
                          SizedBox(
                            height: 48,
                            child: ListView.separated(
                              scrollDirection: Axis.horizontal,
                              itemCount: _quickAmounts.length,
                              separatorBuilder: (_, __) =>
                                  const SizedBox(width: 8),
                              itemBuilder: (context, index) {
                                final amount = _quickAmounts[index];
                                return ActionChip(
                                  label: Text(amount == _total
                                      ? 'Uang pas'
                                      : formatRupiah(amount)),
                                  onPressed: () => _setAmount(amount),
                                );
                              },
                            ),
                          ),
                          const SizedBox(height: 8),
                          Align(
                            alignment: Alignment.topCenter,
                            child: ConstrainedBox(
                              // Kept to a till-like width so the keys do not stretch on wide screens.
                              constraints: const BoxConstraints(maxWidth: 420),
                              child: SizedBox(
                                height: 4 * keyHeight + 3 * 6,
                                child: Column(
                                  children: [
                                    for (final row in const [
                                      ['1', '2', '3'],
                                      ['4', '5', '6'],
                                      ['7', '8', '9'],
                                      ['clear', '0', 'back']
                                    ])
                                      Expanded(
                                        child: Padding(
                                          padding:
                                              const EdgeInsets.only(bottom: 6),
                                          child: Row(
                                            children: [
                                              for (final key in row) ...[
                                                Expanded(
                                                    child: _KeyButton(
                                                        label: key,
                                                        onTap: () =>
                                                            _press(key))),
                                                if (key != row.last)
                                                  const SizedBox(width: 6),
                                              ],
                                            ],
                                          ),
                                        ),
                                      ),
                                  ],
                                ),
                              ),
                            ),
                          ),
                        ],
                        const SizedBox(height: 4),
                      ],
                    ),
                  ),
                ),
                if (_isCash) ...[
                  const SizedBox(height: 8),
                  // By the button and outside the part that scrolls, so that what to hand back
                  // stays in sight on a short screen with large text.
                  Text(
                    _paid >= _total && _paid > 0
                        ? 'Kembalian ${formatRupiah(change)}'
                        : 'Kurang ${formatRupiah(shortBy)}',
                    textAlign: TextAlign.center,
                    style: Theme.of(context).textTheme.titleMedium?.copyWith(
                      fontWeight: FontWeight.w700,
                      color:
                          _paid >= _total && _paid > 0 ? t.success : t.danger,
                      fontFeatures: const [FontFeature.tabularFigures()],
                    ),
                  ),
                ],
                if (reason != null) ...[
                  const SizedBox(height: 8),
                  Text(
                    reason,
                    key: const ValueKey('pos-reason'),
                    textAlign: TextAlign.center,
                    style: Theme.of(context)
                        .textTheme
                        .bodySmall
                        ?.copyWith(color: t.textMuted),
                  ),
                ],
                const SizedBox(height: 8),
                FilledButton(
                  onPressed: reason == null && !_saving ? _confirm : null,
                  style: FilledButton.styleFrom(
                      minimumSize: const Size.fromHeight(54)),
                  child: _saving
                      ? const SizedBox(
                          width: 20,
                          height: 20,
                          child: CircularProgressIndicator(strokeWidth: 2))
                      : Text('Terima ${formatRupiah(_amountDue)}'),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// A key of the on-screen number pad.
class _KeyButton extends StatelessWidget {
  const _KeyButton({required this.label, required this.onTap});

  final String label;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    final Widget content;
    if (label == 'clear') {
      content = Text('C',
          style: TextStyle(
              fontSize: 18, fontWeight: FontWeight.w700, color: t.danger));
    } else if (label == 'back') {
      content =
          Icon(Icons.backspace_outlined, size: 20, color: t.textSecondary);
    } else {
      content = Text(label,
          style: TextStyle(
              fontSize: 22, fontWeight: FontWeight.w700, color: t.textPrimary));
    }
    return OutlinedButton(
      onPressed: onTap,
      style: OutlinedButton.styleFrom(
        padding: EdgeInsets.zero,
        side: BorderSide(color: t.borderStrong),
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
      ),
      child: content,
    );
  }
}
