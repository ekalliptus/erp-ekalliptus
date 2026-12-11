import 'dart:async';
import 'dart:math';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import '../../core/utils/formatters.dart';
import '../common/erp_widgets.dart';
import 'printer_maintenance.dart';
import 'printer_providers.dart';

/// The maintenance tab of the printer screen: what this printer can do, and what has been done to it.
class PrinterMaintenanceTab extends ConsumerStatefulWidget {
  final Map<String, String> deviceNames;
  final String initialDeviceId;
  final bool canMaintain;

  const PrinterMaintenanceTab({
    super.key,
    required this.deviceNames,
    required this.initialDeviceId,
    required this.canMaintain,
  });

  @override
  ConsumerState<PrinterMaintenanceTab> createState() => _PrinterMaintenanceTabState();
}

class _PrinterMaintenanceTabState extends ConsumerState<PrinterMaintenanceTab> {
  late String _deviceId = widget.initialDeviceId;
  String? _pendingAction;
  // The last request sent, kept so a retry is the same run rather than a second cleaning.
  ({String action, String requestId})? _lastAttempt;
  bool _sending = false;
  Timer? _refreshTimer;

  @override
  void initState() {
    super.initState();
    _scheduleRefresh();
  }

  @override
  void dispose() {
    _refreshTimer?.cancel();
    super.dispose();
  }

  /// While a command is in progress the page follows it; otherwise it checks back now and then.
  void _scheduleRefresh() {
    _refreshTimer?.cancel();
    final overview = ref.read(printerMaintenanceProvider(_deviceId)).asData?.value;
    final busy = overview?.busy ?? false;
    _refreshTimer = Timer(Duration(seconds: busy ? 4 : 30), () {
      if (!mounted) return;
      ref.invalidate(printerMaintenanceProvider(_deviceId));
      _scheduleRefresh();
    });
  }

  void _selectDevice(String? id) {
    if (id == null || id == _deviceId) return;
    setState(() => _deviceId = id);
    _scheduleRefresh();
  }

  void _showMessage(String text) {
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(SnackBar(content: Text(text)));
  }

  Future<void> _confirmAndRun(String action) async {
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (dialogContext) => AlertDialog(
        title: Text(maintenanceActionLabel(action)),
        content: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(maintenanceActionNote(action)),
              const SizedBox(height: 8),
              const Text(
                'Pastikan printer menyala dan kertas tersedia. Perawatan tidak bisa dibatalkan setelah dimulai.',
              ),
            ],
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(dialogContext).pop(false),
            child: const Text('Batal'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(dialogContext).pop(true),
            child: const Text('Ya, jalankan'),
          ),
        ],
      ),
    );
    if (confirmed != true || !mounted) return;

    // A retry of the same action reuses its request id, so the ERP treats it as the same run.
    final retry = _lastAttempt;
    final requestId = retry != null && retry.action == action
        ? retry.requestId
        : _newRequestId();
    setState(() {
      _sending = true;
      _pendingAction = action;
    });
    try {
      final repo = ref.read(printerRepositoryProvider);
      await repo.requestMaintenance(_deviceId, action, requestId);
      _lastAttempt = null;
      if (!mounted) return;
      _showMessage('${maintenanceActionLabel(action)} dikirim ke printer.');
    } catch (err) {
      _lastAttempt = (action: action, requestId: requestId);
      if (!mounted) return;
      _showMessage(err.toString());
    } finally {
      if (mounted) {
        setState(() {
          _sending = false;
          _pendingAction = null;
        });
        ref.invalidate(printerMaintenanceProvider(_deviceId));
        _scheduleRefresh();
      }
    }
  }

  String _newRequestId() {
    final random = Random.secure();
    final bytes = List<int>.generate(16, (_) => random.nextInt(256));
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    final hex = bytes.map((b) => b.toRadixString(16).padLeft(2, '0')).join();
    return '${hex.substring(0, 8)}-${hex.substring(8, 12)}-${hex.substring(12, 16)}-'
        '${hex.substring(16, 20)}-${hex.substring(20)}';
  }

  @override
  Widget build(BuildContext context) {
    final overview = ref.watch(printerMaintenanceProvider(_deviceId));
    final t = Theme.of(context).textTheme;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          'Bersihkan nozzle, periksa kualitas cetak, dan selaraskan kepala cetak dari sini.',
          style: t.bodySmall,
        ),
        const SizedBox(height: 10),
        if (widget.deviceNames.length > 1) ...[
          DropdownButtonFormField<String>(
            initialValue: _deviceId,
            decoration: const InputDecoration(labelText: 'Printer'),
            items: [
              for (final id in widget.deviceNames.keys)
                DropdownMenuItem(value: id, child: Text(widget.deviceNames[id] ?? id)),
            ],
            onChanged: _selectDevice,
          ),
          const SizedBox(height: 10),
        ],
        overview.when(
          loading: () => const Padding(
            padding: EdgeInsets.symmetric(vertical: 24),
            child: Center(child: CircularProgressIndicator()),
          ),
          error: (err, _) => ErpErrorCard(
            message: err.toString(),
            onRetry: () => ref.invalidate(printerMaintenanceProvider(_deviceId)),
          ),
          data: (data) => _buildOverview(context, data),
        ),
      ],
    );
  }

  Widget _buildOverview(BuildContext context, PrintMaintenanceOverview overview) {
    final theme = Theme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (!widget.canMaintain)
          Padding(
            padding: const EdgeInsets.only(bottom: 10),
            child: Text(
              'Anda bisa melihat riwayat perawatan, tetapi tidak memiliki izin untuk menjalankannya. '
              'Minta Owner memberikan izin printer:maintain.',
              style: theme.textTheme.bodySmall,
            ),
          )
        else if (overview.busy)
          Padding(
            padding: const EdgeInsets.only(bottom: 10),
            child: Text(
              'Printer sedang menjalankan perawatan. Tindakan lain menunggu sampai selesai.',
              style: theme.textTheme.bodyMedium,
            ),
          ),
        for (final group in maintenanceGroups) ...[
          if (widget.canMaintain)
            _GroupCard(
              title: group.title,
              child: Column(
                children: [
                  for (final action in group.actions)
                    _ActionTile(
                      label: maintenanceActionLabel(action),
                      note: maintenanceActionNote(action),
                      reason: _reasonFor(action, overview),
                      busy: _sending && _pendingAction == action,
                      onRun: () => _confirmAndRun(action),
                    ),
                ],
              ),
            ),
          const SizedBox(height: 10),
        ],
        _GroupCard(
          title: 'Riwayat perawatan',
          child: overview.history.isEmpty
              ? const Padding(
                  padding: EdgeInsets.symmetric(vertical: 6),
                  child: Text('Belum ada perawatan yang dijalankan pada printer ini.'),
                )
              : Column(
                  children: [
                    for (final run in overview.history)
                      _HistoryTile(
                        label: maintenanceActionLabel(run.action),
                        who: run.requestedByName ?? 'Seseorang',
                        when: run.requestedAt,
                        status: maintenanceStatusLabel(run.status),
                        help: run.message ?? maintenanceStatusHelp(run.status),
                        isWarning: run.status == MaintenanceStatus.failed ||
                            run.status == MaintenanceStatus.needsScan ||
                            run.status == MaintenanceStatus.unknown,
                      ),
                  ],
                ),
        ),
      ],
    );
  }

  String? _reasonFor(String action, PrintMaintenanceOverview overview) {
    return maintenanceDisabledReason(
      available: overview.available,
      busy: overview.busy,
      supported: overview.actions.contains(action),
      canMaintain: widget.canMaintain,
    );
  }

}

