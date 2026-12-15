import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:intl/intl.dart';
import '../../core/providers/app_providers.dart';
import '../../core/rbac/rbac_state.dart';
import '../../core/theme/eucalyptus_theme.dart';
import '../common/erp_widgets.dart';
import '../common/shimmer_skeleton.dart';
import '../shell/floating_nav_shell.dart';

/// Lives inside the Beranda branch so the floating dock stays and back returns to Beranda.
const websiteOrdersRoute = '/dashboard/website-orders';

const _pageSize = 30;

class WebsiteOrder {
  final String id;
  final String customerName;
  final String whatsapp;
  final String description;
  final String serviceType;
  final DateTime? createdAt;

  const WebsiteOrder({
    required this.id,
    required this.customerName,
    required this.whatsapp,
    required this.description,
    required this.serviceType,
    required this.createdAt,
  });

  factory WebsiteOrder.fromJson(Map<String, dynamic> json) => WebsiteOrder(
        id: (json['id'] ?? '').toString(),
        customerName: (json['customer_name'] ?? '').toString().trim(),
        whatsapp: (json['whatsapp'] ?? '').toString().trim(),
        description: (json['description'] ?? '').toString().trim(),
        serviceType: (json['service_type'] ?? '').toString(),
        createdAt: DateTime.tryParse((json['created_at'] ?? '').toString()),
      );

  String get serviceLabel => switch (serviceType) {
        'website' => 'Website',
        'mobile' => 'Aplikasi Mobile',
        'maintenance' => 'Maintenance',
        '' => 'Lainnya',
        _ => serviceType,
      };

  IconData get serviceIcon => switch (serviceType) {
        'website' => Icons.language,
        'mobile' => Icons.phone_android_outlined,
        'maintenance' => Icons.build_outlined,
        _ => Icons.move_to_inbox_outlined,
      };
}

/// WIB is UTC+7 all year, so the device's own zone never decides what the owner reads.
String formatWibDateTime(DateTime dt) =>
    '${DateFormat('dd MMM yyyy, HH:mm', 'id_ID').format(dt.toUtc().add(const Duration(hours: 7)))} WIB';

/// A wa.me link only for a plain international number (no `+`, no leading 0, 8-15 digits).
Uri? whatsappChatUri(String digits) =>
    RegExp(r'^[1-9]\d{7,14}$').hasMatch(digits)
        ? Uri.https('wa.me', '/$digits')
        : null;

class WebsiteOrdersScreen extends ConsumerStatefulWidget {
  final ErpProfile profile;

  const WebsiteOrdersScreen({super.key, required this.profile});

  @override
  ConsumerState<WebsiteOrdersScreen> createState() =>
      _WebsiteOrdersScreenState();
}

class _WebsiteOrdersScreenState extends ConsumerState<WebsiteOrdersScreen> {
  List<WebsiteOrder>? _orders;
  int _offset = 0;
  bool _hasMore = false;
  bool _loadingMore = false;
  Object? _error;
  // Drops a page that arrives after a newer refresh started.
  int _generation = 0;

  bool get _isOwner => widget.profile.roleCode == 'owner';

  @override
  void initState() {
    super.initState();
    if (_isOwner) _refresh();
  }

  /// One page and whether the server has more. An empty page never claims more.
  Future<(List<WebsiteOrder>, bool)> _fetch(int offset) async {
    final res = await ref
        .read(apiClientProvider)
        .fetchWebsiteOrders(limit: _pageSize, offset: offset);
    final raw = res['orders'];
    final page = [
      if (raw is List)
        for (final row in raw)
          if (row is Map) WebsiteOrder.fromJson(Map<String, dynamic>.from(row)),
    ];
    return (page, res['has_more'] == true && page.isNotEmpty);
  }

  Future<void> _refresh() async {
    final generation = ++_generation;
    setState(() {
      _error = null;
      _loadingMore = false;
    });
    try {
      final (page, hasMore) = await _fetch(0);
      if (!mounted || generation != _generation) return;
      setState(() {
        _orders = page;
        _offset = page.length;
        _hasMore = hasMore;
      });
    } catch (err) {
      if (!mounted || generation != _generation) return;
      if (_orders == null) {
        setState(() => _error = err);
      } else {
        _snack('Gagal memuat ulang: $err');
      }
    }
  }

  Future<void> _loadMore() async {
    final current = _orders;
    if (current == null || _loadingMore || !_hasMore) return;
    final generation = _generation;
    setState(() => _loadingMore = true);
    try {
      final (page, hasMore) = await _fetch(_offset);
      if (!mounted || generation != _generation) return;
      // New orders shift offsets, so a page can repeat rows already shown.
      final seen = {for (final o in current) o.id};
      setState(() {
        _orders = [...current, ...page.where((o) => seen.add(o.id))];
        _offset += page.length;
        _hasMore = hasMore;
        _loadingMore = false;
      });
    } catch (err) {
      if (!mounted || generation != _generation) return;
      setState(() => _loadingMore = false);
      _snack('Gagal memuat pesanan berikutnya: $err');
    }
  }

  Future<void> _followUp(WebsiteOrder order, Uri chat) async {
    final opened =
        await ref.read(appUpdateServiceProvider).openUpdateUrl(chat.toString());
    if (opened || !mounted) return;
    final number = '+${order.whatsapp}';
    await Clipboard.setData(ClipboardData(text: number));
    if (mounted) _snack('WhatsApp tidak bisa dibuka. Nomor $number disalin.');
  }

