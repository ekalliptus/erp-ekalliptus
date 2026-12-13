import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/providers/app_providers.dart';
import '../../core/theme/eucalyptus_theme.dart';
import '../../core/utils/formatters.dart';
import 'pos_catalog.dart';

/// Owner-only bottom sheet to Create, Edit, and Delete POS services and products.
class PosCatalogManageSheet extends ConsumerStatefulWidget {
  const PosCatalogManageSheet({
    super.key,
    required this.warehouseId,
    this.onChanged,
    this.onNotice,
  });

  final String warehouseId;
  final VoidCallback? onChanged;
  final void Function(String message)? onNotice;

  @override
  ConsumerState<PosCatalogManageSheet> createState() =>
      _PosCatalogManageSheetState();
}

class _PosCatalogManageSheetState extends ConsumerState<PosCatalogManageSheet> {
  bool _showForm = false;
  PosProduct? _editing;
  String? _confirmDeleteId;
  bool _saving = false;
  String? _formError;
  final _searchCtrl = TextEditingController();
  final _formKey = GlobalKey<FormState>();

  String _itemType = 'service';
  bool _allowCustomPrice = true;
  final _nameCtrl = TextEditingController();
  final _sellPriceCtrl = TextEditingController();
  final _costPriceCtrl = TextEditingController();
  final _unitCtrl = TextEditingController(text: 'jasa');
  final _skuCtrl = TextEditingController();
  final _barcodeCtrl = TextEditingController();
  final _stockCtrl = TextEditingController(text: '0');
  final _minStockCtrl = TextEditingController(text: '0');

  @override
  void initState() {
    super.initState();
    _searchCtrl.addListener(() => setState(() {}));
  }

  @override
  void dispose() {
    _searchCtrl.dispose();
    _nameCtrl.dispose();
    _sellPriceCtrl.dispose();
    _costPriceCtrl.dispose();
    _unitCtrl.dispose();
    _skuCtrl.dispose();
    _barcodeCtrl.dispose();
    _stockCtrl.dispose();
    _minStockCtrl.dispose();
    super.dispose();
  }

  static int? _parseOptionalMoney(String raw) {
    final trimmed = raw.trim();
    if (trimmed.isEmpty) return 0;
    final stripped =
        trimmed.replaceAll(RegExp(r'rp|\s|\.|,', caseSensitive: false), '');
    if (RegExp(r'^0+$').hasMatch(stripped)) return 0;
    return parseRupiahInput(trimmed);
  }

  void _selectType(String next) {
    final prev = _itemType;
    setState(() {
      _itemType = next;
      if (_editing == null && prev != next) {
        if (next == 'service') {
          if (_unitCtrl.text.trim().isEmpty || _unitCtrl.text.trim() == 'pcs') {
            _unitCtrl.text = 'jasa';
          }
          _allowCustomPrice = true;
        } else {
          if (_unitCtrl.text.trim().isEmpty ||
              _unitCtrl.text.trim() == 'jasa') {
            _unitCtrl.text = 'pcs';
          }
          _allowCustomPrice = false;
        }
      }
    });
  }

  void _openCreate() {
    setState(() {
      _editing = null;
      _itemType = 'service';
      _allowCustomPrice = true;
      _nameCtrl.clear();
      _sellPriceCtrl.clear();
      _costPriceCtrl.clear();
      _unitCtrl.text = 'jasa';
      _skuCtrl.clear();
      _barcodeCtrl.clear();
      _stockCtrl.text = '0';
      _minStockCtrl.text = '0';
      _formError = null;
      _confirmDeleteId = null;
      _showForm = true;
    });
  }

  void _openEdit(PosProduct product) {
    setState(() {
      _editing = product;
      _itemType = product.itemType;
      _allowCustomPrice = product.allowCustomPrice;
      _nameCtrl.text = product.name;
      _sellPriceCtrl.text = '${product.price}';
      _costPriceCtrl.text = product.costPrice > 0 ? '${product.costPrice}' : '';
      _unitCtrl.text = product.unit;
      _skuCtrl.text = product.sku;
      _barcodeCtrl.text = product.barcode ?? '';
      _stockCtrl.text = '${product.stock}';
      _minStockCtrl.text = '${product.minStock}';
      _formError = null;
      _confirmDeleteId = null;
      _showForm = true;
    });
  }

