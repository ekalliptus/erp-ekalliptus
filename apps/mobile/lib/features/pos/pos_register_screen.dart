import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/theme/eucalyptus_theme.dart';
import '../../core/utils/formatters.dart';
import '../common/erp_widgets.dart';
import 'pos_cart.dart';
import 'pos_catalog.dart';
import 'pos_catalog_manage_sheet.dart';
import 'pos_custom_price_sheet.dart';
import 'pos_payment_sheet.dart';
import 'pos_cart_panel.dart';

export 'pos_cart.dart';
export 'pos_catalog.dart';

const posPaymentMethods = [
  ('cash', 'Tunai', Icons.payments_rounded),
  ('qris', 'QRIS', Icons.qr_code_rounded),
  ('transfer', 'Transfer', Icons.account_balance_rounded),
  ('ewallet', 'E-Wallet', Icons.phone_android_rounded),
];

/// Where the cart appears on the screen: a bar at the bottom, or a panel pulled up.
enum CartView { bar, panel }

/// The cashier's screen: products to tap, the cart, and payment.
class PosRegisterScreen extends ConsumerStatefulWidget {
  const PosRegisterScreen({
    super.key,
    required this.canCreate,
    this.canManageCatalog = false,
    this.warehouseId = '',
    this.onNotice,
    this.onSale,
    this.onCatalogChanged,
    this.onScanBarcode,
    this.onAddManualItem,
  });

  final bool canCreate;
  final bool canManageCatalog;

  /// The warehouse whose stock is sold. Empty means the default one.
  final String warehouseId;
  final void Function(String message)? onNotice;

  /// Called with the saved sale, so the caller can show its receipt.
  final void Function(Map<String, dynamic> sale)? onSale;
  final VoidCallback? onCatalogChanged;

  /// Opens the device camera. Returns the scanned code, or null when cancelled.
  final Future<String?> Function()? onScanBarcode;
  final Future<void> Function()? onAddManualItem;

  @override
  ConsumerState<PosRegisterScreen> createState() => _PosRegisterScreenState();
}

class _PosRegisterScreenState extends ConsumerState<PosRegisterScreen> {
  final _cart = PosCart();
  final _searchCtrl = TextEditingController();
  CartView _cartView = CartView.bar;
  String _typeFilter = 'all';
  String _flashKey = '';
  int _flashToken = 0;

  String get _warehouseId => widget.warehouseId;

  @override
  void initState() {
    super.initState();
    _searchCtrl.addListener(() => setState(() {}));
  }

  @override
  void didUpdateWidget(covariant PosRegisterScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    // Another warehouse means other stock, so a cart from the old one must not be sold.
    if (oldWidget.warehouseId != widget.warehouseId && _cart.lines.isNotEmpty) {
      _cart.clear();
      _closeCart();
      _notice('Gudang berubah; keranjang dikosongkan.');
    }
  }

  @override
  void dispose() {
    _searchCtrl.dispose();
    super.dispose();
  }

  void _flash(String key) {
    setState(() => _flashKey = key);
    final token = ++_flashToken;
    Future<void>.delayed(const Duration(milliseconds: 350), () {
      if (mounted && token == _flashToken) setState(() => _flashKey = '');
    });
  }

  void _notice(String message) {
    final callback = widget.onNotice;
    if (callback != null) {
      callback(message);
      return;
    }
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(SnackBar(content: Text(message)));
  }

