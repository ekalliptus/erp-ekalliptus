import 'package:ekalliptus_erp_mobile/features/pos/pos_cart.dart';
import 'package:ekalliptus_erp_mobile/features/pos/pos_catalog.dart';
import 'package:flutter_test/flutter_test.dart';

PosLine line({String key = 'a', int price = 50000, int qty = 2, int? maxStock = 10}) => PosLine(
  key: key,
  inventoryItemId: 'p1',
  sku: 'SKU-1',
  name: 'Kertas HVS A4',
  unit: 'rim',
  price: price,
  qty: qty,
  maxStock: maxStock,
);

void main() {
  group('posTotals', () {
    test('adds up a cart in whole rupiah', () {
      final t = posTotals([line(), line(key: 'b', price: 2500, qty: 3)]);
      expect(t.total, 107500);
      expect(t.itemCount, 5);
    });

    test('rounds a percentage discount down and never below zero', () {
      final cart = [line(price: 9999, qty: 1)];
      expect(posTotals(cart, discount: const PosDiscount.percent(10)).discount, 999);
      expect(posTotals(cart, discount: const PosDiscount.percent(150)).discount, 9999);
      expect(posTotals(cart, discount: const PosDiscount.amount(50000)).discount, 9999);
      expect(posTotals(cart, discount: const PosDiscount.amount(-5)).discount, 0);
    });

    test('applies tax to the amount after the discount', () {
      final t = posTotals([line(price: 100000, qty: 1)], discount: const PosDiscount.amount(10000), taxPercent: 11);
      expect(t.discount, 10000);
      expect(t.tax, 9900);
      expect(t.total, 99900);
    });
  });

  group('PosCart', () {
    test('adds a product, then raises its quantity on later taps', () {
      const product = PosProduct(id: 'p1', sku: 'SKU-1', name: 'Kertas HVS A4', unit: 'rim', price: 50000, stock: 3);
      final cart = PosCart();
      cart.addProduct(product);
      cart.addProduct(product);
      expect(cart.lines.length, 1);
      expect(cart.lines.single.qty, 2);
      expect(cart.lines.single.maxStock, 3);
    });

    test('refuses to sell more than the stock in the warehouse', () {
      const product = PosProduct(id: 'p1', sku: 'SKU-1', name: 'Kertas HVS A4', unit: 'rim', price: 50000, stock: 1);
      final cart = PosCart();
      expect(cart.addProduct(product), isTrue);
      expect(cart.addProduct(product), isFalse, reason: 'the second tap would exceed the stock');
      expect(cart.lines.single.qty, 1);
    });

    test('removes a line when its quantity reaches zero', () {
      const product = PosProduct(id: 'p1', sku: 'SKU-1', name: 'Kertas HVS A4', unit: 'rim', price: 50000, stock: 5);
      final cart = PosCart()..addProduct(product);
      cart.setQuantity(cart.lines.single.key, 0);
      expect(cart.lines, isEmpty);
    });

    test('adds a typed item that is not kept in stock', () {
      final cart = PosCart()..addManualItem(name: 'Jasa Pasang', price: 25000, qty: 1, unit: 'layan');
      final l = cart.lines.single;
      expect(l.inventoryItemId, isNull);
      expect(l.maxStock, isNull);
      expect(l.name, 'Jasa Pasang');
    });

    test('adds a service without stock and supports fixed base + custom add-on pricing', () {
      expect(computeCatalogUnitPrice(75000, -100), 75000);
      expect(computeCatalogUnitPrice(75000, 150000), 225000);
      expect(formatCatalogLineName('Jasa Service HP', '  Baterai ori '), 'Jasa Service HP (+ Baterai ori)');

      const service = PosProduct(
        id: 'svc-1',
        sku: 'SVC-001',
        name: 'Jasa Service HP',
        unit: 'jasa',
        price: 75000,
        stock: 0,
        itemType: 'service',
        allowCustomPrice: true,
      );
      final cart = PosCart();
      expect(cart.addProduct(service, extraPrice: 150000, addonNote: 'Baterai ori'), isTrue);
      expect(cart.lines, hasLength(1));
      expect(cart.lines.single.name, 'Jasa Service HP (+ Baterai ori)');
      expect(cart.lines.single.price, 225000);
      expect(cart.lines.single.basePrice, 75000);
      expect(cart.lines.single.customAddon, 150000);
      expect(cart.lines.single.maxStock, isNull);
      expect(cart.lines.single.isService, isTrue);

      // Same add-on merges qty; different add-on creates a distinct cart line.
      expect(cart.addProduct(service, extraPrice: 150000, addonNote: 'Baterai ori'), isTrue);
      expect(cart.lines, hasLength(1));
      expect(cart.lines.single.qty, 2);

      expect(cart.addProduct(service, extraPrice: 50000, addonNote: 'Ganti konektor'), isTrue);
      expect(cart.lines, hasLength(2));

      expect(
        cart.updateLineAddon(cart.lines.last.key, extraPrice: 200000, addonNote: 'LCD Baru'),
        isTrue,
      );
      expect(cart.lines.last.price, 275000);
      expect(cart.lines.last.name, 'Jasa Service HP (+ LCD Baru)');
    });
  });

  group('blockReason', () {
    test('requires an explicit amount for cash, including an exact payment', () {
      expect(blockReason([line()], 100000, 'cash', null), isNotNull);
      expect(blockReason([line()], 100000, 'cash', 0), isNotNull);
      expect(blockReason([line()], 100000, 'cash', 100000), isNull);
    });

    test('explains why a sale cannot be charged', () {
      expect(blockReason([], 0, 'cash', 0), 'Keranjang masih kosong.');
      expect(blockReason([line()], 0, 'cash', 0), 'Total transaksi harus lebih dari Rp 0.');
      expect(blockReason([line()], 100000, 'cash', 99999), 'Uang diterima kurang dari total tagihan.');
      expect(blockReason([line()], 100000, 'cash', 100000), isNull);
      expect(blockReason([line()], 100000, 'qris', null), isNull);
      expect(blockReason([line(qty: 11, maxStock: 10)], 100000, 'qris', null), contains('melebihi stok'));
    });
  });

  group('cash keypad', () {
    test('adds one digit per key, the way a till does', () {
      var digits = '';
      for (final key in '100'.split('')) {
        digits = pushKey(digits, key);
      }
      expect(moneyFromDigits(digits), 100);
      var more = '100';
      for (final key in '000'.split('')) {
        more = pushKey(more, key);
      }
      expect(moneyFromDigits(more), 100000);
    });

    test('drops a leading zero and caps the length', () {
      expect(pushKey(pushKey('', '0'), '7'), '7');
      expect(pushKey('123456789', '1'), '123456789');
      expect(pushKey('123', '12'), '123');
    });

    test('gives change only when the customer paid enough', () {
      expect(changeFor(125000, 150000), 25000);
      expect(changeFor(125000, 100000), 0);
    });
  });
}
