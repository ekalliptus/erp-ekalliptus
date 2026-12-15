import 'dart:async';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import '../../core/providers/app_providers.dart';
import '../../core/rbac/rbac_state.dart';
import '../../core/theme/eucalyptus_theme.dart';
import '../../core/utils/formatters.dart';
import '../common/erp_widgets.dart';
import '../common/shimmer_skeleton.dart';
import '../pos/pos_jobs.dart';
import '../pos/pos_register_screen.dart';
import '../shell/floating_nav_shell.dart';

enum _PosTab { pos, reports }

class FinanceScreen extends ConsumerStatefulWidget {
  final ErpProfile profile;

  const FinanceScreen({super.key, required this.profile});

  @override
  ConsumerState<FinanceScreen> createState() => _FinanceScreenState();
}

class _FinanceScreenState extends ConsumerState<FinanceScreen> {
  _PosTab _tab = _PosTab.pos;
  bool _loading = true;
  String? _error;
  Map<String, dynamic>? _salesData;
  int _observedVersion = 0;

  /// The catalog as last read. Kept while another warehouse's is loading, so the chips that
  /// switch warehouses stay on screen.
  PosCatalog? _lastCatalog;

  String? _selectedWarehouseId;
  String _statusFilter = '';
  final String _methodFilter = '';

  @override
  void initState() {
    super.initState();
    _observedVersion = ref.read(erpDataVersionProvider);
    _load();
  }

  /// Reads the sales again, and has the catalog behind the tiles read again.
  ///
  /// [quietly] keeps what is on screen while reading, so a refresh right after a sale does not
  /// replace the register with a skeleton; a failure then leaves the old numbers in place.
  Future<void> _load({bool quietly = false}) async {
    if (!quietly) {
      setState(() {
        _loading = true;
        _error = null;
      });
    }
    // The tiles keep their own copy of the stock, so the catalog they were built from is read
    // again. Nothing is on screen yet on the first read, and another warehouse is read afresh
    // when it is picked.
    if (_salesData != null) {
      ref.invalidate(posCatalogProvider(_selectedWarehouseId ?? ''));
    }
    try {
      final api = ref.read(apiClientProvider);
      final salesData = await api.fetchPosSales(
        status: _statusFilter.isEmpty ? null : _statusFilter,
        paymentMethod: _methodFilter.isEmpty ? null : _methodFilter,
      );
      if (!mounted) return;

      setState(() {
        _salesData = salesData;
        _loading = false;
      });
    } catch (err) {
      if (!mounted) return;
      // A quiet refresh that fails keeps the old numbers on screen; the cashier is not pulled
      // away from the receipt by a full-page error.
      setState(() {
        if (!quietly) _error = err.toString();
        _loading = false;
      });
    }
  }

  void _markDataMutated() {
    final next = ref.read(erpDataVersionProvider) + 1;
    _observedVersion = next;
    ref.read(erpDataVersionProvider.notifier).state = next;
    ref.invalidate(sessionProfileProvider);
  }

  /// Opens the camera and returns what it read, or null when cancelled.
  Future<String?> _scanProductBarcode() => showBarcodeScannerSheet(
        context,
        title: 'Scan Barcode / SKU Kasir',
      );

  /// The register saved a sale: read the numbers again behind the receipt, then show it.
  Future<void> _onPosSale(Map<String, dynamic> sale) async {
    _markDataMutated();
    await _load(quietly: true);
    if (mounted) await _openReceiptSheet(sale);
  }

  Future<void> _openReceiptSheet(Map<String, dynamic> sale) async {
    final changed = await showModalBottomSheet<bool>(
      context: context,
      useRootNavigator: true,
      isScrollControlled: true,
      useSafeArea: true,
      backgroundColor: Colors.transparent,
      builder: (_) => _PosReceiptSheet(
        sale: sale,
        canVoid: widget.profile.hasPermission('finance', 'approve'),
      ),
    );
    if (changed == true && mounted) {
      _markDataMutated();
      await _load();
    }
  }

