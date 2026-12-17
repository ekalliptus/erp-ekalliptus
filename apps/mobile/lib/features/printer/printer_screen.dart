import 'dart:async';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:image_picker/image_picker.dart';
import '../../core/rbac/rbac_state.dart';
import '../../core/theme/eucalyptus_theme.dart';
import '../../core/utils/formatters.dart';
import '../common/erp_widgets.dart';
import '../common/shimmer_skeleton.dart';
import '../shell/floating_nav_shell.dart';
import 'printer_job_detail_sheet.dart';
import 'printer_maintenance_tab.dart';
import 'printer_models.dart';
import 'printer_providers.dart';
import 'qr_matrix_widget.dart';

enum _PrinterTab { queue, pricing, devices, maintenance }

class PrinterScreen extends ConsumerStatefulWidget {
  final ErpProfile profile;

  const PrinterScreen({super.key, required this.profile});

  @override
  ConsumerState<PrinterScreen> createState() => _PrinterScreenState();
}

class _PrinterScreenState extends ConsumerState<PrinterScreen> {
  _PrinterTab _tab = _PrinterTab.queue;
  final TextEditingController _searchCtrl = TextEditingController();

  @override
  void initState() {
    super.initState();
    _searchCtrl.text = ref.read(printerSearchQueryProvider);
  }

  @override
  void dispose() {
    _searchCtrl.dispose();
    super.dispose();
  }

  void _refreshAll() {
    final canViewFinance = widget.profile.hasPermission('finance', 'view');
    ref.invalidate(printerDashboardProvider(canViewFinance));
    ref.invalidate(pendingPrintApprovalCountProvider);
  }

  ErpBadgeTone _toneForSeverity(String severity) {
    switch (severity) {
      case 'danger':
        return ErpBadgeTone.danger;
      case 'warning':
        return ErpBadgeTone.warning;
      case 'info':
        return ErpBadgeTone.info;
      default:
        return ErpBadgeTone.success;
    }
  }

  ErpBadgeTone _statusTone(String status) {
    switch (status) {
      case 'printed':
        return ErpBadgeTone.success;
      case 'pending_approval':
        return ErpBadgeTone.warning;
      case 'queued':
      case 'approved':
        return ErpBadgeTone.info;
      case 'printing':
        return ErpBadgeTone.accent;
      case 'rejected':
      case 'failed':
        return ErpBadgeTone.danger;
      default:
        return ErpBadgeTone.neutral;
    }
  }

  String _statusLabel(String status) {
    switch (status) {
      case 'pending_approval':
        return 'Menunggu';
      case 'queued':
        return 'Antre';
      case 'printing':
        return 'Mencetak';
      case 'printed':
        return 'Selesai';
      case 'rejected':
        return 'Ditolak';
      case 'failed':
        return 'Gagal';
      default:
        return status;
    }
  }

  Future<void> _openManualPrintSheet(PrintJobsBundle bundle) async {
    final created = await showModalBottomSheet<bool>(
      context: context,
      useRootNavigator: true,
      isScrollControlled: true,
      useSafeArea: true,
      backgroundColor: Colors.transparent,
      builder: (_) => _ManualPrintSheet(
        profile: widget.profile,
        pricingRules: bundle.pricingRules,
        devices: bundle.devices,
        financeAccounts: bundle.financeAccounts,
      ),
    );
    if (created == true) {
      _refreshAll();
    }
  }

  Future<void> _openPricingSheet(
    List<PrintPricingRule> rules, {
    PrintPricingRule? initialRule,
  }) async {
    final saved = await showModalBottomSheet<bool>(
      context: context,
      useRootNavigator: true,
      isScrollControlled: true,
      useSafeArea: true,
      backgroundColor: Colors.transparent,
      builder: (_) => _PricingEditSheet(
        existingRules: rules,
        initialRule: initialRule,
      ),
    );
    if (saved == true) {
      _refreshAll();
    }
  }

  Future<void> _openRegisterDeviceSheet() async {
    final result = await showModalBottomSheet<({PrintDevice device, String agentToken})>(
      context: context,
      useRootNavigator: true,
      isScrollControlled: true,
      useSafeArea: true,
      backgroundColor: Colors.transparent,
      builder: (_) => const _RegisterDeviceSheet(),
    );
    if (result != null && mounted) {
      _refreshAll();
      await _showTokenDialog(
        deviceName: result.device.deviceName,
        token: result.agentToken,
      );
    }
  }

  Future<void> _openEditDeviceSheet(PrintDevice device) async {
    final saved = await showModalBottomSheet<bool>(
      context: context,
      useRootNavigator: true,
      isScrollControlled: true,
      useSafeArea: true,
      backgroundColor: Colors.transparent,
      builder: (_) => _EditDeviceSheet(
        device: device,
        canViewFinance: widget.profile.hasPermission('finance', 'view'),
      ),
    );
    if (saved == true) {
      _refreshAll();
    }
  }

