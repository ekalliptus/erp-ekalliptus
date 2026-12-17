import 'dart:async';

import 'package:ekalliptus_erp_mobile/features/pos/pos_cart_panel.dart';
import 'package:ekalliptus_erp_mobile/features/pos/pos_payment_sheet.dart';
import 'package:flutter/services.dart';
import 'package:ekalliptus_erp_mobile/core/auth/auth_service.dart';
import 'package:ekalliptus_erp_mobile/core/network/api_client.dart';
import 'package:ekalliptus_erp_mobile/core/providers/app_providers.dart';
import 'package:ekalliptus_erp_mobile/core/theme/eucalyptus_theme.dart';
import 'package:ekalliptus_erp_mobile/features/pos/pos_register_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

/// A stand-in for the ERP API that records the sales the cashier sends.
class _PosApiClient extends ApiClient {
  _PosApiClient({List<Map<String, dynamic>>? extraProducts})
      : _products = [
          {
            'id': 'p1',
            'sku': 'SKU-001',
            'barcode': '8991',
            'name': 'Kertas HVS A4',
            'unit': 'rim',
            'sell_price': '52500',
            'total_stock': 14,
            'stocks_by_warehouse': {'wh-1': 14}
          },
          {
            'id': 'p2',
            'sku': 'SKU-002',
            'barcode': null,
            'name': 'Pulpen Pilot',
            'unit': 'pcs',
            'sell_price': '12000',
            'total_stock': 48,
            'stocks_by_warehouse': {'wh-1': 48}
          },
          {
            'id': 'p3',
            'sku': 'SKU-003',
            'barcode': null,
            'name': 'Flashdisk 32GB',
            'unit': 'buah',
            'sell_price': '99000',
            'total_stock': 0,
            'stocks_by_warehouse': {'wh-1': 0}
          },
          ...?extraProducts,
        ],
        super(auth: AuthService());

  final List<Map<String, dynamic>> _products;
  final sales = <Map<String, dynamic>>[];
  final createdCatalogItems = <Map<String, dynamic>>[];
  final updatedCatalogItems = <Map<String, dynamic>>[];
  final deletedCatalogItemIds = <String>[];
  int _extraSeq = 0;
  Completer<Map<String, dynamic>>? pending;
  static const response = {
    'sale': {'id': 'sale-1', 'sale_number': 'POS-001', 'total_amount': '12000'},
    'txid': 'tx-1',
    'low_stock_alerts': []
  };

  @override
  Future<Map<String, dynamic>> fetchPosCatalog() async => {
        'warehouses': [
          {'id': 'wh-1', 'name': 'Gudang Utama', 'is_default': true},
        ],
        'default_warehouse_id': 'wh-1',
        'accounts': [
          {
            'id': 'cash-1',
            'name': 'Kas Kecil',
            'type': 'cash',
            'balance': '250000',
            'is_active': true
          },
          {
            'id': 'bank-1',
            'name': 'BCA Toko',
            'type': 'bank',
            'balance': '5400000',
            'is_active': true
          },
        ],
        'products': _products.map((e) => Map<String, dynamic>.from(e)).toList(),
      };

  @override
  Future<Map<String, dynamic>> openQrisPayment(int amount) async => {
    'id': 'qp-1', 'qris': 'test', 'amount': amount, 'gross_amount': amount,
    'auto_match': false, 'status': 'pending',
  };

  @override
  Future<Map<String, dynamic>> cancelQrisPayment(String id) async => {};

  @override
  Future<Map<String, dynamic>> createPosSale(Map<String, dynamic> body) async {
    sales.add(body);
    return pending == null ? response : await pending!.future;
  }