  String _methodLabel(String method) {
    switch (method) {
      case 'cash':
        return 'Tunai';
      case 'qris':
        return 'QRIS';
      case 'transfer':
        return 'Transfer';
      case 'ewallet':
        return 'E-Wallet';
      default:
        return method.toUpperCase();
    }
  }

  @override
  Widget build(BuildContext context) {
    ref.listen<int>(erpDataVersionProvider, (prev, next) {
      if (next != _observedVersion && mounted) {
        _observedVersion = next;
        _load();
      }
    });

    final t = EucalyptusTokens.of(context);
    if (!widget.profile.hasPermission('finance', 'view')) {
      return const Padding(
        padding: EdgeInsets.all(20),
        child: ErpEmptyCard(
          title: 'Akses Kasir / POS Ditolak',
          description: 'Role Anda belum memiliki izin finance:view.',
        ),
      );
    }

    // One read of the catalog serves both the tiles and this screen's warehouse chips. It is
    // followed while the sales are still loading, so the tiles are ready when they appear.
    final warehouseId = _selectedWarehouseId ?? '';
    ref.listen(posCatalogProvider(warehouseId), (previous, next) {
      final catalog = next.asData?.value;
      if (catalog != null && mounted) setState(() => _lastCatalog = catalog);
    });

    if (_loading) return const FinanceSkeleton();
    if (_error != null) {
      return Padding(
        padding: const EdgeInsets.all(20),
        child: ErpErrorCard(message: _error!, onRetry: _load),
      );
    }

    final warehouses = _lastCatalog?.warehouses ?? const <Map<String, dynamic>>[];
    // The warehouse sold from: the chosen one, or the shop's default.
    final selectedWarehouseId =
        _selectedWarehouseId ?? _lastCatalog?.defaultWarehouseId;
    final canCreate = widget.profile.hasPermission('finance', 'create');

    final sales = (_salesData?['sales'] as List<dynamic>?) ?? const [];
    final report = (_salesData?['report'] as Map<String, dynamic>?) ?? const {};
    final topProducts = (report['top_products'] as List<dynamic>?) ?? const [];
    final accounts = (report['accounts'] as List<dynamic>?) ?? const [];
    final byMethod =
        (report['by_payment_method'] as Map<String, dynamic>?) ?? const {};

    return Column(
      children: [
        // The tabs stay put; only the content below them changes.
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 14, 16, 12),
          child: Container(
            padding: const EdgeInsets.all(4),
            decoration: BoxDecoration(
              color: t.surface,
              borderRadius: BorderRadius.circular(t.radiusMd),
              border: Border.all(color: t.border),
            ),
            child: Row(
              children: [
                Expanded(
                  child: _PosTabButton(
                    icon: Icons.point_of_sale_rounded,
                    label: 'Kasir / POS',
                    selected: _tab == _PosTab.pos,
                    onTap: () => setState(() => _tab = _PosTab.pos),
                  ),
                ),
                Expanded(
                  child: _PosTabButton(
                    icon: Icons.assessment_outlined,
                    label: 'Laporan & Riwayat',
                    selected: _tab == _PosTab.reports,
                    onTap: () => setState(() => _tab = _PosTab.reports),
                  ),
                ),
              ],
            ),
          ),
        ),
        if (_tab == _PosTab.pos)
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (warehouses.length > 1)
                  SizedBox(
                    height: 44,
                    child: ListView.separated(
                      padding: const EdgeInsets.symmetric(horizontal: 16),
                      scrollDirection: Axis.horizontal,
                      itemCount: warehouses.length,
                      separatorBuilder: (_, __) => const SizedBox(width: 8),
                      itemBuilder: (_, idx) {
                        final w = warehouses[idx];
                        final id = w['id'].toString();
                        return FilterChip(
                          selected: selectedWarehouseId == id,
                          label: Text((w['name'] ?? 'Gudang').toString()),
                          onSelected: (_) =>
                              setState(() => _selectedWarehouseId = id),
                        );
                      },
                    ),
                  ),
                // The register fills the rest of the screen, so the cart is always within reach.
                Expanded(
                  child: _AboveDock(
                    child: PosRegisterScreen(
                      key: ValueKey('pos-$warehouseId'),
                      canCreate: canCreate,
                      canManageCatalog: widget.profile.roleCode == 'owner',
                      warehouseId: warehouseId,
                      onNotice: (message) => ScaffoldMessenger.of(context)
                        ..hideCurrentSnackBar()
                        ..showSnackBar(SnackBar(content: Text(message))),
                      onSale: _onPosSale,
                      onCatalogChanged: () {
                        _markDataMutated();
                        ref.invalidate(posCatalogProvider(warehouseId));
                      },
                      onScanBarcode: _scanProductBarcode,
                    ),
                  ),
                ),
              ],
            ),
          )
        else
          Expanded(
            child: RefreshIndicator(
              onRefresh: _load,
              child: CustomScrollView(
                slivers: [
                  SliverPadding(
                    padding: EdgeInsets.fromLTRB(16, 0, 16,
                        124.0 + MediaQuery.paddingOf(context).bottom),
                    sliver: SliverList(
                      delegate: SliverChildListDelegate([
                        // TAB LAPORAN & RIWAYAT PENJUALAN
                        ErpHeroCard(
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Text(
                                'Omzet Penjualan Hari Ini',
                                style: TextStyle(
                                  fontSize: 12,
                                  color: Colors.white.withValues(alpha: 0.85),
                                ),
                              ),
                              const SizedBox(height: 6),
                              Text(
                                formatRupiah(report['today_revenue'] ?? '0'),
                                style: const TextStyle(
                                  fontSize: 26,
                                  fontWeight: FontWeight.w700,
                                  color: Colors.white,
                                ),
                              ),
                              const SizedBox(height: 12),
                              Wrap(
                                spacing: 8,
                                runSpacing: 6,
                                children: [
                                  _HeroChip(
                                    label:
                                        '${report['today_count'] ?? 0} Struk Hari Ini',
                                  ),
                                  _HeroChip(
                                    label:
                                        'Rata-rata ${formatRupiah(report['today_avg_ticket'] ?? '0')}',
                                  ),
                                  _HeroChip(
                                    label: 'Void: ${report['void_count'] ?? 0}',
                                  ),
                                ],
                              ),
                            ],
                          ),
                        ),
                        const SizedBox(height: 14),

                        Text(
                          'Per Metode Bayar & Saldo Akun Kas',
                          style: Theme.of(context).textTheme.titleMedium,
                        ),
                        const SizedBox(height: 8),
                        SizedBox(
                          height: 108,
                          child: ListView(
                            scrollDirection: Axis.horizontal,
                            children: [
                              for (final m in [
                                'cash',
                                'qris',
                                'transfer',
                                'ewallet'
                              ]) ...[
                                Container(
                                  width: 152,
                                  margin: const EdgeInsets.only(right: 10),
                                  padding: const EdgeInsets.symmetric(
                                      horizontal: 12, vertical: 10),
                                  decoration: BoxDecoration(
                                    color: t.surface,
                                    borderRadius:
                                        BorderRadius.circular(t.radiusMd),
                                    border: Border.all(color: t.border),
                                  ),
                                  child: Column(
                                    crossAxisAlignment:
                                        CrossAxisAlignment.start,
                                    mainAxisAlignment: MainAxisAlignment.center,
                                    children: [
                                      Text(
                                        _methodLabel(m),
                                        maxLines: 1,
                                        overflow: TextOverflow.ellipsis,
                                        style: Theme.of(context)
                                            .textTheme
                                            .bodySmall,
                                      ),
                                      const SizedBox(height: 4),
                                      Text(
                                        formatRupiah(
                                            (byMethod[m] as Map?)?['total'] ??
                                                '0'),
                                        maxLines: 1,
                                        overflow: TextOverflow.ellipsis,
                                        style: Theme.of(context)
                                            .textTheme
                                            .titleSmall,
                                      ),
                                      Text(
                                        '${(byMethod[m] as Map?)?['count'] ?? 0} transaksi',
                                        maxLines: 1,
                                        overflow: TextOverflow.ellipsis,
                                        style: Theme.of(context)
                                            .textTheme
                                            .bodySmall,
                                      ),
                                    ],
                                  ),
                                ),
                              ],
                            ],
                          ),
                        ),
                        if (accounts.isNotEmpty) ...[
                          const SizedBox(height: 8),
                          Wrap(
                            spacing: 8,
                            runSpacing: 6,
                            children: [
                              for (final rawAcc in accounts)
                                Builder(
                                  builder: (_) {
                                    final acc = rawAcc as Map<String, dynamic>;
                                    return ErpBadge(
                                      label:
                                          '${acc['name']}: ${formatRupiah(acc['balance'])}',
                                      tone: ErpBadgeTone.success,
                                    );
                                  },
                                ),
                            ],
                          ),
                        ],

                        if (topProducts.isNotEmpty) ...[
                          const SizedBox(height: 16),
                          Text(
                            'Produk Terlaris',
                            style: Theme.of(context).textTheme.titleMedium,
                          ),
                          const SizedBox(height: 8),
                          for (final rawTp in topProducts)
                            Builder(
                              builder: (_) {
                                final tp = rawTp as Map<String, dynamic>;
                                return Padding(
                                  padding: const EdgeInsets.only(bottom: 8),
                                  child: ErpListRowCard(
                                    leadingIcon: Icons.star_outline_rounded,
                                    leadingColor: t.accent,
                                    leadingBackground: t.accentSoft,
                                    title: (tp['item_name'] ?? '').toString(),
                                    subtitle:
                                        '${tp['qty_sold']} ${tp['unit']} terjual',
                                    trailing: Text(
                                      formatRupiah(tp['revenue']),
                                      style: Theme.of(context)
                                          .textTheme
                                          .labelLarge,
                                    ),
                                  ),
                                );
                              },
                            ),
                        ],

                        const SizedBox(height: 16),
                        Row(
                          children: [
                            Expanded(
                              child: Text(
                                'Riwayat Penjualan',
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: Theme.of(context).textTheme.titleMedium,
                              ),
                            ),
                            const SizedBox(width: 8),
                            DropdownButton<String>(
                              value: _statusFilter,
                              underline: const SizedBox.shrink(),
                              items: const [
                                DropdownMenuItem(
                                    value: '', child: Text('Semua Status')),
                                DropdownMenuItem(
                                    value: 'completed', child: Text('Selesai')),
                                DropdownMenuItem(
                                    value: 'void', child: Text('Void')),
                              ],
                              onChanged: (v) {
                                setState(() => _statusFilter = v ?? '');
                                _load();
                              },
                            ),
                          ],
                        ),
                        const SizedBox(height: 8),

                        if (sales.isEmpty)
                          ErpEmptyCard(
                            title: 'Belum ada transaksi POS',
                            description:
                                'Catat penjualan pertama melalui tab Kasir / POS.',
                            actionLabel: 'Buka Kasir',
                            onAction: () => setState(() => _tab = _PosTab.pos),
                          )
                        else
                          for (final rawSale in sales)
                            Builder(
                              builder: (_) {
                                final s = rawSale as Map<String, dynamic>;
                                final isVoid = s['status'] == 'void';
                                final items =
                                    (s['items'] as List<dynamic>?) ?? const [];
                                return Padding(
                                  padding: const EdgeInsets.only(bottom: 8),
                                  child: ErpListRowCard(
                                    leadingIcon: Icons.receipt_long_outlined,
                                    leadingColor: isVoid ? t.danger : t.accent,
                                    leadingBackground:
                                        isVoid ? t.dangerSoft : t.accentSoft,
                                    title:
                                        '${s['sale_number']} · ${_methodLabel((s['payment_method'] ?? 'cash').toString())}',
                                    subtitle:
                                        '${formatShortDateTime(s['created_at']?.toString())} · ${items.length} item · ${s['cashier_name']}',
                                    trailing: Column(
                                      mainAxisAlignment:
                                          MainAxisAlignment.center,
                                      crossAxisAlignment:
                                          CrossAxisAlignment.end,
                                      children: [
                                        Text(
                                          formatRupiah(s['total_amount']),
                                          style: Theme.of(context)
                                              .textTheme
                                              .labelLarge,
                                        ),
                                        const SizedBox(height: 2),
                                        ErpBadge(
                                          label: isVoid ? 'Void' : 'Selesai',
                                          tone: isVoid
                                              ? ErpBadgeTone.danger
                                              : ErpBadgeTone.success,
                                        ),
                                      ],
                                    ),
                                    onTap: () => _openReceiptSheet(s),
                                  ),
                                );
                              },
                            ),
                      ]),
                    ),
                  ),
                ],
              ),
            ),
          ),
      ],
    );
  }
}