  Future<void> _rotateDeviceToken(PrintDevice device) async {
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text('Putar Token Bridge'),
        content: Text(
          'Token lama untuk "${device.deviceName}" akan langsung dicabut setelah token baru dibuat. Lanjutkan?',
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: const Text('Batal'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(true),
            child: const Text('Putar Token'),
          ),
        ],
      ),
    );
    if (confirmed != true || !mounted) return;
    try {
      final res = await ref.read(printerRepositoryProvider).rotateDeviceToken(device.id);
      _refreshAll();
      if (mounted) {
        await _showTokenDialog(deviceName: res.device.deviceName, token: res.agentToken);
      }
    } catch (err) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(err.toString())));
      }
    }
  }

  Future<void> _deleteDevice(PrintDevice device) async {
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text('Hapus Perangkat Bridge'),
        content: Text(
          'Hapus "${device.deviceName}" dari daftar perangkat bridge? Riwayat print job tetap tersimpan.',
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: const Text('Batal'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(true),
            child: const Text('Hapus'),
          ),
        ],
      ),
    );
    if (confirmed != true || !mounted) return;
    try {
      await ref.read(printerRepositoryProvider).deleteDevice(device.id);
      _refreshAll();
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text('Perangkat "${device.deviceName}" dihapus.')),
        );
      }
    } catch (err) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(err.toString())));
      }
    }
  }

  Future<void> _showTokenDialog({
    required String deviceName,
    required String token,
  }) async {
    await showDialog<void>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: Text('Token Bridge: $deviceName'),
        content: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            const Text(
              'Salin token ini sekarang dan tempel sebagai PRINT_AGENT_TOKEN di .env print-bridge. Token tidak ditampilkan lagi.',
            ),
            const SizedBox(height: 10),
            SelectableText(
              token,
              style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
            ),
          ],
        ),
        actions: [
          TextButton.icon(
            onPressed: () async {
              await Clipboard.setData(ClipboardData(text: token));
              if (ctx.mounted) {
                ScaffoldMessenger.of(ctx).showSnackBar(
                  const SnackBar(content: Text('Token bridge disalin.')),
                );
              }
            },
            icon: const Icon(Icons.copy, size: 16),
            label: const Text('Salin Token'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(),
            child: const Text('Tutup'),
          ),
        ],
      ),
    );
  }

  Future<void> _openWaControlSheet(PrintDevice device) async {
    await showModalBottomSheet<void>(
      context: context,
      useRootNavigator: true,
      isScrollControlled: true,
      useSafeArea: true,
      backgroundColor: Colors.transparent,
      builder: (_) => _WaControlSheet(
        deviceId: device.id,
        canViewFinance: widget.profile.hasPermission('finance', 'view'),
      ),
    );
    _refreshAll();
  }

  @override
  Widget build(BuildContext context) {
    if (!widget.profile.hasPermission('printer', 'view')) {
      return const Padding(
        padding: EdgeInsets.all(20),
        child: ErpEmptyCard(
          title: 'Akses Smart Printer Ditolak',
          description: 'Role Anda belum memiliki izin printer:view.',
        ),
      );
    }

    final t = EucalyptusTokens.of(context);
    final canViewFinance = widget.profile.hasPermission('finance', 'view');
    final canCreate = widget.profile.hasPermission('printer', 'create');
    final canUpdate = widget.profile.hasPermission('printer', 'update');
    final canDelete = widget.profile.hasPermission('printer', 'delete');
    final canMaintain = widget.profile.hasPermission('printer', 'maintain');
    final asyncBundle = ref.watch(printerDashboardProvider(canViewFinance));
    final dockPad = FloatingNavShell.dockClearance(context) + 16;

    return asyncBundle.when(
      loading: () => ShimmerScope(
        child: ListView(
          padding: EdgeInsets.fromLTRB(16, 16, 16, dockPad),
          children: const [
            SkeletonBox(height: 120),
            SizedBox(height: 12),
            SkeletonBox(height: 44),
            SizedBox(height: 12),
            SkeletonBox(height: 82),
            SizedBox(height: 10),
            SkeletonBox(height: 82),
          ],
        ),
      ),
      error: (err, _) => Padding(
        padding: const EdgeInsets.all(16),
        child: ErpErrorCard(
          message: err.toString(),
          onRetry: _refreshAll,
        ),
      ),
      data: (bundle) {
        final primaryDevice = bundle.devices.isNotEmpty
            ? (bundle.devices.where((d) => d.isOnline).isNotEmpty
                ? bundle.devices.firstWhere((d) => d.isOnline)
                : bundle.devices.first)
            : null;

        return RefreshIndicator(
          onRefresh: () async {
            _refreshAll();
            await ref.read(printerDashboardProvider(canViewFinance).future);
          },
          child: ListView(
            padding: EdgeInsets.fromLTRB(16, 14, 16, dockPad),
            children: [
              LayoutBuilder(
                builder: (context, constraints) {
                  final compact = constraints.maxWidth < 380;
                  final titleBlock = Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        'Smart Printer',
                        style: Theme.of(context).textTheme.titleLarge?.copyWith(
                              fontWeight: FontWeight.w700,
                            ),
                      ),
                      Text(
                        'Antrean WA, tarif kertas & HP Smart Tank 583',
                        style: Theme.of(context).textTheme.bodySmall,
                      ),
                    ],
                  );
                  if (compact) {
                    return Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Row(
                          children: [
                            Expanded(child: titleBlock),
                            IconButton(
                              tooltip: 'Segarkan',
                              onPressed: _refreshAll,
                              icon: const Icon(Icons.refresh),
                            ),
                          ],
                        ),
                        if (canCreate) ...[
                          const SizedBox(height: 8),
                          SizedBox(
                            width: double.infinity,
                            child: FilledButton.icon(
                              onPressed: () => _openManualPrintSheet(bundle),
                              icon: const Icon(Icons.upload_file_outlined, size: 18),
                              label: const Text('Cetak Manual'),
                            ),
                          ),
                        ],
                      ],
                    );
                  }
                  return Row(
                    children: [
                      Expanded(child: titleBlock),
                      IconButton(
                        tooltip: 'Segarkan',
                        onPressed: _refreshAll,
                        icon: const Icon(Icons.refresh),
                      ),
                      if (canCreate) ...[
                        const SizedBox(width: 4),
                        FilledButton.icon(
                          onPressed: () => _openManualPrintSheet(bundle),
                          icon: const Icon(Icons.upload_file_outlined, size: 18),
                          label: const Text('Cetak Manual'),
                        ),
                      ],
                    ],
                  );
                },
              ),
              const SizedBox(height: 12),
              _buildTabSwitcher(t, bundle),
              const SizedBox(height: 12),
              if (_tab == _PrinterTab.queue)
                ..._buildQueueTab(
                  context,
                  t: t,
                  bundle: bundle,
                  primaryDevice: primaryDevice,
                  canUpdate: canUpdate,
                ),
              if (_tab == _PrinterTab.pricing)
                ..._buildPricingTab(
                  context,
                  t: t,
                  bundle: bundle,
                  canUpdate: canUpdate,
                ),
              if (_tab == _PrinterTab.maintenance)
                PrinterMaintenanceTab(
                  deviceNames: {for (final device in bundle.devices) device.id: device.deviceName},
                  initialDeviceId: primaryDevice?.id ?? '',
                  canMaintain: canMaintain,
                ),
              if (_tab == _PrinterTab.devices)
                ..._buildDevicesTab(
                  context,
                  t: t,
                  bundle: bundle,
                  canCreate: canCreate,
                  canUpdate: canUpdate,
                  canDelete: canDelete,
                ),
            ],
          ),
        );
      },
    );
  }

  Widget _buildTabSwitcher(EucalyptusTokens t, PrintJobsBundle bundle) {
    return Container(
      padding: const EdgeInsets.all(4),
      decoration: BoxDecoration(
        color: t.surface,
        borderRadius: BorderRadius.circular(t.radiusMd),
        border: Border.all(color: t.border),
      ),
      child: Row(
        children: [
          _TabPill(
            label: 'Antrean (${bundle.jobs.length})',
            selected: _tab == _PrinterTab.queue,
            onTap: () => setState(() => _tab = _PrinterTab.queue),
          ),
          _TabPill(
            label: 'Tarif (${bundle.pricingRules.length})',
            selected: _tab == _PrinterTab.pricing,
            onTap: () => setState(() => _tab = _PrinterTab.pricing),
          ),
          _TabPill(
            label: 'Perangkat (${bundle.devices.length})',
            selected: _tab == _PrinterTab.devices,
            onTap: () => setState(() => _tab = _PrinterTab.devices),
          ),
          _TabPill(
            label: 'Perawatan',
            selected: _tab == _PrinterTab.maintenance,
            onTap: () => setState(() => _tab = _PrinterTab.maintenance),
          ),
        ],
      ),
    );
  }

  List<Widget> _buildQueueTab(
    BuildContext context, {
    required EucalyptusTokens t,
    required PrintJobsBundle bundle,
    required PrintDevice? primaryDevice,
    required bool canUpdate,
  }) {
    final currentStatus = ref.watch(printerStatusFilterProvider);
    final currentSource = ref.watch(printerSourceFilterProvider);

    return [
      _PrimaryDeviceCard(
        device: primaryDevice,
        canUpdate: canUpdate,
        toneForSeverity: _toneForSeverity,
        onManageWa: primaryDevice != null && canUpdate
            ? () => _openWaControlSheet(primaryDevice)
            : null,
      ),
      const SizedBox(height: 12),
      Row(
        children: [
          Expanded(
            child: _MiniKpiCard(
              label: 'Menunggu Approval',
              value: '${bundle.summary.pendingApproval}',
            ),
          ),
          const SizedBox(width: 8),
          Expanded(
            child: _MiniKpiCard(
              label: 'Antre / Cetak',
              value: '${bundle.summary.queued + bundle.summary.printing}',
            ),
          ),
        ],
      ),
      const SizedBox(height: 8),
      Row(
        children: [
          Expanded(
            child: _MiniKpiCard(
              label: 'Gagal Cetak',
              value: '${bundle.summary.failed}',
              highlightDanger: bundle.summary.failed > 0,
            ),
          ),
          const SizedBox(width: 8),
          Expanded(
            child: _MiniKpiCard(
              label: 'Omzet Hari Ini',
              value: formatRupiah(bundle.summary.revenueToday.toString()),
            ),
          ),
        ],
      ),
      const SizedBox(height: 12),
      TextField(
        controller: _searchCtrl,
        decoration: InputDecoration(
          hintText: 'Cari kode job, file, atau nama pelanggan...',
          prefixIcon: const Icon(Icons.search, size: 20),
          suffixIcon: _searchCtrl.text.isNotEmpty
              ? IconButton(
                  onPressed: () {
                    _searchCtrl.clear();
                    ref.read(printerSearchQueryProvider.notifier).state = '';
                  },
                  icon: const Icon(Icons.close, size: 18),
                )
              : null,
        ),
        onSubmitted: (v) {
          ref.read(printerSearchQueryProvider.notifier).state = v.trim();
        },
        onChanged: (v) {
          setState(() {});
          if (v.trim().isEmpty && ref.read(printerSearchQueryProvider).isNotEmpty) {
            ref.read(printerSearchQueryProvider.notifier).state = '';
          }
        },
      ),
      const SizedBox(height: 10),
      ErpFilterPillBar<String>(
        selected: currentStatus,
        options: const [
          ErpFilterPillOption(value: 'all', label: 'Semua Status'),
          ErpFilterPillOption(value: 'pending_approval', label: 'Menunggu'),
          ErpFilterPillOption(value: 'in_progress', label: 'Antre/Cetak'),
          ErpFilterPillOption(value: 'printed', label: 'Selesai'),
          ErpFilterPillOption(value: 'failed', label: 'Gagal'),
          ErpFilterPillOption(value: 'rejected', label: 'Ditolak'),
        ],
        onSelected: (v) => ref.read(printerStatusFilterProvider.notifier).state = v,
      ),
      const SizedBox(height: 8),
      ErpFilterPillBar<String>(
        selected: currentSource,
        options: const [
          ErpFilterPillOption(value: 'all', label: 'Semua Sumber'),
          ErpFilterPillOption(value: 'whatsapp', label: 'WhatsApp'),
          ErpFilterPillOption(value: 'manual_web', label: 'Web ERP'),
          ErpFilterPillOption(value: 'manual_mobile', label: 'Mobile'),
        ],
        onSelected: (v) => ref.read(printerSourceFilterProvider.notifier).state = v,
      ),
      const SizedBox(height: 12),
      if (bundle.jobs.isEmpty)
        const ErpEmptyCard(
          title: 'Antrean cetak kosong',
          description: 'Dokumen dari WhatsApp pribadi atau upload manual akan tampil di sini.',
        )
      else
        for (final job in bundle.jobs)
          Padding(
            padding: const EdgeInsets.only(bottom: 8),
            child: Card(
              child: InkWell(
                borderRadius: BorderRadius.circular(t.radiusLg),
                onTap: () {
                  showModalBottomSheet<void>(
                    context: context,
                    useRootNavigator: true,
                    isScrollControlled: true,
                    useSafeArea: true,
                    backgroundColor: Colors.transparent,
                    builder: (_) => PrinterJobDetailSheet(
                      jobId: job.id,
                      profile: widget.profile,
                      pricingRules: bundle.pricingRules,
                      devices: bundle.devices,
                      financeAccounts: bundle.financeAccounts,
                      onChanged: _refreshAll,
                    ),
                  );
                },
                child: Padding(
                  padding: const EdgeInsets.all(12),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        children: [
                          Icon(
                            job.fileMime.startsWith('image/')
                                ? Icons.image_outlined
                                : Icons.picture_as_pdf_outlined,
                            color: t.accent,
                          ),
                          const SizedBox(width: 10),
                          Expanded(
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                Text(
                                  '${job.jobCode} - ${job.fileName}',
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: Theme.of(context).textTheme.titleSmall?.copyWith(
                                        fontWeight: FontWeight.w700,
                                      ),
                                ),
                                const SizedBox(height: 2),
                                Text(
                                  '${job.customerName ?? job.customerPhone ?? 'Pelanggan'} | ${job.pagesToPrint} hal x ${job.copies} (${job.paperSize.toUpperCase()}) | ${formatRupiah(job.totalPrice.toString())}',
                                  maxLines: 2,
                                  overflow: TextOverflow.ellipsis,
                                  style: Theme.of(context).textTheme.bodySmall,
                                ),
                              ],
                            ),
                          ),
                          const SizedBox(width: 8),
                          ErpBadge(
                            label: _statusLabel(job.status),
                            tone: _statusTone(job.status),
                          ),
                        ],
                      ),
                      if (job.status == 'failed' &&
                          job.errorMessage != null &&
                          job.errorMessage!.trim().isNotEmpty) ...[
                        const SizedBox(height: 8),
                        Container(
                          width: double.infinity,
                          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
                          decoration: BoxDecoration(
                            color: t.dangerSoft,
                            borderRadius: BorderRadius.circular(t.radiusSm),
                          ),
                          child: Text(
                            job.errorMessage!,
                            maxLines: 2,
                            overflow: TextOverflow.ellipsis,
                            style: TextStyle(fontSize: 11, color: t.danger),
                          ),
                        ),
                      ],
                    ],
                  ),
                ),
              ),
            ),
          ),
    ];
  }

  List<Widget> _buildPricingTab(
    BuildContext context, {
    required EucalyptusTokens t,
    required PrintJobsBundle bundle,
    required bool canUpdate,
  }) {
    return [
      Row(
        mainAxisAlignment: MainAxisAlignment.spaceBetween,
        children: [
          Expanded(
            child: Text(
              'Tarif per halaman berdasarkan ukuran kertas & mode warna.',
              style: Theme.of(context).textTheme.bodySmall,
            ),
          ),
          if (canUpdate) ...[
            const SizedBox(width: 8),
            FilledButton.tonalIcon(
              onPressed: () => _openPricingSheet(bundle.pricingRules),
              icon: const Icon(Icons.edit_outlined, size: 16),
              label: const Text('Atur Tarif'),
            ),
          ],
        ],
      ),
      const SizedBox(height: 10),
      if (bundle.pricingRules.isEmpty)
        const ErpEmptyCard(
          title: 'Belum ada aturan tarif',
          description: 'Gunakan Atur Tarif untuk menetapkan harga cetak A4, F4, foto, atau duplex.',
        )
      else
        for (final rule in bundle.pricingRules)
          Padding(
            padding: const EdgeInsets.only(bottom: 8),
            child: ErpListRowCard(
              leadingIcon: Icons.payments_outlined,
              title:
                  '${rule.paperSize.toUpperCase()} - ${rule.colorMode == 'mono' ? 'Hitam Putih' : 'Warna'}',
              subtitle:
                  '${formatRupiah(rule.pricePerPage.toString())} / hal | Diskon duplex ${formatRupiah(rule.duplexDiscountPerPage.toString())}',
              trailing: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  ErpBadge(
                    label: rule.isActive ? 'Aktif' : 'Nonaktif',
                    tone: rule.isActive ? ErpBadgeTone.success : ErpBadgeTone.neutral,
                  ),
                  if (canUpdate)
                    IconButton(
                      tooltip: 'Ubah tarif',
                      onPressed: () => _openPricingSheet(bundle.pricingRules, initialRule: rule),
                      icon: const Icon(Icons.edit_outlined, size: 18),
                    ),
                ],
              ),
              onTap: canUpdate ? () => _openPricingSheet(bundle.pricingRules, initialRule: rule) : null,
            ),
          ),
    ];
  }

  List<Widget> _buildDevicesTab(
    BuildContext context, {
    required EucalyptusTokens t,
    required PrintJobsBundle bundle,
    required bool canCreate,
    required bool canUpdate,
    required bool canDelete,
  }) {
    return [
      Row(
        mainAxisAlignment: MainAxisAlignment.spaceBetween,
        children: [
          Expanded(
            child: Text(
              'Perangkat print-bridge Windows/PC lokal & sesi OpenWA.',
              style: Theme.of(context).textTheme.bodySmall,
            ),
          ),
          if (canCreate) ...[
            const SizedBox(width: 8),
            FilledButton.tonalIcon(
              onPressed: _openRegisterDeviceSheet,
              icon: const Icon(Icons.add, size: 16),
              label: const Text('Tambah Bridge'),
            ),
          ],
        ],
      ),
      const SizedBox(height: 10),
      if (bundle.devices.isEmpty)
        const ErpEmptyCard(
          title: 'Belum ada perangkat bridge',
          description: 'Tambahkan perangkat print-bridge agar WhatsApp dan antrean cetak lokal terhubung.',
        )
      else
        for (final dev in bundle.devices) ...[
          _DeviceManagementCard(
            device: dev,
            canUpdate: canUpdate,
            canDelete: canDelete,
            toneForSeverity: _toneForSeverity,
            onManageWa: () => _openWaControlSheet(dev),
            onEdit: () => _openEditDeviceSheet(dev),
            onRotateToken: () => _rotateDeviceToken(dev),
            onDelete: () => _deleteDevice(dev),
          ),
          const SizedBox(height: 10),
        ],
    ];
  }
}

