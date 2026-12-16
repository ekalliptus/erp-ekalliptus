import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/providers/app_providers.dart';
import '../../core/theme/eucalyptus_theme.dart';
import '../../core/utils/formatters.dart';
import '../common/erp_widgets.dart';

const _statusLabel = {
  'pending_diagnosis': 'Menunggu diagnosa',
  'in_progress': 'Dikerjakan',
  'ready': 'Selesai dikerjakan',
  'invoiced': 'Ditagih',
  'cancelled': 'Dibatalkan',
};

const _openStatuses = ['pending_diagnosis', 'in_progress', 'ready'];

const _filters = [
  ('open', 'Terbuka'),
  ('invoiced', 'Ditagih'),
  ('cancelled', 'Dibatalkan'),
];

int _num(Object? value) => int.tryParse('$value') ?? 0;

/// Bottom sheet listing work orders. An open order can move to its next step, be cancelled, or be
/// handed back to the cashier for billing.
class PosWorkOrdersSheet extends ConsumerStatefulWidget {
  const PosWorkOrdersSheet({super.key});

  @override
  ConsumerState<PosWorkOrdersSheet> createState() => _PosWorkOrdersSheetState();
}

class _PosWorkOrdersSheetState extends ConsumerState<PosWorkOrdersSheet> {
  String _status = 'open';
  List<Map<String, dynamic>> _orders = const [];
  bool _loading = true;
  String? _error;