  @override
  Future<Map<String, dynamic>> createPosCatalogItem(Map<String, dynamic> body) async {
    createdCatalogItems.add(body);
    _extraSeq += 1;
    final isService = body['item_type'] == 'service';
    final item = <String, dynamic>{
      'id': 'extra-$_extraSeq',
      'sku': body['sku'] ?? (isService ? 'SVC-000$_extraSeq' : 'PRD-000$_extraSeq'),
      'barcode': body['barcode'],
      'name': body['name'],
      'unit': body['unit'] ?? (isService ? 'jasa' : 'pcs'),
      'cost_price': '${body['cost_price'] ?? 0}',
      'sell_price': '${body['sell_price']}',
      'min_stock': isService ? 0 : (body['min_stock'] ?? 0),
      'item_type': isService ? 'service' : 'product',
      'allow_custom_price': body['allow_custom_price'] ?? isService,
      'stocks_by_warehouse': isService ? <String, int>{} : {'wh-1': (body['initial_stock'] ?? 0) as int},
      'total_stock': isService ? 0 : (body['initial_stock'] ?? 0),
    };
    _products.insert(0, item);
    return {'item': item, 'stocks_by_warehouse': item['stocks_by_warehouse'], 'total_stock': item['total_stock']};
  }

  @override
  Future<Map<String, dynamic>> updatePosCatalogItem(String id, Map<String, dynamic> body) async {
    updatedCatalogItems.add({'id': id, ...body});
    final idx = _products.indexWhere((e) => e['id'] == id);
    if (idx >= 0) {
      final cur = Map<String, dynamic>.from(_products[idx]);
      if (body.containsKey('name')) cur['name'] = body['name'];
      if (body.containsKey('sell_price')) cur['sell_price'] = '${body['sell_price']}';
      if (body.containsKey('allow_custom_price')) cur['allow_custom_price'] = body['allow_custom_price'];
      if (body.containsKey('unit')) cur['unit'] = body['unit'];
      _products[idx] = cur;
      return {'item': cur, 'stocks_by_warehouse': cur['stocks_by_warehouse'], 'total_stock': cur['total_stock']};
    }
    return {'item': <String, dynamic>{}};
  }

  @override
  Future<Map<String, dynamic>> deletePosCatalogItem(String id) async {
    deletedCatalogItemIds.add(id);
    _products.removeWhere((e) => e['id'] == id);
    return {'deleted': true, 'mode': 'hard', 'id': id};
  }
}