  Future<void> _add(PosProduct product) async {
    if (!widget.canCreate) return;
    if (product.price <= 0) {
      _notice('Harga jual ${product.name} belum diatur di Inventaris.');
      return;
    }
    if (!product.isService &&
        _cart.qtyInCartForProduct(product.id) + 1 > product.stock) {
      _notice(
          'Stok ${product.name} di gudang ini tersisa ${product.stock} ${product.unit}.');
      return;
    }

    var extraPrice = 0;
    String addonNote = '';
    if (product.allowCustomPrice) {
      final result = await showModalBottomSheet<PosCustomPriceResult>(
        context: context,
        useRootNavigator: true,
        isScrollControlled: true,
        useSafeArea: true,
        builder: (_) => PosCustomPriceSheet(
          name: product.name,
          basePrice: product.price,
          unit: product.unit,
        ),
      );
      if (!mounted || result == null) return;
      extraPrice = result.extraPrice;
      addonNote = result.addonNote;
    }

    if (!_cart.addProduct(product, extraPrice: extraPrice, addonNote: addonNote)) {
      _notice(
          'Stok ${product.name} di gudang ini tersisa ${product.stock} ${product.unit}.');
      return;
    }
    _flash('inv-${product.id}');
  }

  Future<void> _editCartAddon(PosLine line) async {
    final result = await showModalBottomSheet<PosCustomPriceResult>(
      context: context,
      useRootNavigator: true,
      isScrollControlled: true,
      useSafeArea: true,
      builder: (_) => PosCustomPriceSheet(
        name: line.baseName,
        basePrice: line.basePrice,
        unit: line.unit,
        initialAddon: line.customAddon,
        initialNote: line.addonNote ?? '',
        isEditing: true,
      ),
    );
    if (!mounted || result == null) return;
    setState(() {
      _cart.updateLineAddon(
        line.key,
        extraPrice: result.extraPrice,
        addonNote: result.addonNote,
      );
    });
    _flash(line.key);
  }

  Future<void> _openCatalogManager() async {
    await showModalBottomSheet<void>(
      context: context,
      useRootNavigator: true,
      isScrollControlled: true,
      useSafeArea: true,
      builder: (_) => PosCatalogManageSheet(
        warehouseId: _warehouseId,
        onChanged: widget.onCatalogChanged,
        onNotice: _notice,
      ),
    );
  }

  void _setQuantity(PosLine line, int qty) {
    if (!_cart.setQuantity(line.key, qty)) {
      _notice('Stok ${line.baseName} tersisa ${line.maxStock} ${line.unit}.');
      return;
    }
    setState(() {});
  }

  /// Adds a product found by its barcode or SKU. Returns false when no product has that code.
  bool addByCode(String code) {
    final key = code.trim().toLowerCase();
    if (key.isEmpty) return false;
    final catalog = ref.read(posCatalogProvider(_warehouseId)).asData?.value;
    for (final product in catalog?.products ?? const <PosProduct>[]) {
      if (product.barcode?.toLowerCase() == key ||
          product.sku.toLowerCase() == key) {
        unawaited(_add(product));
        return true;
      }
    }
    return false;
  }

  void addManualItem(
      {required String name,
      required int price,
      required int qty,
      required String unit}) {
    _cart.addManualItem(name: name, price: price, qty: qty, unit: unit);
    setState(() => _cartView = CartView.panel);
  }

  List<PosProduct> _visibleProducts(PosCatalog catalog) {
    final query = _searchCtrl.text.trim().toLowerCase();
    return catalog.products.where((p) {
      if (_typeFilter == 'service' && !p.isService) return false;
      if (_typeFilter == 'product' && p.isService) return false;
      if (query.isEmpty) return true;
      return p.name.toLowerCase().contains(query) ||
          p.sku.toLowerCase().contains(query) ||
          (p.barcode ?? '').toLowerCase().contains(query);
    }).toList();
  }

  Future<void> _openPayment(String method) async {
    final catalog = ref.read(posCatalogProvider(_warehouseId)).asData?.value;
    if (catalog == null) return;
    final accountId = catalog.accountIdFor(method);
    if (accountId == null) {
      // Stopping here explains the problem; the server would only say the account is missing.
      _notice(
          'Belum ada akun ${_accountKind(method)} yang aktif. Tambahkan akun di modul Keuangan.');
      return;
    }
    final sold = await showModalBottomSheet<Map<String, dynamic>>(
      context: context,
      // On top of the cart panel and of the shell hosting this screen.
      useRootNavigator: true,
      isScrollControlled: true,
      isDismissible: false,
      enableDrag: false,
      useSafeArea: true,
      builder: (_) => PosPaymentSheet(
        lines: _cart.lines,
        method: method,
        accountId: accountId,
        warehouseId: catalog.warehouseId,
      ),
    );
    if (!mounted || sold == null) return;
    setState(() {
      _cart.clear();
      _cartView = CartView.bar;
    });
    widget.onNotice?.call('Penjualan tersimpan.');
    final sale = sold['sale'];
    widget.onSale?.call(sale is Map ? Map<String, dynamic>.from(sale) : sold);
  }