  /// The order whose status is being saved, and why the last change was refused.
  String? _busyId;
  String? _actionError;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    setState(() {
      _loading = true;
      _error = null;
    });
    try {
      final response =
          await ref.read(apiClientProvider).fetchWorkOrders(status: _status);
      if (!mounted) return;
      setState(() => _orders = ((response['work_orders'] as List?) ?? const [])
          .cast<Map<String, dynamic>>());
    } catch (err) {
      if (!mounted) return;
      setState(() => _error = err.toString());
    } finally {
      if (mounted) setState(() => _loading = false);
    }
  }

  Future<void> _setStatus(String id, String status, {String? reason}) async {
    setState(() {
      _busyId = id;
      _actionError = null;
    });
    try {
      await ref
          .read(apiClientProvider)
          .setWorkOrderStatus(id, status: status, cancelReason: reason);
      if (!mounted) return;
      await _load();
    } catch (err) {
      if (!mounted) return;
      setState(() => _actionError = err.toString());
    } finally {
      if (mounted) setState(() => _busyId = null);
    }
  }

  Future<void> _cancel(Map<String, dynamic> order) async {
    final reason = await showDialog<String>(
      context: context,
      builder: (_) => _CancelReasonDialog(woNumber: '${order['wo_number']}'),
    );
    if (!mounted || reason == null) return;
    await _setStatus('${order['id']}', 'cancelled', reason: reason);
  }

  /// What can happen next to an open order, mirroring the web page: bill it, start a job that waits
  /// for diagnosis, or mark a started one done. Cancelling sits on the card's first line.
  Widget _actions(Map<String, dynamic> order, String status) {
    final id = '${order['id']}';
    final busy = _busyId != null;
    const height = Size(0, 44);
    return Wrap(
      spacing: 8,
      runSpacing: 4,
      children: [
        FilledButton.tonal(
          key: ValueKey('bill-$id'),
          style: FilledButton.styleFrom(minimumSize: height),
          onPressed: busy ? null : () => Navigator.of(context).pop(order),
          child: const Text('Tagih'),
        ),
        if (status == 'pending_diagnosis')
          OutlinedButton(
            key: ValueKey('start-$id'),
            style: OutlinedButton.styleFrom(minimumSize: height),
            onPressed: busy ? null : () => _setStatus(id, 'in_progress'),
            child: const Text('Mulai dikerjakan'),
          ),
        if (status == 'in_progress')
          OutlinedButton(
            key: ValueKey('done-$id'),
            style: OutlinedButton.styleFrom(minimumSize: height),
            onPressed: busy ? null : () => _setStatus(id, 'ready'),
            child: const Text('Selesai dikerjakan'),
          ),
      ],
    );
  }

  Widget _tile(Map<String, dynamic> order) {
    final status = order['status']?.toString() ?? '';
    final open = _openStatuses.contains(status);
    // A job that waits for diagnosis quotes a range until the technician sets the price.
    final range = open &&
        order['estimate_min']?.toString() != order['estimate_max']?.toString();
    final amount = range
        ? '${formatRupiah(_num(order['estimate_min']))} - ${formatRupiah(_num(order['estimate_max']))}'
        : formatRupiah(_num(order['total_amount']));
    final t = EucalyptusTokens.of(context);
    final text = Theme.of(context).textTheme;
    // Stacked, not one row: a status badge beside the names leaves neither room on a 360dp phone.
    return Card(
      key: ValueKey('work-order-${order['id']}'),
      margin: const EdgeInsets.only(bottom: 8),
      child: Padding(
        padding: const EdgeInsets.all(12),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Container(
                  width: 40,
                  height: 40,
                  decoration: BoxDecoration(
                    color: t.accentSoft,
                    borderRadius: BorderRadius.circular(t.radiusMd),
                  ),
                  child: Icon(Icons.handyman_rounded,
                      color: open ? t.accent : t.textSecondary, size: 22),
                ),
                const SizedBox(width: 12),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        children: [
                          Expanded(
                            child: Text('${order['wo_number']}',
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: text.titleMedium
                                    ?.copyWith(fontWeight: FontWeight.w700)),
                          ),
                          // Same place on every card, away from the buttons that move the order on.
                          if (open)
                            TextButton(
                              key: ValueKey('cancel-${order['id']}'),
                              style: TextButton.styleFrom(
                                minimumSize: const Size(48, 40),
                                padding:
                                    const EdgeInsets.symmetric(horizontal: 8),
                                foregroundColor: t.danger,
                              ),
                              onPressed:
                                  _busyId != null ? null : () => _cancel(order),
                              child: const Text('Batalkan'),
                            ),
                        ],
                      ),
                      const SizedBox(height: 2),
                      Text('${order['customer_name']}',
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: text.bodyMedium),
                      Text('${order['device_label']}',
                          maxLines: 2,
                          overflow: TextOverflow.ellipsis,
                          style:
                              text.bodySmall?.copyWith(color: t.textSecondary)),
                      const SizedBox(height: 8),
                      // The status and the amount share the last line; a long range wraps under.
                      Wrap(
                        alignment: WrapAlignment.spaceBetween,
                        crossAxisAlignment: WrapCrossAlignment.center,
                        spacing: 8,
                        runSpacing: 4,
                        children: [
                          ErpBadge(
                            label: _statusLabel[status] ?? status,
                            tone: open
                                ? ErpBadgeTone.accent
                                : status == 'cancelled'
                                    ? ErpBadgeTone.neutral
                                    : ErpBadgeTone.success,
                          ),
                          Text(range ? 'Perkiraan $amount' : amount,
                              style: text.labelLarge
                                  ?.copyWith(fontWeight: FontWeight.w700)),
                        ],
                      ),
                    ],
                  ),
                ),
              ],
            ),
            // The buttons take the whole card width: beside the icon they wrap on a 360dp phone.
            if (open) ...[
              const SizedBox(height: 10),
              _actions(order, status),
            ],
          ],
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    return SafeArea(
      top: false,
      child: Padding(
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 0),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            ErpFilterPillBar<String>(
              options: [
                for (final f in _filters)
                  ErpFilterPillOption(value: f.$1, label: f.$2),
              ],
              selected: _status,
              onSelected: (status) {
                _status = status;
                _load();
              },
            ),
            if (_actionError != null)
              Padding(
                padding: const EdgeInsets.only(top: 8),
                child: Text(
                  _actionError!,
                  key: const ValueKey('work-order-action-error'),
                  style: Theme.of(context)
                      .textTheme
                      .bodySmall
                      ?.copyWith(color: t.danger),
                ),
              ),
            const SizedBox(height: 8),
            Flexible(
              child: _loading
                  ? Center(
                      child: CircularProgressIndicator(color: t.accent),
                    )
                  : _error != null
                      ? ErpErrorCard(message: _error!, onRetry: _load)
                      : _orders.isEmpty
                          ? const ErpEmptyCard(
                              title: 'Tidak ada work order',
                              description:
                                  'Order servis yang masih terbuka muncul di sini.',
                            )
                          : RefreshIndicator(
                              onRefresh: _load,
                              child: ListView.builder(
                                shrinkWrap: true,
                                itemCount: _orders.length,
                                itemBuilder: (_, i) => _tile(_orders[i]),
                              ),
                            ),
            ),
          ],
        ),
      ),
    );
  }
}

/// Asks why an order is cancelled; pops the reason, or null when the cashier changes their mind.
class _CancelReasonDialog extends StatefulWidget {
  const _CancelReasonDialog({required this.woNumber});

  final String woNumber;

  @override
  State<_CancelReasonDialog> createState() => _CancelReasonDialogState();
}

class _CancelReasonDialogState extends State<_CancelReasonDialog> {
  final _reason = TextEditingController();

  @override
  void dispose() {
    _reason.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final text = _reason.text.trim();
    return AlertDialog(
      title: Text('Batalkan ${widget.woNumber}?'),
      content: TextField(
        key: const ValueKey('cancel-reason'),
        controller: _reason,
        autofocus: true,
        maxLength: 300,
        decoration: const InputDecoration(
          labelText: 'Alasan pembatalan',
          hintText: 'Contoh: pelanggan batal setelah diagnosa',
        ),
        onChanged: (_) => setState(() {}),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Kembali'),
        ),
        FilledButton(
          key: const ValueKey('cancel-confirm'),
          style: FilledButton.styleFrom(
              backgroundColor: EucalyptusTokens.of(context).danger),
          onPressed:
              text.length < 3 ? null : () => Navigator.of(context).pop(text),
          child: const Text('Batalkan order'),
        ),
      ],
    );
  }
}