Future<void> _pumpRegister(
  WidgetTester tester,
  _PosApiClient client, {
  bool canCreate = true,
  bool canManageCatalog = false,
  VoidCallback? onCatalogChanged,
}) async {
  await tester.pumpWidget(
    ProviderScope(
      overrides: [apiClientProvider.overrideWithValue(client)],
      child: MaterialApp(
        theme: AppTheme.build(Brightness.light),
        home: Scaffold(
          body: PosRegisterScreen(
            canCreate: canCreate,
            canManageCatalog: canManageCatalog,
            onCatalogChanged: onCatalogChanged,
          ),
        ),
      ),
    ),
  );
  // The catalog loads asynchronously; a few frames are enough and the screen has no timers to settle.
  for (var i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

/// Taps the number keys of the on-screen keypad, as the cashier would.
Future<void> _typeOnKeypad(WidgetTester tester, String digits) async {
  for (final digit in digits.split('')) {
    final key = find.widgetWithText(OutlinedButton, digit);
    await tester.ensureVisible(key);
    await tester.pump(const Duration(milliseconds: 60));
    await tester.tap(key);
    await tester.pump(const Duration(milliseconds: 60));
  }
}

final _confirmButton = find.descendant(
    of: find.byType(PosPaymentSheet), matching: find.byType(FilledButton));

/// A small phone: 360 by 640, with a status bar above and gesture navigation below.
void _useSmallPhone(WidgetTester tester) {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = const Size(360, 640);
  tester.view.padding = const FakeViewPadding(top: 32, bottom: 24);
  tester.view.viewPadding = const FakeViewPadding(top: 32, bottom: 24);
  addTearDown(tester.view.reset);
}

Future<void> _openSheet(WidgetTester tester, _PosApiClient api,
    {String? account = 'cash-1',
    ValueChanged<Map<String, dynamic>?>? onResult,
    Brightness brightness = Brightness.light}) async {
  final cart = PosCart()
    ..addManualItem(name: 'Cetak A4', price: 12000, qty: 1, unit: 'rim');
  await tester.pumpWidget(ProviderScope(
      overrides: [apiClientProvider.overrideWithValue(api)],
      child: MaterialApp(
        theme: AppTheme.build(brightness),
        home: Scaffold(
            body: Builder(
                builder: (context) => TextButton(
                      onPressed: () async {
                        final result =
                            await showModalBottomSheet<Map<String, dynamic>>(
                          context: context,
                          isScrollControlled: true,
                          isDismissible: false,
                          enableDrag: false,
                          builder: (_) => PosPaymentSheet(
                              lines: cart.lines,
                              method: 'cash',
                              accountId: account,
                              warehouseId: 'wh-1'),
                        );
                        onResult?.call(result);
                      },
                      child: const Text('Bayar'),
                    ))),
      )));
  await tester.tap(find.text('Bayar'));
  await tester.pumpAndSettle();
}

void main() {
  testWidgets(
      'a short screen keeps the confirm button in place while editing cash',
      (tester) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = const Size(360, 480);
    addTearDown(tester.view.reset);
    final api = _PosApiClient();
    await _openSheet(tester, api, brightness: Brightness.dark);
    final footer = tester.getRect(_confirmButton);
    expect(footer.bottom, lessThanOrEqualTo(480));
    expect(tester.widget<FilledButton>(_confirmButton).onPressed, isNull);
    await tester.sendKeyEvent(LogicalKeyboardKey.backspace);
    await tester.pump();
    expect(tester.takeException(), isNull);
    final zero = find.widgetWithText(OutlinedButton, '0');
    await tester.ensureVisible(zero);
    await tester.tap(zero);
    await tester.pump();
    expect(tester.widget<FilledButton>(_confirmButton).onPressed, isNull);
    final one = find.widgetWithText(OutlinedButton, '1');
    await tester.ensureVisible(one);
    await tester.tap(one);
    await tester.pump();
    expect(tester.widget<FilledButton>(_confirmButton).onPressed, isNull);
    expect(api.sales, isEmpty);
    final exact = find.text('Uang pas');
    await tester.ensureVisible(exact);
    await tester.tap(exact);
    await tester.pumpAndSettle();
    expect(tester.getRect(_confirmButton), footer);
    expect(tester.widget<FilledButton>(_confirmButton).onPressed, isNotNull);
    expect(find.text('Terima Rp 12.000'), findsOneWidget);
  });

  testWidgets(
      'pending checkout cannot be dismissed or submitted twice and returns the saved receipt',
      (tester) async {
    final api = _PosApiClient()..pending = Completer();
    Map<String, dynamic>? receipt;
    await _openSheet(tester, api, onResult: (value) => receipt = value);
    await tester.tap(find.text('Uang pas'));
    await tester.pump();
    await tester.tap(_confirmButton);
    await tester.tap(_confirmButton);
    // The spinner turns for as long as the save is pending, so frames are pumped for a fixed time.
    for (var i = 0; i < 5; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    await tester.binding.handlePopRoute();
    for (var i = 0; i < 5; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    expect(find.byType(PosPaymentSheet), findsOneWidget);
    expect(api.sales, hasLength(1));
    expect(api.sales.single['paid_amount'], 12000);
    api.pending!.complete(_PosApiClient.response);
    await tester.pumpAndSettle();
    expect(receipt?['id'], 'sale-1');
    expect(find.byType(PosPaymentSheet), findsNothing);
  });

  testWidgets(
      'a failed save keeps the amount visible and lets the cashier cancel',
      (tester) async {
    final api = _PosApiClient()..pending = Completer();
    await _openSheet(tester, api);
    await tester.tap(find.text('Uang pas'));
    await tester.pump();
    await tester.tap(_confirmButton);
    await tester.pump();
    api.pending!.completeError(Exception('Tidak dapat menyimpan penjualan'));
    await tester.pumpAndSettle();
    expect(
        find.textContaining('Tidak dapat menyimpan penjualan'), findsOneWidget);
    expect(find.text('Terima Rp 12.000'), findsOneWidget);
    await tester.tap(find.byTooltip('Tutup pembayaran'));
    await tester.pumpAndSettle();
    expect(find.byType(PosPaymentSheet), findsNothing);
    expect(api.sales, hasLength(1));
  });

  testWidgets('missing receiving account stops checkout without a request',
      (tester) async {
    final api = _PosApiClient();
    await _openSheet(tester, api, account: null);
    await tester.tap(find.text('Uang pas'));
    await tester.pump();
    expect(tester.widget<FilledButton>(_confirmButton).onPressed, isNull);
    expect(find.textContaining('akun', findRichText: true), findsWidgets);
    expect(api.sales, isEmpty);
  });

  testWidgets(
      'adds products by tapping, shows the running total, and takes cash',
      (tester) async {
    final client = _PosApiClient();
    await _pumpRegister(tester, client);

    expect(find.text('Kertas HVS A4'), findsOneWidget);
    expect(find.text('Keranjang kosong'), findsOneWidget);

    // A sold-out product cannot be added.
    await tester.tap(find.text('Flashdisk 32GB'));
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('Keranjang kosong'), findsOneWidget);

    await tester.tap(find.text('Kertas HVS A4'));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.text('Kertas HVS A4'));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.text('Pulpen Pilot'));
    await tester.pump(const Duration(milliseconds: 400));

    // 2 x 52,500 + 12,000 = 117,000.
    expect(find.text('3 item di keranjang'), findsOneWidget);
    expect(find.text('Rp 117.000'), findsOneWidget);
    // The tile shows how many are in the cart.
    expect(find.text('2'), findsWidgets);

    // Open the cart and pay cash: 150,000 typed on the keypad gives 33,000 change.
    await tester.tap(find.text('3 item di keranjang'));
    await tester.pump(const Duration(milliseconds: 300));
    expect(find.text('Keranjang'), findsOneWidget);

    await tester.tap(find.text('Tunai'));
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pump(const Duration(milliseconds: 400));

    expect(find.text('Total tagihan'), findsOneWidget);
    await _typeOnKeypad(tester, '150000');
    await tester.pump(const Duration(milliseconds: 100));
    expect(tester.takeException(), isNull);
    expect(find.text('Kembalian Rp 33.000'), findsOneWidget,
        reason: 'the change to hand back');

    await tester.tap(find.text('Terima Rp 150.000'));
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }

    expect(client.sales, hasLength(1));
    final sale = client.sales.single;
    expect(sale['payment_method'], 'cash');
    expect(sale['paid_amount'], 150000);
    expect(sale['account_id'], 'cash-1');
    expect(sale['warehouse_id'], 'wh-1');
    expect((sale['items'] as List).length, 2);
    // The cart is empty again, ready for the next customer.
    await tester.pump(const Duration(milliseconds: 400));
    expect(find.text('Keranjang kosong'), findsOneWidget);
  });

  testWidgets('confirms a QRIS payment in one step and sends the exact total',
      (tester) async {
    final client = _PosApiClient();
    await _pumpRegister(tester, client);

    await tester.tap(find.text('Pulpen Pilot'));
    await tester.pump(const Duration(milliseconds: 300));
    await tester.tap(find.text('1 item di keranjang'));
    await tester.pump(const Duration(milliseconds: 300));
    await tester.tap(find.text('QRIS'));
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }

    await tester.tap(find.text('Terima Rp 12.000'));
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }

    final sale = client.sales.single;
    expect(sale['payment_method'], 'qris');
    expect(sale['account_id'], 'bank-1',
        reason: 'card and wallet payments go to the bank account');
    expect(sale['paid_amount'], 12000,
        reason: 'non-cash methods are settled for exactly the total');
  });

  testWidgets('a user who cannot create sales cannot add anything',
      (tester) async {
    final client = _PosApiClient();
    await _pumpRegister(tester, client, canCreate: false);

    await tester.tap(find.text('Kertas HVS A4'));
    await tester.pump(const Duration(milliseconds: 300));

    expect(find.text('Keranjang kosong'), findsOneWidget);
    expect(client.sales, isEmpty);
  });

  testWidgets('the amount in the cart is shown beside the name, not over it',
      (tester) async {
    final client = _PosApiClient();
    await _pumpRegister(tester, client);

    await tester.tap(find.text('Kertas HVS A4'));
    await tester.pump(const Duration(milliseconds: 400));

    final name = tester.getRect(find.text('Kertas HVS A4'));
    final count = tester.getRect(find.text('1'));
    expect(count.overlaps(name), isFalse,
        reason: 'the count hides the first letters of the product name');
    // Two digits take more room and must not reach the name either.
    await tester.tap(find.text('Kertas HVS A4'));
    await tester.pump(const Duration(milliseconds: 400));
    final widerName = tester.getRect(find.text('Kertas HVS A4'));
    expect(tester.getRect(find.text('2')).overlaps(widerName), isFalse);
  });

  testWidgets(
      'the typed item form stays usable above the keyboard on a small phone',
      (tester) async {
    _useSmallPhone(tester);
    final client = _PosApiClient();
    await _pumpRegister(tester, client);

    await tester.tap(find.byTooltip('Item manual'));
    await tester.pumpAndSettle();
    // The first field takes the focus, and the keyboard rises under the open sheet.
    tester.view.viewInsets = const FakeViewPadding(bottom: 280);
    await tester.pumpAndSettle();

    // Sending the form off empty says what must be filled in, without pushing the rest out.
    final add = find.text('Tambah ke keranjang');
    await tester.tap(add);
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull, reason: 'the form overflowed');
    expect(find.text('Nama wajib diisi.'), findsOneWidget);
    const keyboardTop = 640 - 280;
    final name = find.widgetWithText(TextFormField, 'Nama item / jasa');
    await tester.ensureVisible(name);
    await tester.pump(const Duration(milliseconds: 100));
    expect(tester.getRect(name).bottom, lessThanOrEqualTo(keyboardTop),
        reason: 'the first field is behind the keyboard');
  });

  testWidgets('payment buttons keep their labels readable on a narrow phone',
      (tester) async {
    _useSmallPhone(tester);
    final client = _PosApiClient();
    await _pumpRegister(tester, client);
    await tester.tap(find.text('Kertas HVS A4'));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.text('1 item di keranjang'));
    await tester.pump(const Duration(milliseconds: 300));

    for (final (label, icon) in const [
      ('Tunai', Icons.payments_rounded),
      ('QRIS', Icons.qr_code_rounded),
      ('Transfer', Icons.account_balance_rounded),
      ('E-Wallet', Icons.phone_android_rounded),
    ]) {
      final button = tester.getRect(find.widgetWithText(OutlinedButton, label));
      final text = tester.getRect(find.text(label));
      expect(
          tester.getRect(find.byIcon(icon)).bottom, lessThanOrEqualTo(text.top),
          reason: '$label shares its row with the icon');
      // The room offered to the label, which only shrinks when the text is too wide for it.
      final offered = (tester.renderObject(find.ancestor(
              of: find.text(label),
              matching: find.byType(FittedBox))) as RenderBox)
          .constraints
          .maxWidth;
      expect(offered, greaterThanOrEqualTo(button.width * 0.8),
          reason: '$label is squeezed by the button padding');
    }
  });

  testWidgets('a small phone shows the whole cash keypad without scrolling',
      (tester) async {
    _useSmallPhone(tester);
    final api = _PosApiClient();
    await _openSheet(tester, api);

    // Nothing is typed, so the sheet also states why confirming is not possible yet.
    final reason = tester.getRect(find.byKey(const ValueKey('pos-reason')));
    final keys = ['1', '2', '3', '4', '5', '6', '7', '8', '9', 'C', '0'];
    for (final key in keys) {
      final rect = tester.getRect(find.widgetWithText(OutlinedButton, key));
      expect(rect.bottom, lessThanOrEqualTo(reason.top),
          reason: 'the $key key starts below the fold');
    }
    expect(tester.getRect(find.byIcon(Icons.backspace_outlined)).bottom,
        lessThanOrEqualTo(reason.top));
    expect(find.text('Kurang Rp 12.000'), findsOneWidget);
  });

  testWidgets('a QRIS payment states the amount to collect', (tester) async {
    final client = _PosApiClient();
    await _pumpRegister(tester, client);
    await tester.tap(find.text('Pulpen Pilot'));
    await tester.pump(const Duration(milliseconds: 300));
    await tester.tap(find.text('1 item di keranjang'));
    await tester.pump(const Duration(milliseconds: 300));
    await tester.tap(find.text('QRIS'));
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }

    final sheet = find.byType(PosPaymentSheet);
    expect(find.descendant(of: sheet, matching: find.text('Dibayar')),
        findsOneWidget);
    expect(
        find.descendant(of: sheet, matching: find.text('Rp 0')), findsNothing);
    expect(find.descendant(of: sheet, matching: find.text('Rp 12.000')),
        findsNWidgets(2),
        reason: 'the total and the amount to collect');
  });

  testWidgets('large text on a small phone keeps the change in sight',
      (tester) async {
    _useSmallPhone(tester);
    tester.platformDispatcher.textScaleFactorTestValue = 1.3;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    final api = _PosApiClient();
    await _openSheet(tester, api);

    final exact = find.text('Uang pas');
    await tester.ensureVisible(exact);
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(exact);
    await tester.pump(const Duration(milliseconds: 100));

    // What to hand back is stated by the button, whatever else has to scroll.
    final change = find.text('Kembalian Rp 0');
    expect(change, findsOneWidget);
    expect(
        find.ancestor(of: change, matching: find.byType(SingleChildScrollView)),
        findsNothing,
        reason: 'the change scrolls out of sight');
    expect(tester.getRect(change).bottom,
        lessThanOrEqualTo(tester.getRect(_confirmButton).top));
    expect(tester.takeException(), isNull);
  });

  // The test font draws every character as a wide square, so this text is as wide as it gets.
  testWidgets('each cart line total stays on one line, however wide the text',
      (tester) async {
    _useSmallPhone(tester);
    final client = _PosApiClient();
    await _pumpRegister(tester, client);
    await tester.tap(find.text('Kertas HVS A4'));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.text('1 item di keranjang'));
    await tester.pump(const Duration(milliseconds: 300));

    final total = find.descendant(
        of: find.descendant(
            of: find.byType(PosCartPanel), matching: find.byType(ListView)),
        matching: find.text('Rp 52.500'));
    expect(tester.getSize(total).height,
        lessThanOrEqualTo(_oneLineHeight(tester, total) + 0.5),
        reason: 'the amount is broken across lines');
    expect(tester.takeException(), isNull);
  });

  testWidgets('service item without stock accepts fixed patokan plus custom add-on',
      (tester) async {
    final client = _PosApiClient(extraProducts: [
      {
        'id': 'svc-1',
        'sku': 'SVC-001',
        'barcode': null,
        'name': 'Jasa Service HP',
        'unit': 'jasa',
        'sell_price': '80000',
        'item_type': 'service',
        'allow_custom_price': true,
        'total_stock': 0,
        'stocks_by_warehouse': <String, int>{},
      },
    ]);
    await _pumpRegister(tester, client, canManageCatalog: false);

    // Non-owner cannot see Kelola katalog button.
    expect(find.byTooltip('Kelola katalog'), findsNothing);
    expect(find.text('Jasa Service HP'), findsOneWidget);
    expect(find.text('+ Custom'), findsOneWidget);

    await tester.tap(find.text('Jasa Service HP'));
    await tester.pumpAndSettle();

    expect(find.text('Rp 80.000'), findsWidgets);
    await tester.enterText(
      find.widgetWithText(TextFormField, 'Biaya tambahan custom (Rp)'),
      '150000',
    );
    await tester.enterText(
      find.widgetWithText(TextFormField, 'Keterangan tambahan / sparepart (opsional)'),
      'Baterai ori',
    );
    await tester.pump();
    expect(find.text('Rp 230.000'), findsOneWidget);

    await tester.tap(find.text('Tambah ke keranjang'));
    await tester.pumpAndSettle();
    expect(find.text('1 item di keranjang'), findsOneWidget);
    expect(find.text('Rp 230.000'), findsWidgets);

    await tester.tap(find.text('1 item di keranjang'));
    await tester.pump(const Duration(milliseconds: 300));
    expect(find.text('Jasa Service HP (+ Baterai ori)'), findsOneWidget);

    await tester.tap(find.text('Tunai'));
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    await tester.tap(find.text('Uang pas'));
    await tester.pump();
    await tester.tap(find.text('Terima Rp 230.000'));
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }

    expect(client.sales, hasLength(1));
    final item = (client.sales.single['items'] as List).single as Map;
    expect(item['inventory_item_id'], 'svc-1');
    expect(item['unit_price'], 230000);
    expect(item['item_name'], 'Jasa Service HP (+ Baterai ori)');
  });

  testWidgets('owner manages catalog create/edit/delete cleanly on 360x640 phone',
      (tester) async {
    _useSmallPhone(tester);
    final client = _PosApiClient(extraProducts: [
      {
        'id': 'svc-0',
        'sku': 'SVC-000',
        'barcode': null,
        'name': 'Jasa Diagnostik',
        'unit': 'jasa',
        'sell_price': '50000',
        'item_type': 'service',
        'allow_custom_price': false,
        'total_stock': 0,
        'stocks_by_warehouse': <String, int>{},
      },
    ]);
    var changedCount = 0;
    await _pumpRegister(
      tester,
      client,
      canManageCatalog: true,
      onCatalogChanged: () => changedCount += 1,
    );

    expect(tester.takeException(), isNull);
    expect(find.text('Semua'), findsOneWidget);
    expect(find.text('Jasa'), findsWidgets);

    await tester.tap(find.byTooltip('Kelola katalog'));
    await tester.pumpAndSettle();

    await tester.tap(find.text('Tambah Produk / Jasa'));
    await tester.pumpAndSettle();
    await tester.enterText(find.widgetWithText(TextFormField, 'Nama Produk / Jasa'), 'Jasa Service Laptop');
    await tester.enterText(find.widgetWithText(TextFormField, 'Harga Patokan Fixed (Rp)'), '120000');
    await tester.tap(find.text('Simpan Item'));
    await tester.pumpAndSettle();

    expect(client.createdCatalogItems, hasLength(1));
    expect(client.createdCatalogItems.single['name'], 'Jasa Service Laptop');
    expect(client.createdCatalogItems.single['item_type'], 'service');
    expect(client.createdCatalogItems.single['allow_custom_price'], isTrue);
    expect(changedCount, 1);

    await tester.tap(find.byTooltip('Edit Jasa Service Laptop'));
    await tester.pumpAndSettle();
    await tester.enterText(find.widgetWithText(TextFormField, 'Harga Patokan Fixed (Rp)'), '135000');
    await tester.tap(find.text('Simpan Perubahan'));
    await tester.pumpAndSettle();
    expect(client.updatedCatalogItems, hasLength(1));
    expect(client.updatedCatalogItems.single['sell_price'], 135000);
    expect(changedCount, 2);

    await tester.tap(find.byTooltip('Hapus Jasa Service Laptop'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Konfirmasi Hapus'));
    await tester.pumpAndSettle();
    expect(client.deletedCatalogItemIds, ['extra-1']);
    expect(changedCount, 3);
    expect(tester.takeException(), isNull);
  });
}

/// The height of one line of this text when it may be as wide as it likes.
double _oneLineHeight(WidgetTester tester, Finder text) {
  final element = tester.element(text);
  final widget = element.widget as Text;
  final style = DefaultTextStyle.of(element).style.merge(widget.style);
  final painter = TextPainter(
      text: TextSpan(text: widget.data, style: style),
      textDirection: TextDirection.ltr,
      textScaler: MediaQuery.textScalerOf(element),
      maxLines: 1)
    ..layout();
  return painter.height;
}
