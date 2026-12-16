// The same cases as packages/contracts/src/service-pricing.test.ts, so the web, Android and Rust
// prices of a repair job stay alike. Add a case there and here together.
import 'dart:convert';
import 'dart:io';

import 'package:ekalliptus_erp_mobile/features/pos/service_pricing.dart';
import 'package:flutter_test/flutter_test.dart';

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

final tier = ModifierGroup(
  id: 'device_tier',
  name: 'Kelas Perangkat',
  selection: 'single',
  required: true,
  maxSelect: null,
  options: [
    option('standard', 'Laptop Standar', fixed: 0, isDefault: true),
    option('ultrabook', 'Ultrabook / Tipis',
        percentBp: 2000, extraMinutes: 30, difficultyPoints: 1),
    option('macbook', 'MacBook',
        percentBp: 5000, extraMinutes: 45, difficultyPoints: 2),
  ],
);

final keyboard = ServiceDefinition(
  id: 'svc-keyboard',
  name: 'Ganti Keyboard',
  basePrice: 100000,
  baseMinutes: 60,
  difficultyPoints: 2,
  modifierGroups: [
    ModifierGroup(
      id: 'keyboard_mount',
      name: 'Tipe Pemasangan Keyboard',
      selection: 'single',
      required: true,
      maxSelect: null,
      options: [
        option('clip', 'Non-Tanam / Klip', fixed: 0, isDefault: true),
        option('screwed', 'Tanam Baut',
            fixed: 100000, extraMinutes: 60, difficultyPoints: 2),
        option('riveted', 'Tanam Rivet',
            fixed: 175000, extraMinutes: 120, difficultyPoints: 3),
      ],
    ),
    ModifierGroup(
      id: 'keyboard_extra',
      name: 'Tambahan Keyboard',
      selection: 'multi',
      required: false,
      maxSelect: 1,
      options: [
        option('backlight', 'Backlight / RGB',
            fixed: 50000, extraMinutes: 20, difficultyPoints: 1),
        option('cleaning', 'Pembersihan Dudukan',
            fixed: 25000, extraMinutes: 15),
      ],
    ),
    tier,
  ],
);

final battery = ServiceDefinition(
  id: 'svc-battery',
  name: 'Ganti Baterai',
  basePrice: 50000,
  baseMinutes: 30,
  difficultyPoints: 1,
  modifierGroups: [
    ModifierGroup(
      id: 'battery_access',
      name: 'Akses Baterai',
      selection: 'single',
      required: true,
      maxSelect: null,
      options: [
        option('external', 'Eksternal Lepas-Pasang', fixed: -50000),
        option('internal', 'Internal Baut Standar', fixed: 0, isDefault: true),
        option('glued', 'Internal Lem / Ultrabook',
            fixed: 75000, extraMinutes: 45, difficultyPoints: 2),
      ],
    ),
    tier,
  ],
);

ServicePrice priced(ServiceDefinition service, List<String> ids,
    {String basis = 'base'}) {
  final result = priceService(service, ids, basis: basis);
  expect(result.ok, isTrue, reason: result.error);
  return result.price!;
}