  Future<void> _save() async {
    if (_saving || !_formKey.currentState!.validate()) return;
    final name = _nameCtrl.text.trim();
    final sellPrice = parseRupiahInput(_sellPriceCtrl.text);
    final costPrice = _parseOptionalMoney(_costPriceCtrl.text) ?? 0;
    final unit = _unitCtrl.text.trim().isEmpty
        ? (_itemType == 'service' ? 'jasa' : 'pcs')
        : _unitCtrl.text.trim();
    final sku = _skuCtrl.text.trim();
    final barcode = _barcodeCtrl.text.trim();

    if (sellPrice == null || sellPrice <= 0) return;

    setState(() {
      _saving = true;
      _formError = null;
    });
    try {
      final api = ref.read(apiClientProvider);
      if (_editing == null) {
        final initialStock = _itemType == 'product'
            ? (int.tryParse(_stockCtrl.text.trim()) ?? 0).clamp(0, 1000000)
            : 0;
        final minStock = _itemType == 'product'
            ? (int.tryParse(_minStockCtrl.text.trim()) ?? 0).clamp(0, 1000000)
            : 0;
        await api.createPosCatalogItem({
          'name': name,
          'item_type': _itemType,
          'sell_price': sellPrice,
          'cost_price': costPrice,
          'unit': unit,
          'allow_custom_price': _allowCustomPrice,
          if (sku.isNotEmpty) 'sku': sku,
          if (barcode.isNotEmpty) 'barcode': barcode,
          'min_stock': minStock,
          'initial_stock': initialStock,
          if (initialStock > 0 && widget.warehouseId.isNotEmpty)
            'warehouse_id': widget.warehouseId,
        });
        widget.onNotice?.call('$name ditambahkan ke katalog POS.');
      } else {
        final stockQty = _itemType == 'product'
            ? (int.tryParse(_stockCtrl.text.trim()) ?? 0).clamp(0, 1000000)
            : null;
        final minStock = _itemType == 'product'
            ? (int.tryParse(_minStockCtrl.text.trim()) ?? 0).clamp(0, 1000000)
            : 0;
        await api.updatePosCatalogItem(_editing!.id, {
          'name': name,
          'item_type': _itemType,
          'sell_price': sellPrice,
          'cost_price': costPrice,
          'unit': unit,
          'allow_custom_price': _allowCustomPrice,
          if (sku.isNotEmpty) 'sku': sku,
          'barcode': barcode.isEmpty ? null : barcode,
          'min_stock': minStock,
          if (stockQty != null) 'stock_qty': stockQty,
          if (stockQty != null && widget.warehouseId.isNotEmpty)
            'warehouse_id': widget.warehouseId,
        });
        widget.onNotice?.call('$name diperbarui.');
      }
      ref.invalidate(posCatalogProvider(widget.warehouseId));
      widget.onChanged?.call();
      if (mounted) {
        setState(() {
          _showForm = false;
          _editing = null;
        });
      }
    } catch (err) {
      if (mounted) {
        setState(() => _formError = err.toString());
      }
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }

  Future<void> _deleteItem(PosProduct product) async {
    if (_saving) return;
    setState(() => _saving = true);
    try {
      final api = ref.read(apiClientProvider);
      final res = await api.deletePosCatalogItem(product.id);
      ref.invalidate(posCatalogProvider(widget.warehouseId));
      widget.onChanged?.call();
      final mode = res['mode']?.toString();
      widget.onNotice?.call(
        mode == 'archived'
            ? '${product.name} diarsipkan agar riwayat transaksi aman.'
            : '${product.name} dihapus.',
      );
      if (mounted) setState(() => _confirmDeleteId = null);
    } catch (err) {
      if (mounted) setState(() => _formError = err.toString());
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    final catalogAsync = ref.watch(posCatalogProvider(widget.warehouseId));
    final maxHeight = MediaQuery.sizeOf(context).height * 0.88;

    return Padding(
      padding: EdgeInsets.only(bottom: MediaQuery.viewInsetsOf(context).bottom),
      child: ConstrainedBox(
        constraints: BoxConstraints(maxHeight: maxHeight),
        child: Padding(
          padding: const EdgeInsets.fromLTRB(16, 14, 16, 16),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  Expanded(
                    child: Text(
                      _showForm
                          ? (_editing == null
                              ? 'Tambah Produk / Jasa'
                              : 'Edit Produk / Jasa')
                          : 'Kelola Katalog POS',
                      style: Theme.of(context)
                          .textTheme
                          .titleLarge
                          ?.copyWith(fontWeight: FontWeight.w700),
                    ),
                  ),
                  IconButton(
                    tooltip: 'Tutup katalog',
                    onPressed: _saving ? null : () => Navigator.of(context).pop(),
                    icon: const Icon(Icons.close_rounded),
                  ),
                ],
              ),
              const SizedBox(height: 8),
              if (_showForm)
                Expanded(child: _buildForm(context, t))
              else
                Expanded(child: _buildList(context, t, catalogAsync)),
            ],
          ),
        ),
      ),
    );
  }

  Widget _buildList(BuildContext context, EucalyptusTokens t,
      AsyncValue<PosCatalog> catalogAsync) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        TextField(
          controller: _searchCtrl,
          decoration: const InputDecoration(
            hintText: 'Cari nama / SKU...',
            prefixIcon: Icon(Icons.search, size: 20),
          ),
        ),
        const SizedBox(height: 8),
        FilledButton.icon(
          onPressed: _openCreate,
          style: FilledButton.styleFrom(minimumSize: const Size.fromHeight(48)),
          icon: const Icon(Icons.add, size: 18),
          label: const Text('Tambah Produk / Jasa'),
        ),
        const SizedBox(height: 10),
        Expanded(
          child: catalogAsync.when(
            loading: () => const Center(child: CircularProgressIndicator()),
            error: (err, _) => Center(child: Text(err.toString())),
            data: (catalog) {
              final q = _searchCtrl.text.trim().toLowerCase();
              final items = q.isEmpty
                  ? catalog.products
                  : catalog.products
                      .where((p) =>
                          p.name.toLowerCase().contains(q) ||
                          p.sku.toLowerCase().contains(q))
                      .toList();
              if (items.isEmpty) {
                return const Center(
                    child: Text('Belum ada produk atau jasa di katalog.'));
              }
              return ListView.separated(
                itemCount: items.length,
                separatorBuilder: (_, __) => Divider(height: 1, color: t.border),
                itemBuilder: (context, index) {
                  final p = items[index];
                  final confirming = _confirmDeleteId == p.id;
                  return Padding(
                    padding: const EdgeInsets.symmetric(vertical: 8),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        Row(
                          children: [
                            Expanded(
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Wrap(
                                    spacing: 6,
                                    runSpacing: 4,
                                    crossAxisAlignment: WrapCrossAlignment.center,
                                    children: [
                                      Container(
                                        padding: const EdgeInsets.symmetric(
                                            horizontal: 6, vertical: 2),
                                        decoration: BoxDecoration(
                                          color: p.isService
                                              ? t.accentSoft
                                              : t.surface,
                                          borderRadius: BorderRadius.circular(6),
                                          border: Border.all(color: t.border),
                                        ),
                                        child: Text(
                                          p.isService ? 'Jasa' : 'Produk',
                                          style: Theme.of(context)
                                              .textTheme
                                              .labelSmall
                                              ?.copyWith(
                                                  color: p.isService
                                                      ? t.accent
                                                      : t.textSecondary,
                                                  fontWeight: FontWeight.w700),
                                        ),
                                      ),
                                      if (p.allowCustomPrice)
                                        Text('+ Custom',
                                            style: Theme.of(context)
                                                .textTheme
                                                .labelSmall
                                                ?.copyWith(
                                                    color: t.warning,
                                                    fontWeight: FontWeight.w700)),
                                    ],
                                  ),
                                  const SizedBox(height: 2),
                                  Text(
                                    p.name,
                                    maxLines: 2,
                                    overflow: TextOverflow.ellipsis,
                                    style: Theme.of(context)
                                        .textTheme
                                        .bodyMedium
                                        ?.copyWith(fontWeight: FontWeight.w600),
                                  ),
                                  Text(
                                    'Patokan ${formatRupiah(p.price)} / ${p.unit}${p.isService ? '' : ' | Stok ${p.stock}'}',
                                    style: Theme.of(context).textTheme.bodySmall,
                                  ),
                                ],
                              ),
                            ),
                            IconButton(
                              tooltip: 'Edit ${p.name}',
                              onPressed: () => _openEdit(p),
                              icon: const Icon(Icons.edit_outlined, size: 20),
                            ),
                            if (!confirming)
                              IconButton(
                                tooltip: 'Hapus ${p.name}',
                                onPressed: () =>
                                    setState(() => _confirmDeleteId = p.id),
                                icon: Icon(Icons.delete_outline,
                                    size: 20, color: t.danger),
                              ),
                          ],
                        ),
                        if (confirming)
                          Padding(
                            padding: const EdgeInsets.only(top: 6),
                            child: Wrap(
                              spacing: 8,
                              runSpacing: 4,
                              alignment: WrapAlignment.end,
                              crossAxisAlignment: WrapCrossAlignment.center,
                              children: [
                                TextButton(
                                  onPressed:
                                      _saving ? null : () => _deleteItem(p),
                                  style: TextButton.styleFrom(
                                      minimumSize: const Size(48, 44),
                                      foregroundColor: t.danger),
                                  child: const Text('Konfirmasi Hapus'),
                                ),
                                OutlinedButton(
                                  onPressed: () =>
                                      setState(() => _confirmDeleteId = null),
                                  style: OutlinedButton.styleFrom(
                                      minimumSize: const Size(48, 44)),
                                  child: const Text('Batal'),
                                ),
                              ],
                            ),
                          ),
                      ],
                    ),
                  );
                },
              );
            },
          ),
        ),
      ],
    );
  }

  Widget _buildForm(BuildContext context, EucalyptusTokens t) {
    return SingleChildScrollView(
      child: Form(
        key: _formKey,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              children: [
                Expanded(
                  child: ChoiceChip(
                    selected: _itemType == 'service',
                    label: const Text('Jasa / Layanan'),
                    onSelected: (_) => _selectType('service'),
                  ),
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: ChoiceChip(
                    selected: _itemType == 'product',
                    label: const Text('Produk Fisik'),
                    onSelected: (_) => _selectType('product'),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 10),
            TextFormField(
              controller: _nameCtrl,
              decoration:
                  const InputDecoration(labelText: 'Nama Produk / Jasa'),
              validator: (v) => (v == null || v.trim().length < 2)
                  ? 'Minimal 2 karakter.'
                  : null,
            ),
            const SizedBox(height: 10),
            Row(
              children: [
                Expanded(
                  flex: 2,
                  child: TextFormField(
                    controller: _sellPriceCtrl,
                    keyboardType: TextInputType.number,
                    decoration: const InputDecoration(
                        labelText: 'Harga Patokan Fixed (Rp)'),
                    validator: (v) => (parseRupiahInput(v ?? '') == null)
                        ? 'Harga harus > 0.'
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
            const SizedBox(height: 6),
            CheckboxListTile(
              value: _allowCustomPrice,
              contentPadding: EdgeInsets.zero,
              title: const Text('Izinkan biaya tambahan custom di kasir'),
              subtitle: const Text(
                'Contoh: harga baterai/sparepart ditambahkan di atas jasa fixed.',
              ),
              onChanged: (v) => setState(() => _allowCustomPrice = v ?? false),
            ),
            Row(
              children: [
                Expanded(
                  child: TextFormField(
                    controller: _costPriceCtrl,
                    keyboardType: TextInputType.number,
                    decoration: const InputDecoration(
                        labelText: 'Harga Modal (Opsional)'),
                    validator: (v) => _parseOptionalMoney(v ?? '') == null
                        ? 'Angka tidak valid.'
                        : null,
                  ),
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: TextFormField(
                    controller: _skuCtrl,
                    decoration: const InputDecoration(
                        labelText: 'SKU (Auto jika kosong)'),
                  ),
                ),
              ],
            ),
            if (_itemType == 'product') ...[
              const SizedBox(height: 10),
              Row(
                children: [
                  Expanded(
                    child: TextFormField(
                      controller: _stockCtrl,
                      keyboardType: TextInputType.number,
                      decoration: InputDecoration(
                          labelText:
                              _editing == null ? 'Stok Awal' : 'Stok Gudang'),
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: TextFormField(
                      controller: _minStockCtrl,
                      keyboardType: TextInputType.number,
                      decoration:
                          const InputDecoration(labelText: 'Stok Minimum'),
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 10),
              TextFormField(
                controller: _barcodeCtrl,
                decoration:
                    const InputDecoration(labelText: 'Barcode (Opsional)'),
              ),
            ],
            if (_formError != null) ...[
              const SizedBox(height: 10),
              Text(_formError!,
                  style: TextStyle(color: t.danger, fontSize: 12)),
            ],
            const SizedBox(height: 14),
            Row(
              children: [
                Expanded(
                  child: OutlinedButton(
                    onPressed: _saving
                        ? null
                        : () => setState(() {
                              _showForm = false;
                              _editing = null;
                            }),
                    style: OutlinedButton.styleFrom(
                        minimumSize: const Size.fromHeight(48)),
                    child: const Text('Batal'),
                  ),
                ),
                const SizedBox(width: 8),
                Expanded(
                  flex: 2,
                  child: FilledButton(
                    onPressed: _saving ? null : _save,
                    style: FilledButton.styleFrom(
                        minimumSize: const Size.fromHeight(48)),
                    child: Text(_saving
                        ? 'Menyimpan...'
                        : (_editing == null ? 'Simpan Item' : 'Simpan Perubahan')),
                  ),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}