/// Lifts the register clear of the shell's floating dock, which is painted over the screen.
///
/// The cart bar is pinned to the bottom of the register and the cart panel opens from there, so
/// without this room both end up behind the dock.
class _AboveDock extends StatelessWidget {
  const _AboveDock({required this.child});

  /// The least the register needs to be usable: the search field, the cart bar and a first row.
  static const double _minHeight = 208;

  final Widget child;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding:
          EdgeInsets.only(bottom: FloatingNavShell.dockClearance(context)),
      // The room already holds the system inset, so the cart bar must not add it a second time.
      child: MediaQuery.removePadding(
        context: context,
        removeBottom: true,
        child: LayoutBuilder(
          builder: (context, constraints) {
            final height = constraints.maxHeight < _minHeight
                ? _minHeight
                : constraints.maxHeight;
            // With the keyboard open, a small phone leaves only a sliver of room. The register
            // keeps its size and the sliver shows its top, instead of the layout breaking apart.
            return ClipRect(
              child: OverflowBox(
                alignment: Alignment.topCenter,
                minHeight: height,
                maxHeight: height,
                child: child,
              ),
            );
          },
        ),
      ),
    );
  }
}

class _PosTabButton extends StatelessWidget {
  final IconData icon;
  final String label;
  final bool selected;
  final VoidCallback onTap;