class _TabPill extends StatelessWidget {
  final String label;
  final bool selected;
  final VoidCallback onTap;

  const _TabPill({
    required this.label,
    required this.selected,
    required this.onTap,
  });

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    return Expanded(
      child: InkWell(
        borderRadius: BorderRadius.circular(t.radiusSm),
        onTap: onTap,
        child: Container(
          padding: const EdgeInsets.symmetric(vertical: 10, horizontal: 6),
          decoration: BoxDecoration(
            color: selected ? t.accent : Colors.transparent,
            borderRadius: BorderRadius.circular(t.radiusSm),
          ),
          alignment: Alignment.center,
          child: Text(
            label,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(
              fontSize: 12,
              fontWeight: FontWeight.w600,
              color: selected ? t.onAccent : t.textSecondary,
            ),
          ),
        ),
      ),
    );
  }
}

class _PrimaryDeviceCard extends StatelessWidget {
  final PrintDevice? device;
  final bool canUpdate;
  final ErpBadgeTone Function(String severity) toneForSeverity;
  final VoidCallback? onManageWa;

  const _PrimaryDeviceCard({
    required this.device,
    required this.canUpdate,
    required this.toneForSeverity,
    this.onManageWa,
  });

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    final dev = device;
    if (dev == null) {
      return const ErpEmptyCard(
        title: 'Belum ada Bridge terdaftar',
        description: 'Buka tab Perangkat untuk mendaftarkan print-bridge lokal.',
      );
    }
    final health = getPrintDeviceHealth(dev);
    final reasonsText = formatPrintDeviceReasons(dev.printerStateReasons);
    final waConnected = dev.openwaStatus == 'connected';
    final waQrRequired = dev.openwaStatus == 'qr_required';

    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Icon(Icons.print_outlined, color: t.accent),
                const SizedBox(width: 8),
                Expanded(
                  child: Text(
                    dev.deviceName,
                    style: Theme.of(context).textTheme.titleMedium,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                  ),
                ),
              ],
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                ErpBadge(
                  label: health.label,
                  tone: toneForSeverity(health.severity),
                ),
                ErpBadge(
                  label: waConnected
                      ? 'OpenWA Terhubung'
                      : waQrRequired
                          ? 'OpenWA Perlu Scan QR'
                          : 'OpenWA Terputus',
                  tone: waConnected
                      ? ErpBadgeTone.success
                      : waQrRequired
                          ? ErpBadgeTone.warning
                          : ErpBadgeTone.neutral,
                ),
                if (dev.dryRunMode)
                  const ErpBadge(label: 'Mode Uji (Dry-Run)', tone: ErpBadgeTone.info),
              ],
            ),
            const SizedBox(height: 8),
            Text(
              '${dev.model} | IP: ${dev.host ?? 'Auto-discovery'} | mDNS: ${dev.mdnsHost ?? '-'}',
              style: Theme.of(context).textTheme.bodySmall,
            ),
            if (reasonsText != null) ...[
              const SizedBox(height: 8),
              Container(
                width: double.infinity,
                padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 7),
                decoration: BoxDecoration(
                  color: t.warningSoft,
                  borderRadius: BorderRadius.circular(t.radiusSm),
                ),
                child: Text(
                  'Peringatan Printer: $reasonsText',
                  style: TextStyle(fontSize: 12, fontWeight: FontWeight.w600, color: t.warning),
                ),
              ),
            ],
            if (dev.inkLevels.isNotEmpty) ...[
              const SizedBox(height: 12),
              _InkStatusGrid(device: dev),
            ],
            if (canUpdate && onManageWa != null) ...[
              const SizedBox(height: 10),
              OutlinedButton.icon(
                onPressed: onManageWa,
                icon: const Icon(Icons.qr_code_2, size: 18),
                label: Text(waConnected ? 'Kelola WhatsApp' : 'Sambungkan WhatsApp / QR'),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

class _InkStatusGrid extends StatelessWidget {
  final PrintDevice device;

  const _InkStatusGrid({required this.device});

  Color _inkBarColor(
    BuildContext context,
    String channel,
    String? fallbackHex,
    EucalyptusTokens t,
  ) {
    final isDark = Theme.of(context).brightness == Brightness.dark;
    switch (channel) {
      case 'cyan':
        return isDark ? const Color(0xFF22D3EE) : const Color(0xFF0E7490);
      case 'magenta':
        return isDark ? const Color(0xFFF472B6) : const Color(0xFFDB2777);
      case 'yellow':
        return isDark ? const Color(0xFFFACC15) : const Color(0xFFA16207);
      case 'black':
        return isDark ? const Color(0xFFCBD5E1) : const Color(0xFF1F2937);
      default:
        final raw = (fallbackHex ?? '').trim().replaceFirst('#', '');
        if (raw.length == 6) {
          final parsed = int.tryParse('FF$raw', radix: 16);
          if (parsed != null) return Color(parsed);
        }
        return t.accent;
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    final isTank = isTankPrinterModel(device.model);

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        LayoutBuilder(
          builder: (context, constraints) {
            final cols = constraints.maxWidth >= 460 ? 4 : 2;
            const gap = 8.0;
            final itemWidth = (constraints.maxWidth - gap * (cols - 1)) / cols;
            return Wrap(
              spacing: gap,
              runSpacing: gap,
              children: [
                for (final ink in device.inkLevels)
                  Builder(
                    builder: (context) {
                      final meta = describeInkMarker(ink, isTank: isTank);
                      final statusColor = meta.tone == 'danger'
                          ? t.danger
                          : meta.tone == 'warning'
                              ? t.warning
                              : t.textSecondary;
                      final barColor = _inkBarColor(context, meta.channel, ink.color, t);
                      return SizedBox(
                        width: itemWidth,
                        child: Container(
                          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 8),
                          decoration: BoxDecoration(
                            color: t.canvas,
                            borderRadius: BorderRadius.circular(t.radiusMd),
                            border: Border.all(color: t.border),
                          ),
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Row(
                                children: [
                                  Expanded(
                                    child: Text(
                                      meta.displayName,
                                      maxLines: 1,
                                      overflow: TextOverflow.ellipsis,
                                      style: TextStyle(
                                        fontSize: 12,
                                        fontWeight: FontWeight.w600,
                                        color: t.textPrimary,
                                      ),
                                    ),
                                  ),
                                  const SizedBox(width: 6),
                                  Text(
                                    meta.statusLabel,
                                    style: TextStyle(
                                      fontSize: 11,
                                      fontWeight: FontWeight.w600,
                                      color: statusColor,
                                    ),
                                  ),
                                ],
                              ),
                              const SizedBox(height: 6),
                              ClipRRect(
                                borderRadius: BorderRadius.circular(999),
                                child: LinearProgressIndicator(
                                  value: meta.fillFraction,
                                  minHeight: 6,
                                  backgroundColor: t.surfaceSubtle,
                                  valueColor: AlwaysStoppedAnimation<Color>(barColor),
                                ),
                              ),
                            ],
                          ),
                        ),
                      );
                    },
                  ),
              ],
            );
          },
        ),
        if (isTank) ...[
          const SizedBox(height: 6),
          Text(
            'Sensor seri Smart Tank hanya membaca status Normal/Rendah. Cek volume fisik di jendela tangki depan printer.',
            style: TextStyle(fontSize: 11, color: t.textSecondary),
          ),
        ],
      ],
    );
  }
}