  @override
  Widget build(BuildContext context) {
    return Stack(
      children: [
        Column(
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 12, 16, 8),
              child: Row(
                children: [
                  Expanded(
                    child: TextField(
                      controller: _searchCtrl,
                      textInputAction: TextInputAction.search,
                      decoration: const InputDecoration(
                          hintText: 'Cari produk atau scan barcode',
                          prefixIcon: Icon(Icons.search, size: 20)),
                      onSubmitted: (value) {
                        if (addByCode(value)) _searchCtrl.clear();
                      },
                    ),
                  ),
                  const SizedBox(width: 8),
                  IconButton.filledTonal(
                    tooltip: 'Scan barcode',
                    onPressed: _scanBarcode,
                    icon: const Icon(Icons.qr_code_scanner_rounded, size: 22),
                  ),
                  if (widget.canCreate) ...[
                    const SizedBox(width: 8),
                    IconButton.filledTonal(
                      tooltip: 'Item manual',
                      onPressed: _manualItem,
                      icon: const Icon(Icons.playlist_add_rounded, size: 22),
                    ),
                  ],
                  if (widget.canManageCatalog) ...[
                    const SizedBox(width: 8),
                    IconButton.filledTonal(
                      tooltip: 'Kelola katalog',
                      onPressed: _openCatalogManager,
                      icon: const Icon(Icons.tune_rounded, size: 22),
                    ),
                  ],
                ],
              ),
            ),
            Expanded(
              child: Consumer(
                builder: (context, ref, _) {
                  final catalogAsync =
                      ref.watch(posCatalogProvider(_warehouseId));
                  return catalogAsync.when(
                    loading: () =>
                        const Center(child: CircularProgressIndicator()),
                    error: (err, _) => ErpErrorCard(
                        message: err.toString(),
                        onRetry: () =>
                            ref.invalidate(posCatalogProvider(_warehouseId))),
                    data: (catalog) {
                      final hasServices =
                          catalog.products.any((p) => p.isService);
                      final products = _visibleProducts(catalog);
                      return Column(
                        children: [
                          if (hasServices)
                            SizedBox(
                              height: 44,
                              child: ListView(
                                padding:
                                    const EdgeInsets.symmetric(horizontal: 16),
                                scrollDirection: Axis.horizontal,
                                children: [
                                  for (final opt in const [
                                    ('all', 'Semua'),
                                    ('service', 'Jasa'),
                                    ('product', 'Produk'),
                                  ]) ...[
                                    ChoiceChip(
                                      selected: _typeFilter == opt.$1,
                                      label: Text(opt.$2),
                                      onSelected: (_) => setState(
                                          () => _typeFilter = opt.$1),
                                    ),
                                    const SizedBox(width: 8),
                                  ],
                                ],
                              ),
                            ),
                          Expanded(
                            child: products.isEmpty
                                ? const ErpEmptyCard(
                                    title: 'Produk tidak ditemukan',
                                    description:
                                        'Tambahkan produk atau jasa lewat Kelola katalog / Inventaris.')
                                : GridView.builder(
                                    padding: const EdgeInsets.fromLTRB(
                                        16, 4, 16, 16),
                                    gridDelegate:
                                        const SliverGridDelegateWithMaxCrossAxisExtent(
                                            maxCrossAxisExtent: 180,
                                            mainAxisSpacing: 10,
                                            crossAxisSpacing: 10,
                                            childAspectRatio: 0.98),
                                    itemCount: products.length,
                                    itemBuilder: (context, index) =>
                                        _buildProductTile(
                                            context, products[index]),
                                  ),
                          ),
                        ],
                      );
                    },
                  );
                },
              ),
            ),
            PosCartBar(
                lines: _cart.lines,
                canCreate: widget.canCreate,
                onOpen: _openCart),
          ],
        ),
        // The cart covers the products instead of taking space away from them.
        if (_cartView == CartView.panel)
          PosCartPanel(
            lines: _cart.lines,
            canCreate: widget.canCreate,
            flashKey: _flashKey,
            onClose: _closeCart,
            onQuantity: _setQuantity,
            onPay: _openPayment,
            onAddManualItem: widget.canCreate ? _manualItem : null,
            onEditAddon: widget.canCreate ? _editCartAddon : null,
          ),
      ],
    );
  }

  /// Names the kind of account a method needs, for the message when none is active.
  String _accountKind(String method) => switch (method) {
        'cash' => 'kas',
        'transfer' => 'bank',
        'ewallet' => 'e-wallet',
        _ => 'QRIS atau bank',
      };

  void _openCart() => setState(() => _cartView = CartView.panel);

  void _closeCart() => setState(() => _cartView = CartView.bar);

  Future<void> _scanBarcode() async {
    final code = await (widget.onScanBarcode ?? _typeCode)();
    if (!mounted || code == null || code.trim().isEmpty) return;
    if (!addByCode(code)) {
      _notice('Produk dengan barcode "${code.trim()}" tidak ditemukan.');
    }
  }

  /// Fallback for callers that do not provide a camera: the code is typed in.
  Future<String?> _typeCode() => Navigator.of(context).push<String>(
        MaterialPageRoute(builder: (_) => const _CodeEntryScreen()),
      );

  Future<void> _manualItem() async {
    final callback = widget.onAddManualItem;
    if (callback != null) return callback();
    final line = await showModalBottomSheet<PosLine>(
      context: context,
      useRootNavigator: true,
      isScrollControlled: true,
      useSafeArea: true,
      builder: (_) => const _ManualItemSheet(),
    );
    if (!mounted || line == null) return;
    _cart.addManualItem(
        name: line.name, price: line.price, qty: line.qty, unit: line.unit);
    setState(() => _cartView = CartView.panel);
  }

  Widget _buildProductTile(BuildContext context, PosProduct product) {
    final t = EucalyptusTokens.of(context);
    final isService = product.isService;
    final soldOut = !isService && product.stock <= 0;
    final inCart = _cart.qtyInCartForProduct(product.id);
    final flash =
        _flashKey == 'inv-${product.id}' || _flashKey.startsWith('inv-${product.id}-');
    return Semantics(
      button: true,
      enabled: !soldOut,
      label:
          '${product.name}, ${formatRupiah(product.price)} per ${product.unit}${isService ? ', jasa' : (soldOut ? ', stok habis' : ', stok ${product.stock}')}',
      child: Material(
        color: soldOut ? t.surface : (flash ? t.accentSoft : t.surface),
        borderRadius: BorderRadius.circular(t.radiusLg),
        child: InkWell(
          borderRadius: BorderRadius.circular(t.radiusLg),
          onTap: soldOut ? null : () => _add(product),
          child: Container(
            padding: const EdgeInsets.all(12),
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(t.radiusLg),
              border: Border.all(
                  color: flash ? t.accent : t.border, width: flash ? 2 : 1),
            ),
            child: Stack(
              children: [
                Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Expanded(
                      child: Row(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          // Beside the name, so it never covers its first letters.
                          if (inCart > 0) ...[
                            _CartCount(count: inCart),
                            const SizedBox(width: 6),
                          ],
                          Expanded(
                            child: Text(
                              product.name,
                              maxLines: 2,
                              overflow: TextOverflow.ellipsis,
                              style: Theme.of(context)
                                  .textTheme
                                  .bodyLarge
                                  ?.copyWith(fontWeight: FontWeight.w600),
                            ),
                          ),
                        ],
                      ),
                    ),
                    const SizedBox(height: 6),
                    FittedBox(
                      fit: BoxFit.scaleDown,
                      alignment: Alignment.centerLeft,
                      child: Text(formatRupiah(product.price),
                          style: Theme.of(context)
                              .textTheme
                              .titleLarge
                              ?.copyWith(
                                  fontWeight: FontWeight.w800,
                                  fontFeatures: const [
                                FontFeature.tabularFigures()
                              ])),
                    ),
                    Text('per ${product.unit}',
                        style: Theme.of(context).textTheme.bodySmall),
                  ],
                ),
                Positioned(
                  right: 0,
                  bottom: 0,
                  child: isService
                      ? Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            if (product.allowCustomPrice)
                              Padding(
                                padding: const EdgeInsets.only(right: 4),
                                child: Text(
                                  '+ Custom',
                                  style: Theme.of(context)
                                      .textTheme
                                      .labelSmall
                                      ?.copyWith(
                                          color: t.warning,
                                          fontWeight: FontWeight.w700),
                                ),
                              ),
                            Container(
                              padding: const EdgeInsets.symmetric(
                                  horizontal: 6, vertical: 2),
                              decoration: BoxDecoration(
                                color: t.accentSoft,
                                borderRadius: BorderRadius.circular(6),
                              ),
                              child: Text(
                                'Jasa',
                                style: Theme.of(context)
                                    .textTheme
                                    .labelSmall
                                    ?.copyWith(
                                        color: t.accent,
                                        fontWeight: FontWeight.w700),
                              ),
                            ),
                          ],
                        )
                      : Text(
                          soldOut ? 'Habis' : 'Stok ${product.stock}',
                          style: Theme.of(context).textTheme.labelSmall?.copyWith(
                              color: soldOut
                                  ? t.textMuted
                                  : (product.stock <= 10
                                      ? t.warning
                                      : t.textSecondary),
                              fontWeight: FontWeight.w600),
                        ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// How many of a product are in the cart, shown on its tile next to the name.
class _CartCount extends StatelessWidget {
  const _CartCount({required this.count});

  final int count;

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
      decoration: BoxDecoration(
          color: t.accent, borderRadius: BorderRadius.circular(t.radiusPill)),
      child: Text('$count',
          style: TextStyle(color: t.onAccent, fontWeight: FontWeight.w800)),
    );
  }
}

/// Asks for a barcode or SKU by hand, for a scanner that types what it reads.
class _CodeEntryScreen extends StatelessWidget {
  const _CodeEntryScreen();

  @override
  Widget build(BuildContext context) {
    final ctrl = TextEditingController();
    return Scaffold(
      appBar: AppBar(title: const Text('Scan barcode / SKU')),
      body: Padding(
        padding: const EdgeInsets.all(16),
        child: TextField(
          controller: ctrl,
          autofocus: true,
          decoration: const InputDecoration(
              labelText: 'Barcode atau SKU',
              hintText: 'Arahkan pemindai lalu tekan Enter'),
          onSubmitted: (value) => Navigator.of(context).pop(value),
        ),
      ),
    );
  }
}

/// An item the cashier types in: a service or something not kept in stock.
class _ManualItemSheet extends StatefulWidget {
  const _ManualItemSheet();

  @override
  State<_ManualItemSheet> createState() => _ManualItemSheetState();
}

class _ManualItemSheetState extends State<_ManualItemSheet> {
  final _nameCtrl = TextEditingController();
  final _priceCtrl = TextEditingController();
  final _qtyCtrl = TextEditingController(text: '1');
  final _unitCtrl = TextEditingController(text: 'pcs');
  final _formKey = GlobalKey<FormState>();

  @override
  void dispose() {
    _nameCtrl.dispose();
    _priceCtrl.dispose();
    _qtyCtrl.dispose();
    _unitCtrl.dispose();
    super.dispose();
  }

  void _save() {
    if (!_formKey.currentState!.validate()) return;
    final name = _nameCtrl.text.trim();
    final price = parseRupiahInput(_priceCtrl.text) ?? 0;
    final qty = int.tryParse(_qtyCtrl.text.trim()) ?? 1;
    final unit = _unitCtrl.text.trim().isEmpty ? 'pcs' : _unitCtrl.text.trim();
    if (price <= 0 || qty <= 0 || name.isEmpty) return;
    Navigator.of(context).pop(
      PosLine(
        key: 'manual-${DateTime.now().microsecondsSinceEpoch}',
        inventoryItemId: null,
        sku: null,
        name: name,
        unit: unit,
        price: price,
        qty: qty,
        maxStock: null,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: EdgeInsets.only(
          left: 16,
          right: 16,
          top: 16,
          bottom: MediaQuery.viewInsetsOf(context).bottom + 16),
      // Scrolls when the room above the keyboard is shorter than the form, as it is while the
      // form says what must still be filled in.
      child: SingleChildScrollView(
        child: Form(
          key: _formKey,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text('Item manual',
                  style: Theme.of(context).textTheme.titleLarge),
              const SizedBox(height: 12),
              TextFormField(
                controller: _nameCtrl,
                autofocus: true,
                decoration:
                    const InputDecoration(labelText: 'Nama item / jasa'),
                validator: (v) => (v == null || v.trim().isEmpty)
                    ? 'Nama wajib diisi.'
                    : null,
              ),
              const SizedBox(height: 8),
              TextFormField(
                controller: _priceCtrl,
                keyboardType: TextInputType.number,
                decoration: const InputDecoration(labelText: 'Harga (Rp)'),
                validator: (v) => (parseRupiahInput(v ?? '') == null)
                    ? 'Masukkan harga lebih dari 0.'
                    : null,
              ),
              const SizedBox(height: 8),
              Row(
                children: [
                  Expanded(
                    child: TextFormField(
                      controller: _qtyCtrl,
                      keyboardType: TextInputType.number,
                      decoration: const InputDecoration(labelText: 'Jumlah'),
                      validator: (v) =>
                          (int.tryParse((v ?? '').trim()) ?? 0) <= 0
                              ? 'Minimal 1.'
                              : null,
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: TextFormField(
                      controller: _unitCtrl,
                      decoration: const InputDecoration(labelText: 'Satuan'),
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 16),
              FilledButton(
                  onPressed: _save, child: const Text('Tambah ke keranjang')),
            ],
          ),
        ),
      ),
    );
  }
}

/// The bar at the bottom of the cashier screen: how much is in the cart, and a way to open it.
class PosCartBar extends StatelessWidget {
  const PosCartBar(
      {super.key,
      required this.lines,
      required this.canCreate,
      required this.onOpen});

  final List<PosLine> lines;
  final bool canCreate;
  final VoidCallback onOpen;

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    final totals = posTotals(lines);
    final empty = lines.isEmpty;
    return Material(
      color: t.surface,
      child: SafeArea(
        top: false,
        child: InkWell(
          onTap: empty ? null : onOpen,
          child: Container(
            width: double.infinity,
            padding: const EdgeInsets.fromLTRB(16, 12, 16, 12),
            decoration:
                BoxDecoration(border: Border(top: BorderSide(color: t.border))),
            child: Row(
              children: [
                Icon(Icons.shopping_bag_rounded,
                    color: empty ? t.textMuted : t.accent),
                const SizedBox(width: 10),
                Expanded(
                  child: Text(
                    empty
                        ? 'Keranjang kosong'
                        : '${totals.itemCount} item di keranjang',
                    style: Theme.of(context).textTheme.bodyLarge,
                  ),
                ),
                Text(
                  formatRupiah(totals.total),
                  style: Theme.of(context).textTheme.titleLarge?.copyWith(
                      fontWeight: FontWeight.w800,
                      fontFeatures: const [FontFeature.tabularFigures()]),
                ),
                const SizedBox(width: 6),
                Icon(Icons.expand_less_rounded,
                    color: empty ? t.textMuted : t.textSecondary),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
