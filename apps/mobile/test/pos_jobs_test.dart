// A repair job in the cashier's cart: the service with the options picked for it, its fitted
// parts, and the work order such a cart is charged through.
import 'package:flutter_test/flutter_test.dart';

import 'package:ekalliptus_erp_mobile/features/pos/pos_cart.dart';
import 'package:ekalliptus_erp_mobile/features/pos/pos_catalog.dart';
import 'package:ekalliptus_erp_mobile/features/pos/pos_jobs.dart';
import 'package:ekalliptus_erp_mobile/features/pos/service_pricing.dart';

ModifierOption option(
  String id,
  String name, {
  int? fixed,
  int? percentBp,
  int extraMinutes = 0,
  int difficultyPoints = 0,
  bool isDefault = false,
}) =>
    ModifierOption(
      id: id,
      name: name,
      adjustmentType: fixed != null ? 'fixed' : 'percent',
      amount: fixed ?? 0,
      percentBp: percentBp ?? 0,
      extraMinutes: extraMinutes,
      difficultyPoints: difficultyPoints,
      isDefault: isDefault,
    );

PosProduct service(
        String id, String name, int basePrice, List<ModifierGroup> groups) =>
    PosProduct(
      id: id,
      sku: 'SVC-$id',
      name: name,
      unit: 'jasa',
      price: basePrice,
      stock: 0,
      itemType: 'service',
      baseMinutes: 60,
      difficultyPoints: 2,
      modifierGroups: groups,
    );

PosProduct product(String id, String name, int price, {int stock = 5}) =>
    PosProduct(
      id: id,
      sku: 'SKU-$id',
      name: name,
      unit: 'pcs',
      price: price,
      stock: stock,
    );

final keyboard = service('kb', 'Ganti Keyboard', 100000, [
  ModifierGroup(
    id: 'mount',
    name: 'Tipe Pemasangan Keyboard',
    selection: 'single',
    required: true,
    maxSelect: null,
    options: [
      option('mount.clip', 'Non-Tanam / Klip', fixed: 0, isDefault: true),
      option('mount.screwed', 'Tanam Baut',
          fixed: 100000, extraMinutes: 60, difficultyPoints: 2),
    ],
  ),
  ModifierGroup(
    id: 'extra',
    name: 'Tambahan Keyboard',
    selection: 'multi',
    required: false,
    maxSelect: 1,
    options: [
      option('extra.backlight', 'Backlight / RGB',
          fixed: 50000, extraMinutes: 20)
    ],
  ),
  ModifierGroup(
    id: 'tier',
    name: 'Kelas Perangkat',
    selection: 'single',
    required: true,
    maxSelect: null,
    options: [
      option('tier.standard', 'Laptop Standar', fixed: 0, isDefault: true),
      option('tier.macbook', 'MacBook',
          percentBp: 5000, extraMinutes: 45, difficultyPoints: 2),
    ],
  ),
]);

final battery = service('bat', 'Ganti Baterai', 50000, [
  ModifierGroup(
    id: 'access',
    name: 'Akses Baterai',
    selection: 'single',
    required: true,
    maxSelect: null,
    options: [
      option('access.external', 'Eksternal Lepas-Pasang', fixed: -50000),
      option('access.internal', 'Internal Baut Standar',
          fixed: 0, isDefault: true),
    ],
  ),
]);

const defaults = ['mount.clip', 'tier.standard'];

PosJob job(List<String> ids,
        {List<PosServicePart> parts = const [], String note = ''}) =>
    PosJob(
      serviceId: 'kb',
      optionIds: ids,
      customerSuppliedPart: false,
      technicianNote: note,
      parts: parts,
    );

PosLine plain(PosProduct p, {int qty = 1}) => PosLine(
      key: 'inv-${p.id}',
      inventoryItemId: p.id,
      sku: p.sku,
      name: p.name,
      unit: p.unit,
      price: p.price,
      qty: qty,
      maxStock: p.stock,
      isService: p.isService,
    );

PosLine manual(String name, int price) => PosLine(
      key: 'm-$name',
      inventoryItemId: null,
      sku: null,
      name: name,
      unit: 'pcs',
      price: price,
      qty: 1,
      maxStock: null,
    );

ModifierOption optionOf(PosProduct service, String id) =>
    service.serviceDefinition.modifierGroups
        .expand((g) => g.options)
        .firstWhere((o) => o.id == id);