class _DeviceManagementCard extends StatelessWidget {
  final PrintDevice device;
  final bool canUpdate;
  final bool canDelete;
  final ErpBadgeTone Function(String severity) toneForSeverity;
  final VoidCallback onManageWa;
  final VoidCallback onEdit;
  final VoidCallback onRotateToken;
  final VoidCallback onDelete;

  const _DeviceManagementCard({
    required this.device,
    required this.canUpdate,
    required this.canDelete,
    required this.toneForSeverity,
    required this.onManageWa,
    required this.onEdit,
    required this.onRotateToken,
    required this.onDelete,
  });

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    final health = getPrintDeviceHealth(device);
    final reasonsText = formatPrintDeviceReasons(device.printerStateReasons);

    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        device.deviceName,
                        style: Theme.of(context).textTheme.titleSmall?.copyWith(
                              fontWeight: FontWeight.w700,
                            ),
                      ),
                      Text(device.model, style: Theme.of(context).textTheme.bodySmall),
                    ],
                  ),
                ),
              ],
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                ErpBadge(
                  label: health.label,
                  tone: toneForSeverity(health.severity),
                ),
                ErpBadge(
                  label: device.connectivity.transportLabel,
                  tone: switch (device.connectivity.transport) {
                    'usb_and_wifi' => ErpBadgeTone.success,
                    'usb_only' => ErpBadgeTone.warning,
                    'wifi' => ErpBadgeTone.info,
                    _ => ErpBadgeTone.neutral,
                  },
                ),
                ErpBadge(
                  label: device.isActive ? 'Aktif' : 'Nonaktif',
                  tone: device.isActive ? ErpBadgeTone.info : ErpBadgeTone.neutral,
                ),
                if (device.dryRunMode)
                  const ErpBadge(label: 'Dry-Run', tone: ErpBadgeTone.warning),
                ErpBadge(
                  label: 'OpenWA: ${device.openwaStatus}',
                  tone: device.openwaStatus == 'connected'
                      ? ErpBadgeTone.success
                      : ErpBadgeTone.neutral,
                ),
              ],
            ),
            const SizedBox(height: 8),
            Text(
              'IP: ${device.host ?? 'Auto-discovery'} | mDNS: ${device.mdnsHost ?? '-'}',
              style: Theme.of(context).textTheme.bodySmall,
            ),
            if (device.lastCommandResult != null && device.lastCommandResult!.isNotEmpty) ...[
              const SizedBox(height: 4),
              Text(
                'Info perintah: ${device.lastCommandResult!}',
                style: Theme.of(context).textTheme.bodySmall,
              ),
            ],
            if (reasonsText != null) ...[
              const SizedBox(height: 6),
              Text(
                'Alert: $reasonsText',
                style: TextStyle(fontSize: 12, fontWeight: FontWeight.w600, color: t.warning),
              ),
            ],
            if (canUpdate || canDelete) ...[
              const SizedBox(height: 10),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  if (canUpdate)
                    OutlinedButton.icon(
                      onPressed: onManageWa,
                      icon: const Icon(Icons.qr_code_2, size: 16),
                      label: const Text('WhatsApp'),
                    ),
                  if (canUpdate)
                    OutlinedButton.icon(
                      onPressed: onEdit,
                      icon: const Icon(Icons.tune, size: 16),
                      label: const Text('Edit'),
                    ),
                  if (canUpdate)
                    OutlinedButton.icon(
                      onPressed: onRotateToken,
                      icon: const Icon(Icons.vpn_key_outlined, size: 16),
                      label: const Text('Putar Token'),
                    ),
                  if (canDelete)
                    OutlinedButton.icon(
                      onPressed: onDelete,
                      icon: Icon(Icons.delete_outline, size: 16, color: t.danger),
                      label: Text('Hapus', style: TextStyle(color: t.danger)),
                    ),
                ],
              ),
            ],
          ],
        ),
      ),
    );
  }
}

class _MiniKpiCard extends StatelessWidget {
  final String label;
  final String value;
  final bool highlightDanger;

  const _MiniKpiCard({
    required this.label,
    required this.value,
    this.highlightDanger = false,
  });

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    return Card(
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(label, style: Theme.of(context).textTheme.bodySmall, maxLines: 1),
            const SizedBox(height: 4),
            Text(
              value,
              style: Theme.of(context).textTheme.titleSmall?.copyWith(
                    fontWeight: FontWeight.w700,
                    color: highlightDanger ? t.danger : t.textPrimary,
                  ),
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
            ),
          ],
        ),
      ),
    );
  }
}

class _ManualPrintSheet extends ConsumerStatefulWidget {
  final ErpProfile profile;
  final List<PrintPricingRule> pricingRules;
  final List<PrintDevice> devices;
  final List<Map<String, dynamic>> financeAccounts;

  const _ManualPrintSheet({
    required this.profile,
    required this.pricingRules,
    required this.devices,
    required this.financeAccounts,
  });

  @override
  ConsumerState<_ManualPrintSheet> createState() => _ManualPrintSheetState();
}

class _ManualPrintSheetState extends ConsumerState<_ManualPrintSheet> {
  final ImagePicker _picker = ImagePicker();
  final _customerNameCtrl = TextEditingController();
  final _customerNoteCtrl = TextEditingController();
  final _pagesCtrl = TextEditingController(text: '1');

  PickedPrintDocument? _picked;
  String _paperSize = 'a4';
  String _colorMode = 'color';
  String _quality = 'normal';
  int _copies = 1;
  bool _autoApprove = true;
  bool _autoPostFinance = false;
  String? _deviceId;
  String? _accountId;
  bool _submitting = false;

  @override
  void initState() {
    super.initState();
    _customerNameCtrl.text = widget.profile.fullName;
    _autoApprove = widget.profile.hasPermission('printer', 'approve');
    if (widget.devices.isNotEmpty) {
      final online = widget.devices.where((d) => d.isOnline).toList();
      _deviceId = (online.isNotEmpty ? online.first : widget.devices.first).id;
    }
    if (widget.financeAccounts.isNotEmpty) {
      _accountId = widget.financeAccounts.first['id']?.toString();
    }
  }

  @override
  void dispose() {
    _customerNameCtrl.dispose();
    _customerNoteCtrl.dispose();
    _pagesCtrl.dispose();
    super.dispose();
  }