  void _snack(String text) {
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(content: Text(text), behavior: SnackBarBehavior.floating),
    );
  }

  @override
  Widget build(BuildContext context) {
    final orders = _orders;
    final canPop = Navigator.of(context).canPop();

    final header = Padding(
      padding: const EdgeInsets.only(bottom: 12),
      child: Row(
        children: [
          if (canPop)
            IconButton(
              tooltip: 'Kembali',
              onPressed: () => Navigator.of(context).maybePop(),
              icon: const Icon(Icons.arrow_back),
            ),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text('Pesanan Website',
                    style: Theme.of(context).textTheme.titleLarge),
                const SizedBox(height: 2),
                Text(
                  'Dari formulir website, terbaru di atas.',
                  style: Theme.of(context).textTheme.bodySmall,
                ),
              ],
            ),
          ),
          if (_isOwner)
            IconButton(
              tooltip: 'Muat ulang',
              onPressed: _refresh,
              icon: const Icon(Icons.refresh),
            ),
        ],
      ),
    );

    final List<Widget> body;
    if (!_isOwner) {
      body = const [
        ErpEmptyCard(
          title: 'Khusus Role Owner',
          description: 'Hanya Owner yang dapat melihat pesanan dari website.',
        ),
      ];
    } else if (_error != null) {
      body = [ErpErrorCard(message: '$_error', onRetry: _refresh)];
    } else if (orders == null) {
      body = [
        for (var i = 0; i < 4; i++)
          const Padding(
            padding: EdgeInsets.only(bottom: 10),
            child: SkeletonCard(child: _OrderSkeleton()),
          ),
      ];
    } else if (orders.isEmpty) {
      body = const [
        ErpEmptyCard(
          title: 'Belum ada pesanan website',
          description:
              'Pesanan yang dikirim lewat formulir website akan muncul di sini.',
        ),
      ];
    } else {
      body = [
        for (final order in orders)
          Padding(
            padding: const EdgeInsets.only(bottom: 10),
            child: _OrderCard(order: order, onFollowUp: _followUp),
          ),
        if (_hasMore)
          OutlinedButton.icon(
            onPressed: _loadingMore ? null : _loadMore,
            icon: _loadingMore
                ? const SizedBox.square(
                    dimension: 16,
                    child: CircularProgressIndicator(strokeWidth: 2),
                  )
                : const Icon(Icons.expand_more),
            label: Text(_loadingMore ? 'Memuat...' : 'Muat lebih banyak'),
          ),
      ];
    }

    final list = ListView(
      physics: const AlwaysScrollableScrollPhysics(),
      padding: EdgeInsets.fromLTRB(
          16, 12, 16, FloatingNavShell.dockClearance(context)),
      children: [header, ...body],
    );

    return RefreshIndicator(
      onRefresh: _isOwner ? _refresh : () async {},
      child: orders == null && _error == null && _isOwner
          ? Semantics(
              label: 'Memuat pesanan website...',
              liveRegion: true,
              child: ShimmerScope(child: list),
            )
          : list,
    );
  }
}

class _OrderCard extends StatelessWidget {
  final WebsiteOrder order;
  final Future<void> Function(WebsiteOrder order, Uri chat) onFollowUp;

  const _OrderCard({required this.order, required this.onFollowUp});

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    final text = Theme.of(context).textTheme;
    final chat = whatsappChatUri(order.whatsapp);
    final when =
        order.createdAt == null ? '-' : formatWibDateTime(order.createdAt!);

    return Card(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(14, 12, 14, 8),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Container(
                  width: 40,
                  height: 40,
                  decoration: BoxDecoration(
                    color: t.accentSoft,
                    borderRadius: BorderRadius.circular(t.radiusMd),
                  ),
                  child:
                      Icon(order.serviceIcon, size: 20, color: t.accentHover),
                ),
                const SizedBox(width: 12),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        order.customerName.isEmpty
                            ? 'Tanpa nama'
                            : order.customerName,
                        maxLines: 2,
                        overflow: TextOverflow.ellipsis,
                        style: text.titleSmall,
                      ),
                      const SizedBox(height: 2),
                      Text(
                        '${order.serviceLabel} · $when',
                        style: text.bodySmall?.copyWith(color: t.textMuted),
                      ),
                    ],
                  ),
                ),
              ],
            ),
            if (order.description.isNotEmpty) ...[
              const SizedBox(height: 10),
              // ponytail: full brief shown inline; add a collapse when long briefs crowd the list.
              Text(order.description, style: text.bodyMedium),
            ],
            const SizedBox(height: 4),
            Row(
              children: [
                Icon(Icons.phone_outlined, size: 16, color: t.textMuted),
                const SizedBox(width: 6),
                Expanded(
                  child: Text(
                    chat != null
                        ? '+${order.whatsapp}'
                        : (order.whatsapp.isEmpty ? '-' : order.whatsapp),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: text.bodyMedium?.copyWith(
                      color: t.textSecondary,
                      fontFeatures: const [FontFeature.tabularFigures()],
                    ),
                  ),
                ),
                TextButton.icon(
                  onPressed:
                      chat == null ? null : () => onFollowUp(order, chat),
                  icon: const Icon(Icons.chat_outlined, size: 18),
                  label: const Text('WhatsApp'),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

class _OrderSkeleton extends StatelessWidget {
  const _OrderSkeleton();

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            SkeletonBox(width: 40, height: 40, radius: t.radiusMd),
            const SizedBox(width: 12),
            const Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  FractionallySizedBox(
                      widthFactor: 0.6, child: SkeletonBox(height: 14)),
                  SizedBox(height: 7),
                  FractionallySizedBox(
                      widthFactor: 0.8, child: SkeletonBox(height: 11)),
                ],
              ),
            ),
          ],
        ),
        const SizedBox(height: 12),
        const SkeletonBox(height: 11),
        const SizedBox(height: 6),
        const FractionallySizedBox(
            widthFactor: 0.7, child: SkeletonBox(height: 11)),
      ],
    );
  }
}