void main() {
  test('reloading prices keeps the cart and updates its total', () {
    final cart = PosCart()
      ..putLine(plain(product('mouse', 'Mouse', 85000), qty: 2));
    cart.reprice([product('mouse', 'Mouse', 90000)]);
    expect(posTotals(cart.lines).total, 180000);
  });
  group('a repair service in the cart', () {
    test(
        'opens the options sheet, while products and custom-priced services keep theirs',
        () {
      expect(opensServiceSheet(keyboard), isTrue);
      expect(opensServiceSheet(product('p', 'Kertas', 5000)), isFalse);
      const custom = PosProduct(
        id: 'svc',
        sku: 'SVC-1',
        name: 'Jasa Service HP',
        unit: 'jasa',
        price: 80000,
        stock: 0,
        itemType: 'service',
        allowCustomPrice: true,
      );
      expect(opensServiceSheet(custom), isFalse);
      const plainService = PosProduct(
        id: 'svc2',
        sku: 'SVC-2',
        name: 'Jasa Pasang',
        unit: 'jasa',
        price: 80000,
        stock: 0,
        itemType: 'service',
      );
      expect(opensServiceSheet(plainService), isTrue);
    });

    test(
        'is priced from its options plus its parts, and keeps why it cannot be priced',
        () {
      final line = jobLine(
        keyboard,
        job([
          'mount.screwed',
          'extra.backlight',
          'tier.macbook'
        ], parts: [
          PosServicePart(
              inventoryItemId: 'kb-part',
              name: 'Keyboard X441',
              qty: 1,
              unitPrice: 185000)
        ]),
      );
      expect(line.job!.laborPrice, 300000);
      expect(line.price, 485000);
      expect(line.qty, 1);
      expect(line.maxStock, isNull);
      expect(line.job!.summary, 'Tanam Baut, Backlight / RGB, MacBook');
      expect(line.job!.price!.minutes, 60 + 60 + 20 + 45);
      expect(line.job!.error, isNull);

      final broken = jobLine(keyboard, job(['tier.standard']));
      expect(broken.job!.error, 'Pilih Tipe Pemasangan Keyboard.');
      expect(broken.price, 0);
    });

    test('forgets an option the catalog has dropped', () {
      final line = jobLine(keyboard, job([...defaults, 'gone.option']));
      expect(line.job!.optionIds, defaults);
      expect(line.price, 100000);
      expect(line.job!.summary, '');
    });

    test(
        'swaps within a single group, toggles a multi group, and stops at max_select',
        () {
      var ids = chooseOption(
          keyboard.serviceDefinition, defaults, 'mount', 'mount.screwed');
      expect(ids, ['tier.standard', 'mount.screwed']);
      ids = chooseOption(
          keyboard.serviceDefinition, ids, 'extra', 'extra.backlight');
      expect(ids, contains('extra.backlight'));
      ids = chooseOption(
          keyboard.serviceDefinition, ids, 'extra', 'extra.backlight');
      expect(ids, isNot(contains('extra.backlight')));

      final capped = keyboard.serviceDefinition.modifierGroups[1];
      final two = ModifierGroup(
        id: capped.id,
        name: capped.name,
        selection: capped.selection,
        required: capped.required,
        maxSelect: 1,
        options: [
          ...capped.options,
          option('extra.cover', 'Cover', fixed: 25000)
        ],
      );
      expect(
          chooseOption(keyboard.serviceDefinition, ['extra.backlight'], 'extra',
              'extra.cover'),
          ['extra.backlight']);
      expect(
          optionUnavailable(two, ['extra.backlight'], 'extra.cover'), isTrue);
      expect(optionUnavailable(two, ['extra.backlight'], 'extra.backlight'),
          isFalse);
      // A single-choice group swaps, so another option of it is never switched off.
      expect(
          optionUnavailable(keyboard.serviceDefinition.modifierGroups[2],
              defaults, 'tier.macbook'),
          isFalse);
    });

    test('labels each option with what it does to the price', () {
      final def = keyboard.serviceDefinition;
      expect(
          optionBadge(def, optionOf(keyboard, 'mount.screwed')), '+Rp 100.000');
      expect(optionBadge(def, optionOf(keyboard, 'mount.clip')), 'Gratis');
      expect(optionBadge(def, optionOf(keyboard, 'tier.macbook')),
          '+50% · Rp 50.000');
      expect(
          optionBadge(
              battery.serviceDefinition, optionOf(battery, 'access.external')),
          '-Rp 50.000');
    });

    test('formats a duration short for the sheet and long for the receipt', () {
      expect(formatDuration(185, long: false), '3 j 5 m');
      expect(formatDuration(185, long: true), '3 jam 5 menit');
      expect(formatDuration(60, long: false), '1 j');
      expect(formatDuration(45, long: true), '45 menit');
    });
  });

  group('charging a cart with a job in it', () {
    test(
        'goes through a work order, with the jobs and the products sold alongside',
        () {
      final job1 = jobLine(
        keyboard,
        job(['tier.standard', 'mount.screwed'],
            note: '  Tombol A mati  ',
            parts: [
              PosServicePart(
                  inventoryItemId: 'kb-part',
                  name: 'Keyboard X441',
                  qty: 1,
                  unitPrice: 185000)
            ]),
      );
      final cart = [job1, plain(product('mouse', 'Mouse', 85000), qty: 2)];
      expect(isWorkOrderCart(cart), isTrue);
      expect(workOrderBlocker(cart), isNull);
      expect(workOrderItems(cart), {
        'lines': [
          {
            'service_id': 'kb',
            'option_ids': ['tier.standard', 'mount.screwed'],
            'customer_supplied_part': false,
            'technician_note': 'Tombol A mati',
            'parts': [
              {'inventory_item_id': 'kb-part', 'qty': 1}
            ],
          }
        ],
        'parts': [
          {'inventory_item_id': 'mouse', 'qty': 2}
        ],
      });
      expect(
          isWorkOrderCart([plain(product('mouse', 'Mouse', 85000))]), isFalse);
    });

    test('is refused for a line a work order cannot carry', () {
      expect(workOrderBlocker([manual('Ongkir', 10000)]), contains('Ongkir'));
      final pricedUp = PosLine(
        key: 'x',
        inventoryItemId: 'mouse',
        sku: null,
        name: 'Mouse',
        unit: 'pcs',
        price: 90000,
        qty: 1,
        maxStock: 5,
        basePrice: 85000,
        customAddon: 5000,
      );
      expect(workOrderBlocker([pricedUp]), contains('Mouse'));
      final serviceWithoutOptions = PosLine(
        key: 's',
        inventoryItemId: 'svc',
        sku: null,
        name: 'Jasa Pasang',
        unit: 'jasa',
        price: 80000,
        qty: 1,
        maxStock: null,
        isService: true,
      );
      expect(
          workOrderBlocker([serviceWithoutOptions]), contains('Jasa Pasang'));
      expect(
          workOrderBlocker([
            jobLine(keyboard, job(['tier.standard']))
          ]),
          contains('Pilih Tipe Pemasangan Keyboard.'));
      expect(
          workOrderBlocker(List.generate(
              21, (i) => jobLine(keyboard, job(defaults), key: 'k$i'))),
          contains('20'));
    });

    test('is priced again from a catalog that changed', () {
      final bumped =
          service('kb', 'Ganti Keyboard', 120000, keyboard.modifierGroups);
      final cart = [
        jobLine(
            keyboard,
            job(defaults, parts: [
              PosServicePart(
                  inventoryItemId: 'part', name: 'Part', qty: 1, unitPrice: 100)
            ])),
        plain(product('mouse', 'Mouse', 85000)),
        manual('Ongkir', 10000),
      ];
      final fresh = repriceCart(cart, [
        bumped,
        product('mouse', 'Mouse', 90000),
        product('part', 'Part', 190)
      ]);
      expect(fresh[0].job!.laborPrice, 120000);
      expect(fresh[0].price, 120000 + 190);
      expect(fresh[0].job!.parts.single.unitPrice, 190);
      expect(fresh[1].price, 90000);
      expect(fresh[2].price, 10000);

      final gone = repriceCart(cart, [product('mouse', 'Mouse', 90000)]);
      expect(gone[0].job!.error, contains('tidak lagi tersedia'));
      expect(gone[0].price, 0);
    });
  });

  group('a work order that comes back for billing', () {
    // The tier option recorded on the order has since been deleted, so that group is now empty.
    final order = {
      'id': 'wo1',
      'status': 'pending_diagnosis',
      'items': [
        {
          'id': 'i1',
          'line_kind': 'service_labor',
          'inventory_item_id': 'kb',
          'labor_item_id': null,
          'item_name': 'Ganti Keyboard',
          'customer_supplied_part': false,
          'technician_note': 'Cek konektor',
          'modifiers': [
            {
              'modifier_option_id': 'mount.screwed',
              'option_name': 'Tanam Baut',
              'adjustment_type': 'fixed',
              'percent_bp': 0,
              'price_delta': '100000'
            },
            {
              'modifier_option_id': null,
              'option_name': 'Opsi lama',
              'adjustment_type': 'fixed',
              'percent_bp': 0,
              'price_delta': '0'
            },
          ],
        },
        {
          'id': 'i2',
          'line_kind': 'sparepart',
          'inventory_item_id': 'part',
          'labor_item_id': 'i1',
          'item_name': 'Keyboard X441',
          'qty': 1,
          'unit_price': '85000',
          'line_total': '85000',
          'modifiers': []
        },
        {
          'id': 'i3',
          'line_kind': 'sparepart',
          'inventory_item_id': 'mouse',
          'labor_item_id': null,
          'item_name': 'Mouse',
          'qty': 1,
          'unit_price': '85000',
          'line_total': '85000',
          'modifiers': []
        },
      ],
    };

    test('becomes the cart again with the choices that were recorded', () {
      final result = cartFromWorkOrder(order, [
        keyboard,
        product('part', 'Keyboard X441', 185000),
        product('mouse', 'Mouse', 85000)
      ]);
      expect(result.error, isNull);
      expect(result.cart, hasLength(2));
      expect(result.cart[0].job!.optionIds, ['mount.screwed']);
      expect(result.cart[0].job!.error, 'Pilih Kelas Perangkat.');
      expect(result.cart[0].job!.technicianNote, 'Cek konektor');
      expect(result.cart[0].job!.parts.single.unitPrice, 185000);
      expect(result.cart[1].inventoryItemId, 'mouse');
      expect(result.cart[1].qty, 1);
      expect(result.cart[1].price, 85000);
    });

    test('says which product left the catalog instead of billing a wrong price',
        () {
      expect(cartFromWorkOrder(order, [product('mouse', 'Mouse', 85000)]).error,
          contains('Ganti Keyboard'));
      expect(
          cartFromWorkOrder(
                  order, [keyboard, product('part', 'Keyboard X441', 185000)])
              .error,
          contains('Mouse'));
    });
  });

  group('the intake form and the receipt', () {
    const form = PosIntake(
        customerName: ' Budi ',
        phone: '',
        deviceLabel: 'Asus X441',
        serial: ' ',
        complaint: 'Mati',
        receivedWith: '');
    test(
        'is checked with the API limits and sent with empty optional fields as null',
        () {
      expect(intakeError(form), isNull);
      expect(intakePayload(form), {
        'customer_name': 'Budi',
        'customer_phone': null,
        'device_label': 'Asus X441',
        'device_serial': null,
        'complaint': 'Mati',
        'received_with': null,
      });
      expect(intakeError(form.copyWith(customerName: 'B')),
          contains('Nama pelanggan'));
      expect(
          intakeError(form.copyWith(deviceLabel: ' ')), contains('Perangkat'));
      expect(intakeError(form.copyWith(complaint: 'ok')), contains('Keluhan'));
      expect(intakeError(form.copyWith(phone: '0' * 33)), contains('telepon'));
      expect(intakeError(form.copyWith(serial: 'x' * 81)), contains('seri'));
      expect(intakeError(form.copyWith(receivedWith: 'x' * 301)),
          contains('Kelengkapan'));
    });

    test('prints only the options that changed the price, from the base', () {
      final lines = receiptModifierLines({
        'unit_price': '300000',
        'modifiers': [
          {
            'option_name': 'Tanam Baut',
            'adjustment_type': 'fixed',
            'percent_bp': 0,
            'price_delta': '100000'
          },
          {
            'option_name': 'Reguler',
            'adjustment_type': 'fixed',
            'percent_bp': 0,
            'price_delta': '0'
          },
          {
            'option_name': 'MacBook',
            'adjustment_type': 'percent',
            'percent_bp': 5000,
            'price_delta': '50000'
          },
        ],
      });
      expect(lines.map((l) => [l.$1, l.$2]), [
        // 300.000 less the 150.000 the options added.
        ['Jasa dasar', 150000],
        ['Tanam Baut', 100000],
        ['MacBook (+50% jasa dasar)', 50000],
      ]);
      expect(receiptModifierLines({'unit_price': '50000'}), isEmpty);
      expect(
          receiptModifierLines({
            'unit_price': '50000',
            'modifiers': [
              {
                'option_name': 'Reguler',
                'adjustment_type': 'fixed',
                'percent_bp': 0,
                'price_delta': '0'
              }
            ]
          }),
          isEmpty);
    });

    test('recognises the 409 that says the price changed, and nothing else',
        () {
      expect(
          priceConflict({
            'error': 'x',
            'expected_total': 285000,
            'actual_total': '300000'
          }),
          (285000, 300000));
      expect(
          priceConflict({'error': 'Status order tidak mengizinkan'}), isNull);
      expect(priceConflict(null), isNull);
      expect(priceConflict('409'), isNull);
    });

    test('keeps one request id per submission until it succeeds or changes',
        () {
      var n = 0;
      final keeper = RequestIdKeeper(() => 'id-${++n}');
      expect(keeper.idFor('a'), 'id-1');
      expect(keeper.idFor('a'), 'id-1');
      expect(keeper.idFor('b'), 'id-2');
      keeper.reset();
      expect(keeper.idFor('b'), 'id-3');
    });
  });
}