  Future<void> _pickDocument() async {
    try {
      final doc = await ref.read(printerRepositoryProvider).pickDocumentFromDevice();
      if (doc != null && mounted) {
        setState(() => _picked = doc);
      }
    } catch (err) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(err.toString())));
      }
    }
  }

  Future<void> _pickPhoto() async {
    try {
      final xfile = await _picker.pickImage(source: ImageSource.gallery);
      if (xfile == null) return;
      final bytes = await xfile.readAsBytes();
      if (bytes.length > 26_214_400) {
        if (mounted) {
          ScaffoldMessenger.of(context).showSnackBar(
            const SnackBar(content: Text('Ukuran gambar maksimal 25 MB.')),
          );
        }
        return;
      }
      final name = xfile.name.isNotEmpty ? xfile.name : 'foto-cetak.jpg';
      final lower = name.toLowerCase();
      final mime = lower.endsWith('.png')
          ? 'image/png'
          : lower.endsWith('.webp')
              ? 'image/webp'
              : 'image/jpeg';
      if (mounted) {
        setState(() {
          _picked = PickedPrintDocument(
            name: name,
            mime: mime,
            size: bytes.length,
            bytes: bytes,
          );
        });
      }
    } catch (err) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(err.toString())));
      }
    }
  }

  BigInt _estimateTotal() {
    BigInt unit = BigInt.from(1500);
    for (final rule in widget.pricingRules) {
      if (rule.paperSize == _paperSize && rule.colorMode == _colorMode) {
        unit = rule.pricePerPage;
        break;
      }
    }
    final pages = int.tryParse(_pagesCtrl.text.trim()) ?? 1;
    final safePages = pages < 1 ? 1 : pages;
    return unit * BigInt.from(safePages) * BigInt.from(_copies);
  }

  Future<void> _submit() async {
    final picked = _picked;
    if (picked == null) {
      ScaffoldMessenger.of(context).showSnackBar(
        const SnackBar(content: Text('Pilih file PDF, dokumen, atau foto terlebih dahulu.')),
      );
      return;
    }
    setState(() => _submitting = true);
    try {
      final pages = int.tryParse(_pagesCtrl.text.trim()) ?? 1;
      await ref.read(printerRepositoryProvider).createManualDocumentJob(
            filename: picked.name,
            contentType: picked.mime,
            bytes: picked.bytes,
            detectedPageCount: pages < 1 ? 1 : pages,
            customerName: _customerNameCtrl.text.trim(),
            customerNote: _customerNoteCtrl.text.trim(),
            paperSize: _paperSize,
            colorMode: _colorMode,
            quality: _quality,
            copies: _copies,
            autoApprove: _autoApprove,
            autoPostFinance: _autoPostFinance,
            financeAccountId: _accountId,
            deviceId: _deviceId,
          );
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          const SnackBar(content: Text('Dokumen berhasil dikirim ke Smart Printer.')),
        );
        Navigator.of(context).pop(true);
      }
    } catch (err) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(err.toString())));
      }
    } finally {
      if (mounted) setState(() => _submitting = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    final canApprove = widget.profile.hasPermission('printer', 'approve');
    final canFinancePost = widget.profile.hasPermission('finance', 'create') || canApprove;
    final validDeviceValue =
        widget.devices.any((d) => d.id == _deviceId) ? _deviceId : null;
    final validAccountValue =
        widget.financeAccounts.any((a) => a['id']?.toString() == _accountId) ? _accountId : null;

    return ErpBottomSheetFrame(
      title: 'Upload & Cetak Manual',
      subtitle: 'Pilih PDF, dokumen Office, teks, atau gambar hingga 25 MB.',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Expanded(
                child: OutlinedButton.icon(
                  onPressed: _submitting ? null : _pickDocument,
                  icon: const Icon(Icons.picture_as_pdf_outlined, size: 18),
                  label: const Text('Pilih PDF/Dok'),
                ),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: OutlinedButton.icon(
                  onPressed: _submitting ? null : _pickPhoto,
                  icon: const Icon(Icons.add_photo_alternate_outlined, size: 18),
                  label: const Text('Pilih Foto'),
                ),
              ),
            ],
          ),
          if (_picked != null) ...[
            const SizedBox(height: 10),
            Container(
              padding: const EdgeInsets.all(10),
              decoration: BoxDecoration(
                color: t.canvas,
                borderRadius: BorderRadius.circular(t.radiusMd),
                border: Border.all(color: t.border),
              ),
              child: Row(
                children: [
                  Icon(Icons.insert_drive_file_outlined, color: t.accent),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          _picked!.name,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(fontWeight: FontWeight.w600),
                        ),
                        Text(
                          '${_picked!.mime} | ${(_picked!.size / 1024).toStringAsFixed(1)} KB',
                          style: Theme.of(context).textTheme.bodySmall,
                        ),
                      ],
                    ),
                  ),
                ],
              ),
            ),
          ],
          const SizedBox(height: 12),
          TextField(
            controller: _customerNameCtrl,
            decoration: const InputDecoration(labelText: 'Nama Pelanggan'),
          ),
          const SizedBox(height: 10),
          TextField(
            controller: _customerNoteCtrl,
            decoration: const InputDecoration(labelText: 'Catatan Cetak (Opsional)'),
          ),
          const SizedBox(height: 10),
          Row(
            children: [
              Expanded(
                child: DropdownButtonFormField<String>(
                  initialValue: _paperSize,
                  decoration: const InputDecoration(labelText: 'Kertas'),
                  items: kPrintPaperSizes
                      .map((s) => DropdownMenuItem(value: s, child: Text(s.toUpperCase())))
                      .toList(),
                  onChanged: (v) => setState(() => _paperSize = v ?? 'a4'),
                ),
              ),
              const SizedBox(width: 10),
              Expanded(
                child: DropdownButtonFormField<String>(
                  initialValue: _colorMode,
                  decoration: const InputDecoration(labelText: 'Warna'),
                  items: const [
                    DropdownMenuItem(value: 'color', child: Text('Warna')),
                    DropdownMenuItem(value: 'mono', child: Text('Hitam Putih')),
                  ],
                  onChanged: (v) => setState(() => _colorMode = v ?? 'color'),
                ),
              ),
            ],
          ),
          const SizedBox(height: 10),
          Row(
            children: [
              Expanded(
                child: DropdownButtonFormField<String>(
                  initialValue: _quality,
                  decoration: const InputDecoration(labelText: 'Kualitas'),
                  items: kPrintQualities
                      .map((q) => DropdownMenuItem(value: q, child: Text(q)))
                      .toList(),
                  onChanged: (v) => setState(() => _quality = v ?? 'normal'),
                ),
              ),
              const SizedBox(width: 10),
              Expanded(
                child: TextField(
                  controller: _pagesCtrl,
                  keyboardType: TextInputType.number,
                  decoration: const InputDecoration(labelText: 'Estimasi Hal'),
                  onChanged: (_) => setState(() {}),
                ),
              ),
            ],
          ),
          const SizedBox(height: 10),
          Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              const Text('Jumlah Salinan'),
              Row(
                children: [
                  IconButton(
                    onPressed: _copies > 1 ? () => setState(() => _copies--) : null,
                    icon: const Icon(Icons.remove_circle_outline),
                  ),
                  Text('$_copies', style: const TextStyle(fontWeight: FontWeight.w700)),
                  IconButton(
                    onPressed: _copies < 99 ? () => setState(() => _copies++) : null,
                    icon: const Icon(Icons.add_circle_outline),
                  ),
                ],
              ),
            ],
          ),
          if (canApprove && widget.devices.isNotEmpty) ...[
            DropdownButtonFormField<String>(
              initialValue: validDeviceValue,
              decoration: const InputDecoration(labelText: 'Target Print Bridge'),
              items: widget.devices
                  .map(
                    (d) => DropdownMenuItem<String>(
                      value: d.id,
                      child: Text(
                        '${d.deviceName} (${d.isOnline ? 'Online' : 'Offline'})',
                        overflow: TextOverflow.ellipsis,
                      ),
                    ),
                  )
                  .toList(),
              onChanged: (v) => setState(() => _deviceId = v),
            ),
            const SizedBox(height: 6),
          ],
          if (canApprove)
            SwitchListTile.adaptive(
              contentPadding: EdgeInsets.zero,
              title: const Text('Langsung setujui & masuk antrean cetak'),
              value: _autoApprove,
              onChanged: (v) => setState(() => _autoApprove = v),
            ),
          if (canApprove && _autoApprove && canFinancePost && widget.financeAccounts.isNotEmpty) ...[
            SwitchListTile.adaptive(
              contentPadding: EdgeInsets.zero,
              title: const Text('Catat otomatis ke Kas saat selesai'),
              value: _autoPostFinance,
              onChanged: (v) => setState(() => _autoPostFinance = v),
            ),
            if (_autoPostFinance)
              DropdownButtonFormField<String>(
                initialValue: validAccountValue,
                decoration: const InputDecoration(labelText: 'Akun Kas Tujuan'),
                items: widget.financeAccounts
                    .map(
                      (a) => DropdownMenuItem<String>(
                        value: a['id'].toString(),
                        child: Text('${a['name']} (${a['type']})'),
                      ),
                    )
                    .toList(),
                onChanged: (v) => setState(() => _accountId = v),
              ),
          ],
          const SizedBox(height: 10),
          Container(
            padding: const EdgeInsets.all(12),
            decoration: BoxDecoration(
              color: t.canvas,
              borderRadius: BorderRadius.circular(t.radiusMd),
              border: Border.all(color: t.border),
            ),
            child: Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: [
                const Text('Estimasi Tarif'),
                Text(
                  formatRupiah(_estimateTotal().toString()),
                  style: const TextStyle(fontWeight: FontWeight.w700, fontSize: 16),
                ),
              ],
            ),
          ),
          const SizedBox(height: 12),
          SizedBox(
            height: 48,
            child: FilledButton.icon(
              onPressed: _submitting ? null : _submit,
              icon: const Icon(Icons.print),
              label: Text(_submitting ? 'Mengunggah...' : 'Buat Job & Kirim'),
            ),
          ),
        ],
      ),
    );
  }
}

class _PricingEditSheet extends ConsumerStatefulWidget {
  final List<PrintPricingRule> existingRules;
  final PrintPricingRule? initialRule;

  const _PricingEditSheet({
    required this.existingRules,
    this.initialRule,
  });

  @override
  ConsumerState<_PricingEditSheet> createState() => _PricingEditSheetState();
}

class _PricingEditSheetState extends ConsumerState<_PricingEditSheet> {
  String _paperSize = 'a4';
  String _colorMode = 'color';
  final _priceCtrl = TextEditingController(text: '1500');
  final _duplexCtrl = TextEditingController(text: '0');
  bool _isActive = true;
  bool _saving = false;

  @override
  void initState() {
    super.initState();
    if (widget.initialRule != null) {
      final r = widget.initialRule!;
      _paperSize = r.paperSize;
      _colorMode = r.colorMode;
      _priceCtrl.text = r.pricePerPage.toString();
      _duplexCtrl.text = r.duplexDiscountPerPage.toString();
      _isActive = r.isActive;
    } else {
      _syncFromExisting();
    }
  }

  @override
  void dispose() {
    _priceCtrl.dispose();
    _duplexCtrl.dispose();
    super.dispose();
  }

