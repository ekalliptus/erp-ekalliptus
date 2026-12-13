import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/providers/app_providers.dart';

/// One product or service the cashier can sell, with its stock in the chosen warehouse.
class PosProduct {
  const PosProduct({
    required this.id,
    required this.sku,
    required this.name,
    required this.unit,
    required this.price,
    required this.stock,
    this.barcode,
    this.itemType = 'product',
    this.allowCustomPrice = false,
    this.costPrice = 0,
    this.minStock = 0,
  });

  final String id;
  final String sku;
  final String? barcode;
  final String name;
  final String unit;
  final int price;
  final int stock;
  final String itemType;
  final bool allowCustomPrice;
  final int costPrice;
  final int minStock;

  bool get isService => itemType == 'service';

  factory PosProduct.fromJson(Map<String, dynamic> json, String? warehouseId) {
    final stocks = json['stocks_by_warehouse'];
    var stock = _wholeNumber(json['total_stock']);
    if (warehouseId != null && stocks is Map) {
      stock = _wholeNumber(stocks[warehouseId]);
    }
    final rawType = (json['item_type'] ?? 'product').toString();
    return PosProduct(
      id: json['id'].toString(),
      sku: (json['sku'] ?? '').toString(),
      barcode: json['barcode']?.toString(),
      name: (json['name'] ?? '').toString(),
      unit: (json['unit'] ?? 'pcs').toString(),
      price: _wholeNumber(json['sell_price']),
      stock: stock,
      itemType: rawType == 'service' ? 'service' : 'product',
      allowCustomPrice: json['allow_custom_price'] == true,
      costPrice: _wholeNumber(json['cost_price']),
      minStock: _wholeNumber(json['min_stock']),
    );
  }
}

/// Reads a number the server sends, whether it arrives as a number or as text ("52500").
int _wholeNumber(Object? value) => int.tryParse(value?.toString() ?? '') ?? 0;

/// The cashier's catalog: what can be sold and where the money can go.
class PosCatalog {
  const PosCatalog(
      {required this.products,
      required this.accounts,
      required this.warehouseId,
      this.warehouses = const [],
      this.defaultWarehouseId});

  final List<PosProduct> products;
  final List<Map<String, dynamic>> accounts;

  /// The warehouse whose stock is shown: the chosen one, or the shop's default.
  final String? warehouseId;

  /// Every warehouse of the shop, each with its id and name.
  final List<Map<String, dynamic>> warehouses;

  /// The warehouse sold from when the cashier has not chosen one.
  final String? defaultWarehouseId;

  factory PosCatalog.fromJson(
      Map<String, dynamic> json, String? selectedWarehouseId) {
    final warehouses = (json['warehouses'] as List<dynamic>? ?? const [])
        .whereType<Map>()
        .map((m) => Map<String, dynamic>.from(m))
        .toList();
    final defaultWarehouseId = (json['default_warehouse_id']?.toString()) ??
        (warehouses.isNotEmpty ? warehouses.first['id']?.toString() : null);
    final warehouseId = selectedWarehouseId ?? defaultWarehouseId;
    final products = (json['products'] as List<dynamic>? ?? const [])
        .whereType<Map>()
        .map((m) =>
            PosProduct.fromJson(Map<String, dynamic>.from(m), warehouseId))
        .toList();
    final accounts = (json['accounts'] as List<dynamic>? ?? const [])
        .whereType<Map>()
        .map((m) => Map<String, dynamic>.from(m))
        .where((m) => m['is_active'] != false)
        .toList();
    return PosCatalog(
        products: products,
        accounts: accounts,
        warehouseId: warehouseId,
        warehouses: warehouses,
        defaultWarehouseId: defaultWarehouseId);
  }

  /// Which account types can receive the money of each payment method, best first.
  ///
  /// The same rule as `accountFor` in `packages/contracts/src/pos.ts` and
  /// `ACCOUNT_KINDS_FOR_METHOD` in the Rust API; keep the three alike.
  static const _accountsForMethod = <String, List<String>>{
    'cash': ['cash'],
    'qris': ['qris', 'bank'],
    'transfer': ['bank'],
    'ewallet': ['ewallet', 'bank'],
  };

  /// Where the money goes: an account whose type fits the payment method, preferring one made
  /// for it (a QRIS account for a QRIS sale) over the bank.
  ///
  /// Null when nothing fits. Money must not be booked into an account of the wrong kind, so the
  /// caller stops the sale instead of guessing.
  String? accountIdFor(String paymentMethod) {
    for (final type in _accountsForMethod[paymentMethod] ?? const []) {
      for (final account in accounts) {
        if (account['type']?.toString() == type) {
          return account['id']?.toString();
        }
      }
    }
    return null;
  }
}

/// The cashier's catalog for the chosen warehouse. An empty warehouse id means "the default one".
final posCatalogProvider = FutureProvider.autoDispose
    .family<PosCatalog, String>((ref, warehouseId) async {
  final api = ref.watch(apiClientProvider);
  final json = await api.fetchPosCatalog();
  return PosCatalog.fromJson(json, warehouseId.isEmpty ? null : warehouseId);
});
