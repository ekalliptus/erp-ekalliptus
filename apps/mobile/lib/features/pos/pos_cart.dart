import 'pos_catalog.dart';
import 'pos_jobs.dart';

/// Computes unit price when an optional custom add-on is added on top of a fixed base price.
int computeCatalogUnitPrice(int basePrice, int customAddon) {
  final cleanBase = basePrice < 0 ? 0 : basePrice;
  final cleanAddon = customAddon < 0 ? 0 : customAddon;
  return cleanBase + cleanAddon;
}

/// Formats a catalog line display name with an optional custom add-on note for the receipt.
String formatCatalogLineName(String baseName, String? addonNote) {
  final cleanBase = baseName.trim();
  final cleanNote = (addonNote ?? '').trim();
  if (cleanNote.isEmpty) return cleanBase;
  return '$cleanBase (+ $cleanNote)';
}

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
    this.isService = false,
    this.allowCustomPrice = false,
    String? baseName,
    int? basePrice,
    this.customAddon = 0,
    this.addonNote,
    this.job,
  })  : baseName = baseName ?? name,
        basePrice = basePrice ?? price;

  final String key;

  /// The inventory product or service, or null for an item typed in by the cashier.
  final String? inventoryItemId;
  final String? sku;
  String name;
  final String unit;
  int price;
  int qty;

  /// Stock available in the chosen warehouse; null for a typed item or a service.
  final int? maxStock;
  final bool isService;
  final bool allowCustomPrice;
  final String baseName;
  final int basePrice;
  int customAddon;
  String? addonNote;

  /// The options picked for a repair job; null for any other line.
  final PosJob? job;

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
  int _lineSeq = 0;

  List<PosLine> get lines => List.unmodifiable(_lines);

  bool get isEmpty => _lines.isEmpty;

  void clear() => _lines.clear();

  int qtyInCartForProduct(String productId) => _lines
      .where((l) => l.inventoryItemId == productId)
      .fold(0, (sum, l) => sum + l.qty);

  /// Adds one of a product or service. Returns false when stock is exceeded or price is unset.
  bool addProduct(PosProduct product, {int extraPrice = 0, String? addonNote}) {
    if (product.price <= 0) return false;
    final cleanAddon = extraPrice < 0 ? 0 : extraPrice;
    final cleanNote = (addonNote ?? '').trim();
    final unitPrice = computeCatalogUnitPrice(product.price, cleanAddon);
    final itemName = formatCatalogLineName(product.name, cleanNote);

    if (!product.isService) {
      if (qtyInCartForProduct(product.id) + 1 > product.stock) return false;
    }

    final existing = _lines
        .where((l) =>
            l.inventoryItemId == product.id &&
            l.price == unitPrice &&
            l.name == itemName)
        .firstOrNull;
    if (existing != null) {
      existing.qty += 1;
      return true;
    }

    final baseKey = 'inv-${product.id}';
    final key = _lines.any((l) => l.key == baseKey)
        ? '$baseKey-${++_lineSeq}'
        : baseKey;
    _lines.add(
      PosLine(
        key: key,
        inventoryItemId: product.id,
        sku: product.sku,
        name: itemName,
        unit: product.unit,
        price: unitPrice,
        qty: 1,
        maxStock: product.isService ? null : product.stock,
        isService: product.isService,
        allowCustomPrice: product.allowCustomPrice,
        baseName: product.name,
        basePrice: product.price,
        customAddon: cleanAddon,
        addonNote: cleanNote.isEmpty ? null : cleanNote,
      ),
    );
    return true;
  }

  /// Updates the custom add-on charge and optional note on an existing cart line.
  bool updateLineAddon(String key,
      {required int extraPrice, String? addonNote}) {
    final index = _lines.indexWhere((l) => l.key == key);
    if (index < 0) return false;
    final line = _lines[index];
    final cleanAddon = extraPrice < 0 ? 0 : extraPrice;
    final cleanNote = (addonNote ?? '').trim();
    line.customAddon = cleanAddon;
    line.addonNote = cleanNote.isEmpty ? null : cleanNote;
    line.price = computeCatalogUnitPrice(line.basePrice, cleanAddon);
    line.name = formatCatalogLineName(line.baseName, line.addonNote);
    return true;
  }

  /// Puts a priced job on the cart in place of the line with that key, or at the end.
  void putLine(PosLine line, {String? replacingKey}) {
    final index = replacingKey == null
        ? -1
        : _lines.indexWhere((l) => l.key == replacingKey);
    if (index < 0) {
      _lines.add(line);
    } else {
      _lines[index] = line;
    }
  }

  /// Prices every line again from a catalog that was just reloaded.
  void reprice(List<PosProduct> products, {String basis = 'base'}) {
    final fresh = repriceCart(_lines, products, basis: basis);
    _lines
      ..clear()
      ..addAll(fresh);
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
    if (qty > line.qty && line.maxStock != null) {
      final otherQty = line.inventoryItemId == null
          ? 0
          : _lines
              .where((l) =>
                  l.inventoryItemId == line.inventoryItemId && l.key != key)
              .fold(0, (sum, l) => sum + l.qty);
      if (otherQty + qty > line.maxStock!) return false;
    }
    if (qty <= 0) {
      _lines.removeAt(index);
    } else {
      line.qty = qty;
    }
    return true;
  }
}