  void _syncFromExisting() {
    for (final r in widget.existingRules) {
      if (r.paperSize == _paperSize && r.colorMode == _colorMode) {
        _priceCtrl.text = r.pricePerPage.toString();
        _duplexCtrl.text = r.duplexDiscountPerPage.toString();
        _isActive = r.isActive;
        return;
      }
    }
  }

  Future<void> _save() async {
    final price = _priceCtrl.text.replaceAll(RegExp(r'\D'), '');
    final duplex = _duplexCtrl.text.replaceAll(RegExp(r'\D'), '');
    if (price.isEmpty) {
      ScaffoldMessenger.of(context).showSnackBar(
        const SnackBar(content: Text('Masukkan harga per halaman yang valid.')),
      );
      return;
    }
    setState(() => _saving = true);
    try {
      await ref.read(printerRepositoryProvider).upsertPricing(
            paperSize: _paperSize,
            colorMode: _colorMode,
            pricePerPage: price,
            duplexDiscountPerPage: duplex.isEmpty ? '0' : duplex,
            isActive: _isActive,
          );
      if (mounted) Navigator.of(context).pop(true);
    } catch (err) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(err.toString())));
      }
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    return ErpBottomSheetFrame(
      title: 'Atur Tarif Smart Printer',
      subtitle: 'Berlaku langsung untuk pesanan WA dan cetak manual.',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Expanded(
                child: DropdownButtonFormField<String>(
                  initialValue: _paperSize,
                  decoration: const InputDecoration(labelText: 'Ukuran Kertas'),
                  items: kPrintPaperSizes
                      .map((s) => DropdownMenuItem(value: s, child: Text(s.toUpperCase())))
                      .toList(),
                  onChanged: (v) {
                    setState(() {
                      _paperSize = v ?? 'a4';
                      _syncFromExisting();
                    });
                  },
                ),
              ),
              const SizedBox(width: 10),
              Expanded(
                child: DropdownButtonFormField<String>(
                  initialValue: _colorMode,
                  decoration: const InputDecoration(labelText: 'Warna'),
                  items: const [
                    DropdownMenuItem(value: 'color', child: Text('Warna')),
                    DropdownMenuItem(value: 'mono', child: Text('Hitam Putih')),
                  ],
                  onChanged: (v) {
                    setState(() {
                      _colorMode = v ?? 'color';
                      _syncFromExisting();
                    });
                  },
                ),
              ),
            ],
          ),
          const SizedBox(height: 10),
          TextField(
            controller: _priceCtrl,
            keyboardType: TextInputType.number,
            decoration: const InputDecoration(labelText: 'Harga per Halaman (Rp)'),
          ),
          const SizedBox(height: 10),
          TextField(
            controller: _duplexCtrl,
            keyboardType: TextInputType.number,
            decoration: const InputDecoration(labelText: 'Diskon Bolak-Balik per Hal (Rp)'),
          ),
          SwitchListTile.adaptive(
            contentPadding: EdgeInsets.zero,
            title: const Text('Aturan tarif aktif'),
            value: _isActive,
            onChanged: (v) => setState(() => _isActive = v),
          ),
          const SizedBox(height: 12),
          SizedBox(
            height: 48,
            child: FilledButton(
              onPressed: _saving ? null : _save,
              child: Text(_saving ? 'Menyimpan...' : 'Simpan Tarif'),
            ),
          ),
        ],
      ),
    );
  }
}

class _RegisterDeviceSheet extends ConsumerStatefulWidget {
  const _RegisterDeviceSheet();

  @override
  ConsumerState<_RegisterDeviceSheet> createState() => _RegisterDeviceSheetState();
}

class _RegisterDeviceSheetState extends ConsumerState<_RegisterDeviceSheet> {
  final _nameCtrl = TextEditingController(text: 'HP Smart Tank 583 Kasir');
  final _hostCtrl = TextEditingController();
  final _mdnsCtrl = TextEditingController(text: 'HP48EA6283D5C2.local');
  bool _saving = false;

  @override
  void dispose() {
    _nameCtrl.dispose();
    _hostCtrl.dispose();
    _mdnsCtrl.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    if (_nameCtrl.text.trim().length < 2) {
      ScaffoldMessenger.of(context).showSnackBar(
        const SnackBar(content: Text('Nama perangkat minimal 2 karakter.')),
      );
      return;
    }
    setState(() => _saving = true);
    try {
      final res = await ref.read(printerRepositoryProvider).registerDevice(
            deviceName: _nameCtrl.text,
            host: _hostCtrl.text,
            mdnsHost: _mdnsCtrl.text,
          );
      if (mounted) Navigator.of(context).pop(res);
    } catch (err) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(err.toString())));
      }
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    return ErpBottomSheetFrame(
      title: 'Tambah Perangkat Print Bridge',
      subtitle: 'Biarkan IP kosong agar print-bridge mencari printer via mDNS / Wi-Fi.',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          TextField(
            controller: _nameCtrl,
            decoration: const InputDecoration(labelText: 'Nama Perangkat *'),
          ),
          const SizedBox(height: 10),
          TextField(
            controller: _hostCtrl,
            decoration: const InputDecoration(
              labelText: 'IP Printer Wi-Fi (Opsional)',
              hintText: 'Kosongkan untuk auto-discovery Wi-Fi',
            ),
          ),
          const SizedBox(height: 10),
          TextField(
            controller: _mdnsCtrl,
            decoration: const InputDecoration(
              labelText: 'Hostname mDNS (Opsional)',
              hintText: 'HP48EA6283D5C2.local',
            ),
          ),
          const SizedBox(height: 14),
          SizedBox(
            height: 48,
            child: FilledButton(
              onPressed: _saving ? null : _submit,
              child: Text(_saving ? 'Mendaftarkan...' : 'Buat Perangkat & Token'),
            ),
          ),
        ],
      ),
    );
  }
}

class _EditDeviceSheet extends ConsumerStatefulWidget {
  final PrintDevice device;
  final bool canViewFinance;

  const _EditDeviceSheet({
    required this.device,
    this.canViewFinance = false,
  });

  @override
  ConsumerState<_EditDeviceSheet> createState() => _EditDeviceSheetState();
}

class _EditDeviceSheetState extends ConsumerState<_EditDeviceSheet> {
  late final TextEditingController _nameCtrl;
  late final TextEditingController _modelCtrl;
  late final TextEditingController _hostCtrl;
  late final TextEditingController _mdnsCtrl;
  late final TextEditingController _manualSsidCtrl;
  late final TextEditingController _wifiPasswordCtrl;
  late final TextEditingController _printerPinCtrl;
  late bool _dryRunMode;
  late bool _isActive;
  bool _saving = false;

  String _selectedSsid = '';
  bool _manualSsidMode = false;
  String _securityMode = 'wpa2';
  bool _obscurePassword = true;
  bool _showPinField = false;
  bool _wifiBusy = false;
  String? _wifiError;
  Timer? _wifiPollTimer;

  @override
  void initState() {
    super.initState();
    _nameCtrl = TextEditingController(text: widget.device.deviceName);
    _modelCtrl = TextEditingController(text: widget.device.model);
    _hostCtrl = TextEditingController(text: widget.device.host ?? '');
    _mdnsCtrl = TextEditingController(text: widget.device.mdnsHost ?? '');
    _dryRunMode = widget.device.dryRunMode;
    _isActive = widget.device.isActive;

    final conn = widget.device.connectivity;
    PrinterWifiNetwork? firstSupported;
    for (final net in conn.wifiNetworks) {
      if (net.bandSupported) {
        firstSupported = net;
        break;
      }
    }
    _selectedSsid = firstSupported?.ssid ?? conn.wifiSsid ?? '';
    _manualSsidMode = conn.wifiNetworks.isEmpty;
    _manualSsidCtrl = TextEditingController(text: conn.wifiSsid ?? '');
    if (firstSupported != null) {
      _securityMode = firstSupported.security == 'open'
          ? 'open'
          : firstSupported.security == 'wpa'
              ? 'wpa'
              : 'wpa2';
    }
    _wifiPasswordCtrl = TextEditingController();
    _printerPinCtrl = TextEditingController();
  }

  @override
  void dispose() {
    _wifiPollTimer?.cancel();
    _nameCtrl.dispose();
    _modelCtrl.dispose();
    _hostCtrl.dispose();
    _mdnsCtrl.dispose();
    _manualSsidCtrl.dispose();
    _wifiPasswordCtrl.dispose();
    _printerPinCtrl.dispose();
    super.dispose();
  }

  void _syncWifiPollTimer(String? pendingCommand) {
    final activeWifiCmd = pendingCommand == 'scan_wifi' || pendingCommand == 'configure_wifi';
    if (activeWifiCmd && _wifiPollTimer == null) {
      _wifiPollTimer = Timer.periodic(const Duration(seconds: 3), (_) {
        if (mounted) {
          ref.invalidate(printerDashboardProvider(widget.canViewFinance));
        }
      });
    } else if (!activeWifiCmd && _wifiPollTimer != null) {
      _wifiPollTimer?.cancel();
      _wifiPollTimer = null;
    }
  }

