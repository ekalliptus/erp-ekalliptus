import 'pos_catalog.dart';

/// One line of the cashier's cart.
class PosLine {
  PosLine({
    required this.key,
    required this.inventoryItemId,
    required this.sku,
    required this.name,
    required this.unit,
    required this.price,
    required this.qty,
    required this.maxStock,
  });

  final String key;

  /// The inventory product, or null for an item typed in by the cashier.
  final String? inventoryItemId;
  final String? sku;
  final String name;
  final String unit;
  final int price;
  int qty;

  /// Stock available in the chosen warehouse; null for a typed item.
  final int? maxStock;

  int get total => price * qty;
}

/// A discount on the whole sale.
class PosDiscount {
  const PosDiscount.none()
      : type = 'none',
        value = 0;
  const PosDiscount.amount(this.value) : type = 'amount';
  const PosDiscount.percent(this.value) : type = 'percent';

  final String type;
  final int value;
}

class PosTotals {
  const PosTotals(
      {required this.subtotal,
      required this.discount,
      required this.tax,
      required this.total,
      required this.itemCount});

  final int subtotal;
  final int discount;
  final int tax;
  final int total;
  final int itemCount;
}

/// Adds up a cart the way the server does: discount first, then tax on what is left.
PosTotals posTotals(List<PosLine> cart,
    {PosDiscount discount = const PosDiscount.none(), int taxPercent = 0}) {
  var subtotal = 0;
  var count = 0;
  for (final line in cart) {
    subtotal += line.total;
    count += line.qty;
  }
  var discountAmount = 0;
  if (discount.type == 'percent') {
    discountAmount = subtotal * discount.value.clamp(0, 100) ~/ 100;
  }
  if (discount.type == 'amount') {
    discountAmount = discount.value.clamp(0, subtotal);
  }
  final taxable = subtotal - discountAmount;
  final tax = taxable * (taxPercent < 0 ? 0 : taxPercent) ~/ 100;
  return PosTotals(
      subtotal: subtotal,
      discount: discountAmount,
      tax: tax,
      total: taxable + tax,
      itemCount: count);
}

/// Why the sale cannot be charged yet, or null when it can.
String? blockReason(
    List<PosLine> cart, int total, String paymentMethod, int? cashPaid) {
  if (cart.isEmpty) return 'Keranjang masih kosong.';
  for (final line in cart) {
    if (line.maxStock != null && line.qty > line.maxStock!) {
      return 'Jumlah ${line.name} melebihi stok yang tersedia ($line.maxStock ${line.unit}).';
    }
  }
  if (total <= 0) return 'Total transaksi harus lebih dari Rp 0.';
  if (paymentMethod == 'cash' && (cashPaid == null || cashPaid < total)) {
    return 'Uang diterima kurang dari total tagihan.';
  }
  return null;
}

/// The change to hand back, or zero when the customer did not pay enough.
int changeFor(int total, int paid) => paid > total ? paid - total : 0;

/// Adds one keypad key to the amount typed so far. Each key adds a digit on the right.
String pushKey(String digits, String key) {
  if (!RegExp(r'^\d$').hasMatch(key) || digits.length >= 9) return digits;
  return (digits + key).replaceFirst(RegExp(r'^0+(?=\d)'), '');
}

/// What the keypad shows, in rupiah.
int moneyFromDigits(String digits) => digits.isEmpty ? 0 : int.parse(digits);

/// The cart of the cashier: what is being sold right now.
class PosCart {
  final List<PosLine> _lines = [];

  List<PosLine> get lines => List.unmodifiable(_lines);

  bool get isEmpty => _lines.isEmpty;

  void clear() => _lines.clear();

  /// Adds one of a product. Returns false when that would exceed the stock or the price is unset.
  bool addProduct(PosProduct product) {
    if (product.price <= 0) return false;
    final existing =
        _lines.where((l) => l.inventoryItemId == product.id).firstOrNull;
    if (existing != null) {
      if (existing.qty + 1 > product.stock) return false;
      existing.qty += 1;
      return true;
    }
    if (product.stock <= 0) return false;
    _lines.add(
      PosLine(
        key: 'inv-${product.id}',
        inventoryItemId: product.id,
        sku: product.sku,
        name: product.name,
        unit: product.unit,
        price: product.price,
        qty: 1,
        maxStock: product.stock,
      ),
    );
    return true;
  }

  /// Adds an item typed in by the cashier, such as a service or something not kept in stock.
  void addManualItem(
      {required String name,
      required int price,
      required int qty,
      required String unit}) {
    _lines.add(
      PosLine(
        key: 'manual-${DateTime.now().microsecondsSinceEpoch}',
        inventoryItemId: null,
        sku: null,
        name: name,
        unit: unit,
        price: price,
        qty: qty < 1 ? 1 : qty,
        maxStock: null,
      ),
    );
  }

  /// Sets a line's quantity; zero removes it. Returns false when it would exceed the stock.
  bool setQuantity(String key, int qty) {
    final index = _lines.indexWhere((l) => l.key == key);
    if (index < 0) return false;
    final line = _lines[index];
    if (line.maxStock != null && qty > line.maxStock!) return false;
    if (qty <= 0) {
      _lines.removeAt(index);
    } else {
      line.qty = qty;
    }
    return true;
  }
}
