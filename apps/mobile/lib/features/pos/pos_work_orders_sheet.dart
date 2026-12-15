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

/// Bottom sheet listing work orders; tapping one that is still open hands it back to the cashier.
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
      child: InkWell(
        borderRadius: BorderRadius.circular(t.radiusLg),
        onTap: open ? () => Navigator.of(context).pop(order) : null,
        child: Padding(
          padding: const EdgeInsets.all(12),
          child: Row(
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
                    Text('${order['wo_number']}',
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: text.titleMedium
                            ?.copyWith(fontWeight: FontWeight.w700)),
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