  Future<void> _save() async {
    setState(() => _saving = true);
    try {
      await ref.read(printerRepositoryProvider).updateDevice(
            widget.device.id,
            deviceName: _nameCtrl.text,
            model: _modelCtrl.text,
            host: _hostCtrl.text,
            mdnsHost: _mdnsCtrl.text,
            dryRunMode: _dryRunMode,
            isActive: _isActive,
          );
      if (mounted) Navigator.of(context).pop(true);
    } catch (err) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(err.toString())));
      }
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }

  Future<void> _scanWifi() async {
    setState(() {
      _wifiBusy = true;
      _wifiError = null;
    });
    try {
      await ref.read(printerRepositoryProvider).sendWifiAction(
            widget.device.id,
            action: 'scan_wifi',
          );
      ref.invalidate(printerDashboardProvider(widget.canViewFinance));
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          const SnackBar(content: Text('Perintah scan Wi-Fi dikirim ke bridge.')),
        );
      }
    } catch (err) {
      if (mounted) {
        setState(() => _wifiError = err.toString());
      }
    } finally {
      if (mounted) setState(() => _wifiBusy = false);
    }
  }

  Future<void> _configureWifi() async {
    final targetSsid = (_manualSsidMode ? _manualSsidCtrl.text : _selectedSsid).trim();
    final password = _securityMode == 'open' ? '' : _wifiPasswordCtrl.text.trim();
    final pin = _showPinField ? _printerPinCtrl.text.trim() : '';

    if (targetSsid.isEmpty || targetSsid.length > 32) {
      setState(() => _wifiError = 'Nama Wi-Fi (SSID) wajib diisi (1-32 karakter).');
      return;
    }
    if (_securityMode != 'open' && (password.length < 8 || password.length > 63)) {
      setState(() => _wifiError = 'Kata sandi Wi-Fi harus 8 sampai 63 karakter.');
      return;
    }
    if (pin.isNotEmpty && (pin.length < 4 || pin.length > 32)) {
      setState(() => _wifiError = 'PIN admin printer harus 4 sampai 32 karakter.');
      return;
    }

    setState(() {
      _wifiBusy = true;
      _wifiError = null;
    });
    try {
      await ref.read(printerRepositoryProvider).sendWifiAction(
            widget.device.id,
            action: 'configure_wifi',
            ssid: targetSsid,
            password: password.isNotEmpty ? password : null,
            securityMode: _securityMode,
            printerPin: pin.isNotEmpty ? pin : null,
          );
      _wifiPasswordCtrl.clear();
      _printerPinCtrl.clear();
      ref.invalidate(printerDashboardProvider(widget.canViewFinance));
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text('Menghubungkan printer ke Wi-Fi "$targetSsid"...')),
        );
      }
    } catch (err) {
      if (mounted) {
        setState(() => _wifiError = err.toString());
      }
    } finally {
      if (mounted) setState(() => _wifiBusy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    final bundle = ref.watch(printerDashboardProvider(widget.canViewFinance)).valueOrNull;
    PrintDevice liveDevice = widget.device;
    if (bundle != null) {
      for (final d in bundle.devices) {
        if (d.id == widget.device.id) {
          liveDevice = d;
          break;
        }
      }
    }
    _syncWifiPollTimer(liveDevice.pendingCommand);

    final conn = liveDevice.connectivity;
    if (_selectedSsid.isEmpty && conn.wifiNetworks.isNotEmpty) {
      for (final net in conn.wifiNetworks) {
        if (net.bandSupported) {
          _selectedSsid = net.ssid;
          _manualSsidMode = false;
          break;
        }
      }
    }

    final scanningWifi = _wifiBusy || liveDevice.pendingCommand == 'scan_wifi';
    final configuringWifi = _wifiBusy || liveDevice.pendingCommand == 'configure_wifi';

    return ErpBottomSheetFrame(
      title: 'Edit ${liveDevice.deviceName}',
      subtitle: 'Ubah IP/mDNS, mode dry-run uji tanpa kertas, atau atur Wi-Fi via USB.',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          TextField(
            controller: _nameCtrl,
            decoration: const InputDecoration(labelText: 'Nama Perangkat *'),
          ),
          const SizedBox(height: 10),
          TextField(
            controller: _modelCtrl,
            decoration: const InputDecoration(labelText: 'Model Printer'),
          ),
          const SizedBox(height: 10),
          TextField(
            controller: _hostCtrl,
            decoration: const InputDecoration(
              labelText: 'IP Printer Wi-Fi',
              hintText: 'Kosongkan untuk auto-discovery Wi-Fi',
            ),
          ),
          const SizedBox(height: 10),
          TextField(
            controller: _mdnsCtrl,
            decoration: const InputDecoration(labelText: 'Hostname mDNS'),
          ),
          SwitchListTile.adaptive(
            contentPadding: EdgeInsets.zero,
            title: const Text('Mode Uji Tanpa Kertas (Dry-Run)'),
            value: _dryRunMode,
            onChanged: (v) => setState(() => _dryRunMode = v),
          ),
          SwitchListTile.adaptive(
            contentPadding: EdgeInsets.zero,
            title: const Text('Perangkat Bridge Aktif'),
            value: _isActive,
            onChanged: (v) => setState(() => _isActive = v),
          ),
          const SizedBox(height: 12),
          SizedBox(
            height: 48,
            child: FilledButton(
              onPressed: _saving ? null : _save,
              child: Text(_saving ? 'Menyimpan...' : 'Simpan Pengaturan'),
            ),
          ),
          const SizedBox(height: 20),
          const Divider(height: 1),
          const SizedBox(height: 16),
          Wrap(
            spacing: 8,
            runSpacing: 6,
            alignment: WrapAlignment.spaceBetween,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              Text(
                'Koneksi USB & Wi-Fi Printer',
                style: Theme.of(context).textTheme.titleSmall?.copyWith(
                      fontWeight: FontWeight.w700,
                    ),
              ),
              ErpBadge(
                label: conn.transportLabel,
                tone: switch (conn.transport) {
                  'usb_and_wifi' => ErpBadgeTone.success,
                  'usb_only' => ErpBadgeTone.warning,
                  'wifi' => ErpBadgeTone.info,
                  _ => ErpBadgeTone.neutral,
                },
              ),
            ],
          ),
          const SizedBox(height: 8),
          Container(
            padding: const EdgeInsets.all(12),
            decoration: BoxDecoration(
              color: t.surface,
              borderRadius: BorderRadius.circular(10),
              border: Border.all(color: t.border),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'USB: ${conn.usbConnected ? 'Terdeteksi (${conn.usbPortName ?? 'WinUSB'})' : 'Tidak terhubung'}',
                  style: Theme.of(context).textTheme.bodySmall,
                ),
                const SizedBox(height: 4),
                Text(
                  'Wi-Fi: ${conn.wifiConnected ? '${conn.wifiSsid ?? 'Terhubung'}${conn.wifiIp != null ? ' (${conn.wifiIp})' : ''}' : 'Offline / belum terhubung'}',
                  style: Theme.of(context).textTheme.bodySmall,
                ),
              ],
            ),
          ),
          if (liveDevice.pendingCommand == 'scan_wifi' ||
              liveDevice.pendingCommand == 'configure_wifi') ...[
            const SizedBox(height: 8),
            Text(
              'Bridge sedang menjalankan perintah ${liveDevice.pendingCommand}...',
              style: Theme.of(context).textTheme.bodySmall?.copyWith(color: t.accent),
            ),
          ] else if (liveDevice.lastCommandResult != null &&
              liveDevice.lastCommandResult!.isNotEmpty) ...[
            const SizedBox(height: 8),
            Text(
              'Info bridge: ${liveDevice.lastCommandResult!}',
              style: Theme.of(context).textTheme.bodySmall,
            ),
          ],
          const SizedBox(height: 12),
          if (conn.usbConnected) ...[
            Row(
              children: [
                Expanded(
                  child: Text(
                    'Atur Wi-Fi via USB',
                    style: Theme.of(context).textTheme.labelLarge,
                  ),
                ),
                ConstrainedBox(
                  constraints: const BoxConstraints(minHeight: 44),
                  child: OutlinedButton.icon(
                    onPressed: scanningWifi ? null : _scanWifi,
                    icon: const Icon(Icons.wifi_find, size: 18),
                    label: Text(scanningWifi ? 'Memindai...' : 'Scan Wi-Fi'),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 10),
            if (conn.wifiNetworks.isNotEmpty) ...[
              Row(
                children: [
                  Expanded(
                    child: Text('Pilih Jaringan Wi-Fi', style: Theme.of(context).textTheme.bodySmall),
                  ),
                  TextButton(
                    onPressed: () => setState(() => _manualSsidMode = !_manualSsidMode),
                    child: Text(_manualSsidMode ? 'Pilih dari daftar' : 'Ketik SSID manual'),
                  ),
                ],
              ),
              if (!_manualSsidMode)
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: conn.wifiNetworks.map((net) {
                    final selected = _selectedSsid == net.ssid;
                    return ChoiceChip(
                      label: Text(
                        net.bandSupported
                            ? '${net.ssid} (${net.signalPercent}%)'
                            : '${net.ssid} (5 GHz)',
                      ),
                      selected: selected,
                      onSelected: net.bandSupported
                          ? (_) {
                              setState(() {
                                _selectedSsid = net.ssid;
                                _securityMode = net.security == 'open'
                                    ? 'open'
                                    : net.security == 'wpa'
                                        ? 'wpa'
                                        : 'wpa2';
                                _wifiError = null;
                              });
                            }
                          : null,
                    );
                  }).toList(),
                ),
            ],
            if (_manualSsidMode || conn.wifiNetworks.isEmpty) ...[
              const SizedBox(height: 8),
              TextField(
                key: const ValueKey('printer-wifi-ssid-input'),
                controller: _manualSsidCtrl,
                decoration: const InputDecoration(
                  labelText: 'Nama Wi-Fi (SSID) *',
                  hintText: 'Contoh: WiFi-Toko-2.4G',
                ),
              ),
            ],
            const SizedBox(height: 10),
            Wrap(
              spacing: 8,
              runSpacing: 6,
              children: [
                for (final entry in const [
                  ('wpa2', 'WPA2'),
                  ('wpa', 'WPA'),
                  ('open', 'Terbuka'),
                ])
                  ChoiceChip(
                    label: Text(entry.$2),
                    selected: _securityMode == entry.$1,
                    onSelected: (_) => setState(() {
                      _securityMode = entry.$1;
                      _wifiError = null;
                    }),
                  ),
              ],
            ),
            if (_securityMode != 'open') ...[
              const SizedBox(height: 10),
              TextField(
                key: const ValueKey('printer-wifi-password-input'),
                controller: _wifiPasswordCtrl,
                obscureText: _obscurePassword,
                decoration: InputDecoration(
                  labelText: 'Kata Sandi Wi-Fi *',
                  hintText: 'Minimal 8 karakter',
                  suffixIcon: IconButton(
                    tooltip: _obscurePassword ? 'Tampilkan sandi' : 'Sembunyikan sandi',
                    onPressed: () => setState(() => _obscurePassword = !_obscurePassword),
                    icon: Icon(_obscurePassword ? Icons.visibility : Icons.visibility_off),
                  ),
                ),
              ),
            ],
            Align(
              alignment: Alignment.centerLeft,
              child: TextButton(
                onPressed: () => setState(() => _showPinField = !_showPinField),
                child: Text(
                  _showPinField
                      ? 'Sembunyikan PIN Admin Printer'
                      : 'Printer meminta PIN Admin? Masukkan PIN',
                ),
              ),
            ),
            if (_showPinField) ...[
              TextField(
                key: const ValueKey('printer-wifi-pin-input'),
                controller: _printerPinCtrl,
                obscureText: true,
                decoration: const InputDecoration(
                  labelText: 'PIN Admin Printer (8 digit)',
                  hintText: 'Tertera di stiker pintu tinta printer',
                ),
              ),
              const SizedBox(height: 10),
            ],
            if (_wifiError != null) ...[
              Padding(
                padding: const EdgeInsets.only(bottom: 8),
                child: Text(
                  _wifiError!,
                  style: TextStyle(color: t.danger, fontWeight: FontWeight.w600, fontSize: 12),
                ),
              ),
            ],
            SizedBox(
              height: 48,
              child: FilledButton.icon(
                onPressed: configuringWifi ? null : _configureWifi,
                icon: const Icon(Icons.wifi, size: 18),
                label: Text(configuringWifi ? 'Menghubungkan...' : 'Hubungkan Wi-Fi'),
              ),
            ),
          ] else ...[
            Container(
              padding: const EdgeInsets.all(12),
              decoration: BoxDecoration(
                color: t.surface,
                borderRadius: BorderRadius.circular(10),
                border: Border.all(color: t.border),
              ),
              child: Text(
                'Printer belum terdeteksi lewat kabel USB. Hubungkan kabel USB ke PC bridge untuk memindai dan mengatur Wi-Fi.',
                style: Theme.of(context).textTheme.bodySmall,
              ),
            ),
          ],
        ],
      ),
    );
  }
}