  const _PosTabButton({
    required this.icon,
    required this.label,
    required this.selected,
    required this.onTap,
  });

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    return InkWell(
      borderRadius: BorderRadius.circular(t.radiusSm),
      onTap: onTap,
      child: Container(
        height: 40,
        padding: const EdgeInsets.symmetric(horizontal: 8),
        decoration: BoxDecoration(
          color: selected ? t.accent : Colors.transparent,
          borderRadius: BorderRadius.circular(t.radiusSm),
        ),
        child: Row(
          mainAxisAlignment: MainAxisAlignment.center,
          children: [
            Icon(icon,
                size: 15, color: selected ? t.onAccent : t.textSecondary),
            const SizedBox(width: 5),
            Flexible(
              child: Text(
                label,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(
                  fontSize: 12,
                  fontWeight: selected ? FontWeight.w700 : FontWeight.w500,
                  color: selected ? t.onAccent : t.textPrimary,
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _HeroChip extends StatelessWidget {
  final String label;
  const _HeroChip({required this.label});

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
      decoration: BoxDecoration(
        color: Colors.white.withValues(alpha: 0.14),
        borderRadius: BorderRadius.circular(9999),
      ),
      child: Text(
        label,
        style: const TextStyle(
          fontSize: 11,
          fontWeight: FontWeight.w600,
          color: Colors.white,
        ),
      ),
    );
  }
}

class _PosReceiptSheet extends ConsumerStatefulWidget {
  final Map<String, dynamic> sale;
  final bool canVoid;

  const _PosReceiptSheet({required this.sale, required this.canVoid});

  @override
  ConsumerState<_PosReceiptSheet> createState() => _PosReceiptSheetState();
}

class _PosReceiptSheetState extends ConsumerState<_PosReceiptSheet> {
  bool _pdfBusy = false;
  bool _voidBusy = false;

  Future<void> _openPdf() async {
    setState(() => _pdfBusy = true);
    try {
      final res = await ref
          .read(apiClientProvider)
          .fetchPosReceiptPdf(widget.sale['id'].toString());
      final url = res['download_url']?.toString() ?? '';
      if (url.isNotEmpty) {
        final opened = await ref.read(appUpdateServiceProvider).openUpdateUrl(url);
        if (!opened && mounted) {
          await Clipboard.setData(ClipboardData(text: url));
          if (mounted) {
            ScaffoldMessenger.of(context).showSnackBar(
              const SnackBar(content: Text('Tautan struk PDF disalin ke clipboard.')),
            );
          }
        }
      }
    } catch (err) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(err.toString())));
      }
    } finally {
      if (mounted) setState(() => _pdfBusy = false);
    }
  }

  Future<void> _copyReceiptText() async {
    final s = widget.sale;
    final items = (s['items'] as List<dynamic>?) ?? const [];
    final buf = StringBuffer()
      ..writeln('EKALLIPTUS DIGITAL - STRUK POS')
      ..writeln('No: ${s['sale_number']}')
      ..writeln('Waktu: ${formatShortDateTime(s['created_at']?.toString())}')
      ..writeln('Kasir: ${s['cashier_name']}');
    for (final raw in items) {
      final it = raw as Map<String, dynamic>;
      buf.writeln('${it['item_name']} (${it['qty']} ${it['unit']}) - ${formatRupiah(it['line_total'])}');
      for (final line in receiptModifierLines(it)) {
        buf.writeln('  ${line.$1}: ${line.$2 < 0 ? '-' : '+'}${formatRupiah(line.$2.abs())}');
      }
    }
    buf.writeln('TOTAL: ${formatRupiah(s['total_amount'])}');
    await Clipboard.setData(ClipboardData(text: buf.toString()));
    if (mounted) {
      ScaffoldMessenger.of(context).showSnackBar(
        const SnackBar(content: Text('Teks struk disalin ke clipboard.')),
      );
    }
  }

  Future<void> _confirmVoid() async {
    final confirm = await showErpConfirmDialog(
      context,
      title: 'Void / Retur ${widget.sale['sale_number']}?',
      message:
          'Saldo kas ${formatRupiah(widget.sale['total_amount'])} akan ditarik kembali dan stok gudang akan dipulihkan.',
      confirmLabel: 'Ya, Void',
      destructive: true,
    );
    if (!confirm || !mounted) return;
    setState(() => _voidBusy = true);
    try {
      await ref
          .read(apiClientProvider)
          .voidPosSale(widget.sale['id'].toString(), reason: 'Void / Retur Kasir Mobile');
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text('Transaksi ${widget.sale['sale_number']} dibatalkan (void).')),
        );
        Navigator.of(context).pop(true);
      }
    } catch (err) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(err.toString())));
      }
    } finally {
      if (mounted) setState(() => _voidBusy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    final s = widget.sale;
    final items = (s['items'] as List<dynamic>?) ?? const [];
    final isVoid = s['status'] == 'void';

    return ErpBottomSheetFrame(
      title: 'Struk ${s['sale_number']}',
      subtitle: '${formatShortDateTime(s['created_at']?.toString())} · ${s['cashier_name']}',
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (isVoid) ...[
            const ErpBadge(label: 'TRANSAKSI VOID / DIBATALKAN', tone: ErpBadgeTone.danger),
            const SizedBox(height: 10),
          ],
          Container(
            padding: const EdgeInsets.all(12),
            decoration: BoxDecoration(
              color: t.surfaceSubtle,
              borderRadius: BorderRadius.circular(t.radiusMd),
              border: Border.all(color: t.border),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                for (final raw in items)
                  Builder(
                    builder: (_) {
                      final it = raw as Map<String, dynamic>;
                      return Padding(
                        padding: const EdgeInsets.only(bottom: 6),
                        // What the job was made of, so the customer sees why
                        // it cost that.
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                            Row(
                              mainAxisAlignment: MainAxisAlignment.spaceBetween,
                              children: [
                                Expanded(
                                  child: Text(
                                    '${it['item_name']} (${it['qty']} ${it['unit']})',
                                    style: Theme.of(context).textTheme.bodyMedium,
                                  ),
                                ),
                                Text(
                                  formatRupiah(it['line_total']),
                                  style: Theme.of(context).textTheme.labelLarge,
                                ),
                              ],
                            ),
                            for (final line in receiptModifierLines(it))
                              Padding(
                                padding: const EdgeInsets.only(left: 12, top: 2),
                                child: Row(
                                  mainAxisAlignment:
                                      MainAxisAlignment.spaceBetween,
                                  children: [
                                    Text(
                                      line.$1,
                                      style: Theme.of(context).textTheme.bodySmall,
                                    ),
                                    Text(
                                      line.$2 < 0
                                          ? '-${formatRupiah(line.$2.abs())}'
                                          : '+${formatRupiah(line.$2)}',
                                      style: Theme.of(context).textTheme.bodySmall,
                                    ),
                                  ],
                                ),
                              ),
                          ],
                        ),
                      );
                    },
                  ),
                Divider(color: t.border),
                Row(
                  mainAxisAlignment: MainAxisAlignment.spaceBetween,
                  children: [
                    const Text('Subtotal'),
                    Text(formatRupiah(s['subtotal'])),
                  ],
                ),
                if ((int.tryParse((s['discount_amount'] ?? '0').toString()) ?? 0) > 0)
                  Row(
                    mainAxisAlignment: MainAxisAlignment.spaceBetween,
                    children: [
                      const Text('Diskon'),
                      Text('-${formatRupiah(s['discount_amount'])}'),
                    ],
                  ),
                if ((int.tryParse((s['tax_amount'] ?? '0').toString()) ?? 0) > 0)
                  Row(
                    mainAxisAlignment: MainAxisAlignment.spaceBetween,
                    children: [
                      Text('PPN (${s['tax_percent']}%)'),
                      Text(formatRupiah(s['tax_amount'])),
                    ],
                  ),
                const SizedBox(height: 6),
                Row(
                  mainAxisAlignment: MainAxisAlignment.spaceBetween,
                  children: [
                    Text('TOTAL', style: Theme.of(context).textTheme.titleMedium),
                    Text(
                      formatRupiah(s['total_amount']),
                      style: TextStyle(fontWeight: FontWeight.w700, color: t.accentHover),
                    ),
                  ],
                ),
                const SizedBox(height: 4),
                Row(
                  mainAxisAlignment: MainAxisAlignment.spaceBetween,
                  children: [
                    const Text('Dibayar'),
                    Text(formatRupiah(s['paid_amount'])),
                  ],
                ),
                Row(
                  mainAxisAlignment: MainAxisAlignment.spaceBetween,
                  children: [
                    const Text('Kembalian'),
                    Text(formatRupiah(s['change_amount'])),
                  ],
                ),
              ],
            ),
          ),
          const SizedBox(height: 14),
          Row(
            children: [
              Expanded(
                child: OutlinedButton.icon(
                  onPressed: _pdfBusy ? null : _openPdf,
                  icon: const Icon(Icons.picture_as_pdf_outlined, size: 18),
                  label: Text(_pdfBusy ? 'Membuat...' : 'Struk PDF'),
                ),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: OutlinedButton.icon(
                  onPressed: _copyReceiptText,
                  icon: const Icon(Icons.copy_outlined, size: 18),
                  label: const Text('Salin Struk'),
                ),
              ),
            ],
          ),
          if (widget.canVoid && !isVoid) ...[
            const SizedBox(height: 8),
            OutlinedButton.icon(
              style: OutlinedButton.styleFrom(
                foregroundColor: t.danger,
                side: BorderSide(color: t.danger.withValues(alpha: 0.45)),
              ),
              onPressed: _voidBusy ? null : _confirmVoid,
              icon: const Icon(Icons.undo_rounded, size: 18),
              label: Text(_voidBusy ? 'Memproses...' : 'Void / Retur Transaksi'),
            ),
          ],
        ],
      ),
    );
  }
}