void main() {
  group('service price', () {
    test('charges the base price when only the no-extra defaults are chosen',
        () {
      final price = priced(keyboard, defaultOptionIds(keyboard));
      expect(price.unitPrice, 100000);
      expect(price.fixedTotal, 0);
      expect(price.percentTotal, 0);
      expect(price.minutes, 60);
      expect(price.difficultyPoints, 2);
      expect(price.modifiers.map((m) => m.optionName),
          ['Non-Tanam / Klip', 'Laptop Standar']);
    });

    test(
        'adds fixed amounts and a percentage of the base price, never of the other extras',
        () {
      // Chosen in a different order than the screen shows them: the receipt still follows the screen.
      final price = priced(keyboard, ['macbook', 'screwed', 'backlight']);
      expect(price.fixedTotal, 150000);
      expect(price.percentTotal, 50000);
      expect(price.unitPrice, 300000);
      expect(price.minutes, 60 + 60 + 20 + 45);
      expect(price.difficultyPoints, 2 + 2 + 1 + 2);
      expect(price.modifiers.map((m) => [m.optionId, m.priceDelta]), [
        ['screwed', 100000],
        ['backlight', 50000],
        ['macbook', 50000],
      ]);
    });

    test(
        'can take the percentage of the base plus fixed extras, when a shop prefers that',
        () {
      final price = priced(keyboard, ['macbook', 'screwed', 'backlight'],
          basis: 'base_and_fixed');
      expect(price.percentTotal, 125000);
      expect(price.unitPrice, 375000);
    });

    test(
        'lets a negative option make the labor free, but never charges below zero',
        () {
      final free = priced(battery, ['external', 'standard']);
      expect(free.fixedTotal, -50000);
      expect(free.unitPrice, 0);

      expect(priced(battery, ['external', 'ultrabook']).unitPrice, 10000);

      final cheap = battery.copyWith(basePrice: 30000);
      expect(priced(cheap, ['external', 'standard']).unitPrice, 0);

      // The percentage of a job that the discount already made free is nothing, not a refund.
      final negativeBasis =
          priced(cheap, ['external', 'macbook'], basis: 'base_and_fixed');
      expect(negativeBasis.percentTotal, 0);
      expect(negativeBasis.unitPrice, 0);
    });

    test('rounds each percentage to the nearest rupiah, half up', () {
      int percentOf(int base, int bp) => priced(
            ServiceDefinition(
              id: 'svc',
              name: 'Jasa',
              basePrice: base,
              baseMinutes: 0,
              difficultyPoints: 0,
              modifierGroups: [
                ModifierGroup(
                  id: 'g',
                  name: 'Grup',
                  selection: 'single',
                  required: true,
                  maxSelect: null,
                  options: [option('p', 'Persen', percentBp: bp)],
                ),
              ],
            ),
            ['p'],
          ).percentTotal;
      expect(percentOf(75000, 3000), 22500);
      expect(percentOf(50001, 2500), 12500);
      expect(percentOf(25001, 5000), 12501);
      expect(percentOf(100000, 3333), 33330);
    });

    test('refuses a selection the cashier could not have made', () {
      String refused(List<String> ids) {
        final result = priceService(keyboard, ids);
        expect(result.ok, isFalse);
        return result.error ?? '';
      }

      expect(refused(['clip', 'screwed', 'standard']),
          'Pilih satu saja untuk Tipe Pemasangan Keyboard.');
      expect(refused(['standard']), 'Pilih Tipe Pemasangan Keyboard.');
      expect(refused(['clip', 'standard', 'not-an-option']),
          'Opsi tidak dikenal untuk layanan ini.');
      expect(refused(['clip', 'standard', 'clip']),
          'Opsi dipilih lebih dari sekali.');
      expect(refused(['clip', 'standard', 'backlight', 'cleaning']),
          'Maksimal 1 pilihan untuk Tambahan Keyboard.');
      // An option of another service is unknown here even if it exists elsewhere.
      expect(refused(['clip', 'standard', 'glued']),
          'Opsi tidak dikenal untuk layanan ini.');
    });

    test('gives the estimate range of a job still waiting for diagnosis', () {
      expect(servicePriceRange(keyboard),
          (min: 100000, max: 100000 + 175000 + 50000 + 50000));
      expect(servicePriceRange(battery), (min: 0, max: 50000 + 75000 + 25000));
    });
  });

  group('laptop service catalog seed', () {
    // flutter test runs from apps/mobile.
    final seed = jsonDecode(
        File('../../packages/db/seeds/laptop-service-catalog.json')
            .readAsStringSync()) as Map<String, dynamic>;
    final services = (seed['services'] as List).cast<Map<String, dynamic>>();
    final seedGroups =
        (seed['modifier_groups'] as List).cast<Map<String, dynamic>>();
    final groups = {for (final g in seedGroups) g['code'] as String: g};
    final basis = seed['percent_basis'] as String;

    ServiceDefinition definition(Map<String, dynamic> service) =>
        ServiceDefinition(
          id: service['sku'] as String,
          name: service['name'] as String,
          basePrice: service['base_price'] as int,
          baseMinutes: service['base_minutes'] as int,
          difficultyPoints: service['difficulty_points'] as int,
          modifierGroups: [
            for (final code
                in (service['modifier_groups'] as List).cast<String>())
              ModifierGroup.fromJson({
                ...groups[code]!,
                'id': code,
                'options': [
                  for (final o in (groups[code]!['options'] as List)
                      .cast<Map<String, dynamic>>())
                    {...o, 'id': '$code.${o['code']}'},
                ],
              }),
          ],
        );

    test('lists the 18 services the shop offers, each once', () {
      expect(services, hasLength(18));
      expect(services.map((s) => s['sku']).toSet(), hasLength(18));
      expect(services.map((s) => s['name']).toSet(), hasLength(18));
    });

    test(
        'only refers to categories and modifier groups that exist, each listed once',
        () {
      final categories = (seed['categories'] as List)
          .map((c) => (c as Map)['code'] as String)
          .toSet();
      expect(categories, hasLength((seed['categories'] as List).length));
      expect(groups, hasLength(seedGroups.length));
      for (final service in services) {
        expect(categories, contains(service['category']),
            reason: '${service['sku']}: kategori ${service['category']}');
        final codes = (service['modifier_groups'] as List).cast<String>();
        expect(codes.toSet(), hasLength(codes.length), reason: service['sku']);
        for (final code in codes) {
          expect(groups, contains(code),
              reason: '${service['sku']}: grup $code');
        }
      }
      for (final group in seedGroups) {
        final options = (group['options'] as List).cast<Map>();
        expect(options.map((o) => o['code']).toSet(), hasLength(options.length),
            reason: group['code']);
      }
    });

    test(
        'gives each required single choice exactly one default, so a job is added in one tap',
        () {
      for (final group in seedGroups) {
        final defaults = (group['options'] as List)
            .where((o) => (o as Map)['is_default'] == true)
            .length;
        final single = group['selection'] == 'single';
        expect(defaults, single && group['required'] == true ? 1 : 0,
            reason: group['code']);
        if (single) expect(group['max_select'], isNull, reason: group['code']);
      }
    });

    test(
        'keeps money in whole thousands of rupiah and percentages in basis points',
        () {
      for (final service in services) {
        final base = service['base_price'];
        expect(base is int && base > 0 && base % 1000 == 0, isTrue,
            reason: service['sku']);
        final minutes = service['base_minutes'];
        expect(minutes is int && minutes > 0, isTrue, reason: service['sku']);
      }
      for (final group in seedGroups) {
        for (final o in (group['options'] as List).cast<Map>()) {
          final where = '${group['code']}.${o['code']}';
          if (o['adjustment_type'] == 'fixed') {
            expect((o['amount'] as int) % 1000 == 0 && o['percent_bp'] == 0,
                isTrue,
                reason: where);
          } else {
            expect(
                o['amount'] == 0 &&
                    o['percent_bp'] is int &&
                    (o['percent_bp'] as int) > 0,
                isTrue,
                reason: where);
          }
          expect(o['extra_minutes'] is int && (o['extra_minutes'] as int) >= 0,
              isTrue,
              reason: where);
          expect(
              o['difficulty_points'] is int &&
                  (o['difficulty_points'] as int) >= 0,
              isTrue,
              reason: where);
        }
      }
    });

    test(
        'prices every service at its base with the defaults, and every combination within reason',
        () {
      for (final service in services) {
        final def = definition(service);
        final result = priceService(def, defaultOptionIds(def), basis: basis);
        expect(result.ok, isTrue, reason: '${service['sku']}: ${result.error}');
        expect(result.price!.unitPrice, service['base_price'],
            reason: service['sku']);

        final range = servicePriceRange(def, basis: basis);
        expect(range.min >= 0 && range.min <= def.basePrice, isTrue,
            reason: '${service['sku']}: min ${range.min}');
        expect(range.max >= def.basePrice && range.max <= 2000000, isTrue,
            reason: '${service['sku']}: max ${range.max}');
      }
    });

    // Not in the TypeScript test: the table of docs/service-pricing.md section 3, so a change to
    // the engine or the seed that moves a quoted estimate shows up here.
    test('quotes the estimate ranges listed in the design document', () {
      const expected = {
        'SVC-MATI-TOTAL': (min: 199000, max: 1048500),
        'SVC-GANTI-LAYAR': (min: 100000, max: 550000),
        'SVC-GANTI-KEYBOARD': (min: 100000, max: 575000),
        'SVC-PORT-CHARGER': (min: 100000, max: 450000),
        'SVC-GANTI-BATERAI': (min: 50000, max: 350000),
        'SVC-UPGRADE-SSD': (min: 50000, max: 550000),
        'SVC-UPGRADE-RAM': (min: 50000, max: 325000),
        'SVC-REPAIR-ENGSEL': (min: 100000, max: 550000),
        'SVC-SPEAKER-SEMBER': (min: 100000, max: 450000),
        'SVC-INSTAL-WINDOWS': (min: 50000, max: 385000),
        'SVC-INSTAL-SOFTWARE': (min: 25000, max: 275000),
        'SVC-AKTIVASI': (min: 25000, max: 250000),
        'SVC-BLUESCREEN': (min: 75000, max: 375000),
        'SVC-BLACKSCREEN': (min: 100000, max: 450000),
        'SVC-NO-DISPLAY': (min: 150000, max: 875000),
        'SVC-LAYAR-BLANK': (min: 150000, max: 575000),
        'SVC-KEYBOARD-ERROR': (min: 50000, max: 375000),
        'SVC-WIFI-ERROR': (min: 25000, max: 287500),
      };
      expect(services.map((s) => s['sku']).toSet(), expected.keys.toSet());
      for (final service in services) {
        expect(servicePriceRange(definition(service), basis: basis),
            expected[service['sku']],
            reason: service['sku']);
      }
    });
  });
}