class _WaControlSheet extends ConsumerStatefulWidget {
  final String deviceId;
  final bool canViewFinance;

  const _WaControlSheet({
    required this.deviceId,
    required this.canViewFinance,
  });

  @override
  ConsumerState<_WaControlSheet> createState() => _WaControlSheetState();
}

class _WaControlSheetState extends ConsumerState<_WaControlSheet> {
  final _phoneCtrl = TextEditingController();
  Timer? _pollTimer;
  bool _busy = false;

  @override
  void initState() {
    super.initState();
    _pollTimer = Timer.periodic(const Duration(seconds: 3), (_) {
      if (mounted) {
        ref.invalidate(printerDashboardProvider(widget.canViewFinance));
      }
    });
  }

  @override
  void dispose() {
    _pollTimer?.cancel();
    _phoneCtrl.dispose();
    super.dispose();
  }

  Future<void> _sendAction(String action, {String? phone}) async {
    setState(() => _busy = true);
    try {
      await ref.read(printerRepositoryProvider).sendWhatsappAction(
            widget.deviceId,
            action: action,
            phone: phone,
          );
      ref.invalidate(printerDashboardProvider(widget.canViewFinance));
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text('Perintah "$action" dikirim ke print-bridge.')),
        );
      }
    } catch (err) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(err.toString())));
      }
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _confirmLogoutWa() async {
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text('Putuskan Sesi WhatsApp'),
        content: const Text(
          'Sesi WhatsApp OpenWA pada perangkat bridge akan diputuskan dan perlu scan QR ulang. Lanjutkan?',
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: const Text('Batal'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(true),
            child: const Text('Putuskan WA'),
          ),
        ],
      ),
    );
    if (confirmed == true) {
      await _sendAction('logout_wa');
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    final bundle = ref.watch(printerDashboardProvider(widget.canViewFinance)).valueOrNull;
    PrintDevice? device;
    if (bundle != null) {
      for (final d in bundle.devices) {
        if (d.id == widget.deviceId) {
          device = d;
          break;
        }
      }
    }

    if (device == null) {
      return const ErpBottomSheetFrame(
        title: 'Kelola Koneksi WhatsApp',
        child: Padding(
          padding: EdgeInsets.all(16),
          child: Center(child: CircularProgressIndicator()),
        ),
      );
    }

    final qrData = device.openwaQrCode?.trim() ?? '';
    final linkCode = device.openwaLinkCode?.trim() ?? '';

    return ErpBottomSheetFrame(
      title: 'WhatsApp Bridge: ${device.deviceName}',
      subtitle: 'Pindai QR atau pakai kode 8 digit langsung dari HP.',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Wrap(
            spacing: 6,
            runSpacing: 6,
            children: [
              ErpBadge(
                label: device.isOnline ? 'Bridge Online' : 'Bridge Offline',
                tone: device.isOnline ? ErpBadgeTone.success : ErpBadgeTone.danger,
              ),
              ErpBadge(
                label: device.openwaStatus == 'connected'
                    ? 'OpenWA Terhubung'
                    : device.openwaStatus == 'qr_required'
                        ? 'Perlu Scan QR'
                        : 'Terputus',
                tone: device.openwaStatus == 'connected'
                    ? ErpBadgeTone.success
                    : device.openwaStatus == 'qr_required'
                        ? ErpBadgeTone.warning
                        : ErpBadgeTone.neutral,
              ),
            ],
          ),
          if (device.pendingCommand != null && device.pendingCommand!.isNotEmpty) ...[
            const SizedBox(height: 8),
            Text(
              'Memproses perintah "${device.pendingCommand}"...',
              style: TextStyle(color: t.accent, fontWeight: FontWeight.w600),
            ),
          ],
          if (device.lastCommandResult != null && device.lastCommandResult!.isNotEmpty) ...[
            const SizedBox(height: 4),
            Text(
              'Info terakhir: ${device.lastCommandResult!}',
              style: Theme.of(context).textTheme.bodySmall,
            ),
          ],
          const SizedBox(height: 14),
          if (device.isOnline && qrData.isNotEmpty) ...[
            Center(child: QrMatrixWidget(data: qrData)),
            const SizedBox(height: 8),
            Text(
              'Buka WhatsApp -> Perangkat Tertaut -> Tautkan Perangkat, lalu pindai QR ini.',
              textAlign: TextAlign.center,
              style: Theme.of(context).textTheme.bodySmall,
            ),
            const SizedBox(height: 12),
          ] else if (device.openwaStatus == 'connected') ...[
            const ErpEmptyCard(
              title: 'WhatsApp Terhubung',
              description: 'Sesi OpenWA aktif menerima kiriman dokumen cetak.',
            ),
            const SizedBox(height: 12),
          ],
          if (device.isOnline && linkCode.isNotEmpty) ...[
            Container(
              padding: const EdgeInsets.all(12),
              decoration: BoxDecoration(
                color: t.canvas,
                borderRadius: BorderRadius.circular(t.radiusMd),
                border: Border.all(color: t.border),
              ),
              child: Row(
                children: [
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text('Kode Tautan 8 Digit', style: Theme.of(context).textTheme.bodySmall),
                        const SizedBox(height: 4),
                        Text(
                          linkCode,
                          style: const TextStyle(
                            fontFamily: 'monospace',
                            fontSize: 22,
                            fontWeight: FontWeight.w700,
                            letterSpacing: 3,
                          ),
                        ),
                      ],
                    ),
                  ),
                  OutlinedButton.icon(
                    onPressed: () async {
                      await Clipboard.setData(ClipboardData(text: linkCode));
                      if (context.mounted) {
                        ScaffoldMessenger.of(context).showSnackBar(
                          const SnackBar(content: Text('Kode pairing 8 digit disalin.')),
                        );
                      }
                    },
                    icon: const Icon(Icons.copy, size: 16),
                    label: const Text('Salin'),
                  ),
                ],
              ),
            ),
            const SizedBox(height: 12),
          ],
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              FilledButton.icon(
                onPressed: _busy ? null : () => _sendAction('connect_qr'),
                icon: const Icon(Icons.qr_code_2, size: 18),
                label: const Text('Tampilkan QR'),
              ),
              OutlinedButton.icon(
                onPressed: _busy ? null : () => _sendAction('reset_qr'),
                icon: const Icon(Icons.refresh, size: 18),
                label: const Text('Reset Sesi WA'),
              ),
              OutlinedButton.icon(
                onPressed: _busy ? null : _confirmLogoutWa,
                icon: Icon(Icons.logout, size: 18, color: t.danger),
                label: Text('Logout WA', style: TextStyle(color: t.danger)),
              ),
            ],
          ),
          const SizedBox(height: 14),
          TextField(
            controller: _phoneCtrl,
            keyboardType: TextInputType.phone,
            decoration: const InputDecoration(
              labelText: 'Nomor WhatsApp Pairing (format 628xxx)',
              hintText: '6281999900306',
            ),
          ),
          const SizedBox(height: 8),
          SizedBox(
            height: 46,
            child: OutlinedButton.icon(
              onPressed: _busy
                  ? null
                  : () => _sendAction('pair_link_code', phone: _phoneCtrl.text.trim()),
              icon: const Icon(Icons.pin_outlined, size: 18),
              label: const Text('Minta Kode Pairing 8 Digit'),
            ),
          ),
        ],
      ),
    );
  }
}