class _GroupCard extends StatelessWidget {
  final String title;
  final Widget child;

  const _GroupCard({required this.title, required this.child});

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Card(
      margin: EdgeInsets.zero,
      elevation: 0,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(12),
        side: BorderSide(color: theme.dividerColor),
      ),
      child: Padding(
        padding: const EdgeInsets.all(12),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(title, style: theme.textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w600)),
            const SizedBox(height: 6),
            child,
          ],
        ),
      ),
    );
  }
}

class _ActionTile extends StatelessWidget {
  final String label;
  final String note;
  final String? reason;
  final bool busy;
  final VoidCallback onRun;

  const _ActionTile({
    required this.label,
    required this.note,
    required this.reason,
    required this.busy,
    required this.onRun,
  });

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 6),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(label, style: theme.textTheme.bodyLarge?.copyWith(fontWeight: FontWeight.w600)),
          const SizedBox(height: 2),
          Text(note, style: theme.textTheme.bodySmall),
          if (reason != null) ...[
            const SizedBox(height: 4),
            Text(
              reason!,
              style: theme.textTheme.bodySmall?.copyWith(
                color: theme.colorScheme.error,
              ),
            ),
          ],
          const SizedBox(height: 6),
          Align(
            alignment: Alignment.centerLeft,
            child: FilledButton(
              // Off when it cannot run, so the reason next to it is the only thing to act on.
              onPressed: reason == null && !busy ? onRun : null,
              child: Text(busy ? 'Mengirim...' : 'Jalankan'),
            ),
          ),
        ],
      ),
    );
  }
}

class _HistoryTile extends StatelessWidget {
  final String label;
  final String who;
  final String? when;
  final String status;
  final String? help;
  final bool isWarning;

  const _HistoryTile({
    required this.label,
    required this.who,
    required this.when,
    required this.status,
    required this.help,
    required this.isWarning,
  });

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(label, style: theme.textTheme.bodyMedium?.copyWith(fontWeight: FontWeight.w600)),
              ),
              ErpBadge(
                label: status,
                tone: isWarning ? ErpBadgeTone.warning : ErpBadgeTone.success,
              ),
            ],
          ),
          const SizedBox(height: 2),
          Text(
            '$who · ${formatShortDateTime(when)}',
            style: theme.textTheme.bodySmall,
          ),
          if (help != null && help!.isNotEmpty) ...[
            const SizedBox(height: 4),
            Text(help!, style: theme.textTheme.bodySmall),
          ],
        ],
      ),
    );
  }
}
