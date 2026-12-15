import 'package:ekalliptus_erp_mobile/features/pos/pos_catalog.dart';
import 'package:ekalliptus_erp_mobile/features/pos/service_pricing.dart';
import 'package:flutter_test/flutter_test.dart';

/// A catalog whose accounts are exactly the ones given, in that order.
PosCatalog _catalog(List<Map<String, dynamic>> accounts) =>
    PosCatalog.fromJson({'accounts': accounts}, null);

const _cash = {'id': 'cash-1', 'name': 'Kas Tunai', 'type': 'cash'};
const _qris = {'id': 'qris-1', 'name': 'QRIS Toko', 'type': 'qris'};
const _bank = {'id': 'bank-1', 'name': 'BCA Toko', 'type': 'bank'};
const _wallet = {'id': 'wallet-1', 'name': 'OVO', 'type': 'ewallet'};

void main() {
  group('PosCatalog.fromJson', () {
    test('leaves out accounts that are switched off', () {
      final catalog = PosCatalog.fromJson({
        'accounts': [
          _cash,
          {
            'id': 'old-1',
            'name': 'Rekening Lama',
            'type': 'bank',
            'is_active': false
          },
        ],
      }, null);
      expect(catalog.accounts.map((a) => a['id']), ['cash-1']);
    });

    test(
        'reads the stock of the chosen warehouse, and of all of them when none is chosen',
        () {
      final json = {
        'default_warehouse_id': 'wh-1',
        'warehouses': [
          {'id': 'wh-1', 'name': 'Utama'},
          {'id': 'wh-2', 'name': 'Cabang'},
        ],
        'products': [
          {
            'id': 'p1',
            'sku': 'SKU-1',
            'name': 'Kertas',
            'unit': 'rim',
            'sell_price': '52500',
            'total_stock': 17,
            'stocks_by_warehouse': {'wh-1': 14, 'wh-2': 3},
          },
        ],
      };
      expect(PosCatalog.fromJson(json, null).products.single.stock, 14);
      expect(PosCatalog.fromJson(json, 'wh-2').products.single.stock, 3);
    });

    test('keeps the warehouses and the one sold from by default', () {
      final catalog = PosCatalog.fromJson({
        'default_warehouse_id': 'wh-2',
        'warehouses': [
          {'id': 'wh-1', 'name': 'Utama'},
          {'id': 'wh-2', 'name': 'Cabang'},
        ],
      }, null);
      expect(catalog.warehouses.map((w) => w['id']), ['wh-1', 'wh-2']);
      expect(catalog.warehouses.singleWhere((w) => w['id'] == 'wh-2')['name'],
          'Cabang');
      expect(catalog.defaultWarehouseId, 'wh-2');
    });

    test(
        'reads a repair service with its options, money arriving as text, and products without any',
        () {
      final catalog = PosCatalog.fromJson({
        'percent_basis': 'base',
        'products': [
          {
            'id': 'svc-kb',
            'sku': 'SVC-GANTI-KEYBOARD',
            'name': 'Ganti Keyboard',
            'unit': 'jasa',
            'item_type': 'service',
            'sell_price': '100000',
            'allow_custom_price': false,
            'base_minutes': 60,
            'difficulty_points': 2,
            'diagnosis_required': true,
            'service_category': {'code': 'hardware', 'name': 'Perbaikan Hardware'},
            'modifier_groups': [
              {
                'id': 'g-mount',
                'code': 'keyboard_mount',
                'name': 'Tipe Pemasangan Keyboard',
                'scope': 'service',
                'selection': 'single',
                'required': true,
                'max_select': null,
                'options': [
                  {
                    'id': 'o-clip',
                    'code': 'clip',
                    'name': 'Non-Tanam / Klip',
                    'adjustment_type': 'fixed',
                    'amount': '0',
                    'percent_bp': 0,
                    'extra_minutes': 0,
                    'difficulty_points': 0,
                    'is_default': true
                  },
                  {
                    'id': 'o-screwed',
                    'code': 'screwed',
                    'name': 'Tanam Baut / Bongkar Mainboard',
                    'adjustment_type': 'fixed',
                    'amount': '100000',
                    'percent_bp': 0,
                    'extra_minutes': 60,
                    'difficulty_points': 2,
                    'is_default': false
                  },
                ],
              },
              {
                'id': 'g-extra',
                'code': 'keyboard_extra',
                'name': 'Tambahan Keyboard',
                'selection': 'multi',
                'required': false,
                'max_select': 1,
                'options': [
                  {
                    'id': 'o-mac',
                    'name': 'MacBook',
                    'adjustment_type': 'percent',
                    'amount': '0',
                    'percent_bp': 5000,
                    'extra_minutes': 45,
                    'difficulty_points': 2,
                    'is_default': false
                  },
                ],
              },
            ],
          },
          {
            'id': 'p1',
            'sku': 'SKU-1',
            'name': 'Kertas',
            'unit': 'rim',
            'sell_price': '52500',
            'total_stock': 3,
            'base_minutes': 0,
            'difficulty_points': 0,
            'diagnosis_required': false,
            'service_category': null,
            'modifier_groups': [],
          },
        ],
      }, null);
      expect(catalog.percentBasis, 'base');
      final service = catalog.products.first;
      expect(service.isRepairService, isTrue);
      expect(service.baseMinutes, 60);
      expect(service.difficultyPoints, 2);
      expect(service.diagnosisRequired, isTrue);
      expect(service.serviceCategoryCode, 'hardware');
      expect(service.serviceCategoryName, 'Perbaikan Hardware');
      expect(service.modifierGroups.map((g) => g.name),
          ['Tipe Pemasangan Keyboard', 'Tambahan Keyboard']);
      final mount = service.modifierGroups.first;
      expect(mount.required, isTrue);
      expect(mount.maxSelect, isNull);
      expect(mount.options.last.amount, 100000);
      expect(mount.options.last.extraMinutes, 60);
      expect(service.modifierGroups.last.maxSelect, 1);
      expect(service.modifierGroups.last.options.single.percentBp, 5000);

      final definition = service.serviceDefinition;
      expect(definition.basePrice, 100000);
      final price = priceService(definition, ['o-screwed', 'o-mac']).price!;
      expect(price.unitPrice, 250000);
      expect(price.minutes, 165);

      final product = catalog.products.last;
      expect(product.isRepairService, isFalse);
      expect(product.modifierGroups, isEmpty);
      expect(product.serviceCategoryCode, isNull);
    });

    test(
        'an older catalog without the new fields still reads, and a custom-price service keeps its sheet',
        () {
      final catalog = PosCatalog.fromJson({
        'products': [
          {
            'id': 'svc-1',
            'name': 'Jasa Service HP',
            'item_type': 'service',
            'sell_price': '80000',
            'allow_custom_price': true,
          },
        ],
      }, null);
      expect(catalog.percentBasis, 'base');
      final service = catalog.products.single;
      expect(service.modifierGroups, isEmpty);
      expect(service.isRepairService, isFalse,
          reason: 'a work order line cannot carry a custom price');
    });

    test('falls back to the first warehouse when the server names no default',
        () {
      final firstOnly = PosCatalog.fromJson({
        'warehouses': [
          {'id': 'wh-1', 'name': 'Utama'},
        ],
      }, null);
      expect(firstOnly.defaultWarehouseId, 'wh-1');
      expect(firstOnly.warehouseId, 'wh-1');

      final empty = PosCatalog.fromJson({}, null);
      expect(empty.warehouses, isEmpty);
      expect(empty.defaultWarehouseId, isNull);
    });
  });

  group('PosCatalog.accountIdFor', () {
    test('books each payment method into an account of a matching type', () {
      final catalog = _catalog([_qris, _cash, _bank, _wallet]);
      expect(catalog.accountIdFor('cash'), 'cash-1');
      expect(catalog.accountIdFor('qris'), 'qris-1');
      expect(catalog.accountIdFor('transfer'), 'bank-1');
      expect(catalog.accountIdFor('ewallet'), 'wallet-1');
    });

    test('prefers the account made for the method over the bank', () {
      expect(_catalog([_cash, _bank, _qris]).accountIdFor('qris'), 'qris-1');
      expect(_catalog([_cash, _bank, _wallet]).accountIdFor('ewallet'),
          'wallet-1');
    });

    test('settles into the bank when there is no dedicated account', () {
      final catalog = _catalog([_cash, _bank]);
      expect(catalog.accountIdFor('qris'), 'bank-1');
      expect(catalog.accountIdFor('ewallet'), 'bank-1');
    });

    test(
        'gives no account rather than one of the wrong kind, so the sale stops',
        () {
      // Before: the first account was used as a fallback, so a QRIS sale could be booked as cash.
      expect(_catalog([_bank, _qris, _wallet]).accountIdFor('cash'), isNull);
      expect(_catalog([_cash, _wallet]).accountIdFor('qris'), isNull);
      expect(
          _catalog([_cash, _qris, _wallet]).accountIdFor('transfer'), isNull);
      expect(_catalog([_cash, _qris]).accountIdFor('ewallet'), isNull);
      expect(_catalog([_cash]).accountIdFor('transfer'), isNull);
      expect(_catalog([]).accountIdFor('cash'), isNull);
      expect(
          _catalog([
            {'id': 'x', 'name': 'Tanpa tipe'}
          ]).accountIdFor('cash'),
          isNull);
    });
  });
}
