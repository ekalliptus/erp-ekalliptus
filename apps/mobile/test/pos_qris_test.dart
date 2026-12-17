import 'package:ekalliptus_erp_mobile/core/auth/auth_service.dart';
import 'package:ekalliptus_erp_mobile/core/network/api_client.dart';
import 'package:ekalliptus_erp_mobile/core/providers/app_providers.dart';
import 'package:ekalliptus_erp_mobile/core/theme/eucalyptus_theme.dart';
import 'package:ekalliptus_erp_mobile/features/pos/pos_cart.dart';
import 'package:ekalliptus_erp_mobile/features/pos/pos_payment_sheet.dart';
import 'package:ekalliptus_erp_mobile/features/pos/pos_qris_code.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

/// A stand-in for the ERP API: opens QRIS payments for the exact amount, and reports one paid when
/// [paidOnLook] looks have passed, as if the merchant's phone had seen the money.
class _Api extends ApiClient {
  _Api({
    this.configured = true,
    this.paidOnLook,
    this.manual = false,
    this.bookedElsewhere = false,
  })
      : super(auth: AuthService());

  final bool configured;
  final bool manual;

  /// The sale was already booked from another device.
  final bool bookedElsewhere;
  final int? paidOnLook;
  final opened = <int>[];
  final cancelled = <String>[];
  final sales = <Map<String, dynamic>>[];
  int _looks = 0;

  Map<String, dynamic> _payment(int amount, String status) => {
        'id': 'qp-1',
        'amount': amount,
        'auto_match': !manual,
        'gross_amount': amount,
        'status': status,
        if (status == 'paid') 'confirmed_via': 'relay',
      };

  @override
  Future<Map<String, dynamic>> openQrisPayment(int amount) async {
    opened.add(amount);
    if (!configured) {
      throw const ApiException('QRIS toko belum diatur. Hubungi Owner.',
          statusCode: 503);
    }
    return {
      ..._payment(amount, 'pending'),
      // Tag 54 with the exact amount; the totals here have five digits.
      'qris': '0002010102125405${amount}5802ID6304ABCD',
      'merchant_name': 'Ekalliptus Digital',
    };
  }

  @override
  Future<Map<String, dynamic>> fetchQrisPayment(String id) async {
    _looks += 1;
    final paid = paidOnLook != null && _looks >= paidOnLook!;
    return {
      ..._payment(opened.last, paid ? 'paid' : 'pending'),
      if (paid && bookedElsewhere) 'confirmed_via': 'cashier',
      if (paid && bookedElsewhere) 'sale_id': 'sale-x',
    };
  }

  @override
  Future<Map<String, dynamic>> cancelQrisPayment(String id) async {
    cancelled.add(id);
    return _payment(opened.last, 'cancelled');
  }

  @override
  Future<Map<String, dynamic>> createPosSale(Map<String, dynamic> body) async {
    sales.add(body);
    return {
      'sale': {'id': 'sale-1', 'sale_number': 'POS-1'}
    };
  }
}

Future<void> _openSheet(WidgetTester tester, _Api api,
    {String method = 'qris'}) async {
  final cart = PosCart()
    ..addManualItem(name: 'Ganti Layar', price: 52500, qty: 1, unit: 'jasa');
  await tester.pumpWidget(ProviderScope(
    overrides: [apiClientProvider.overrideWithValue(api)],
    child: MaterialApp(
      theme: AppTheme.build(Brightness.light),
      home: Scaffold(
        body: Builder(
          builder: (context) => TextButton(
            onPressed: () => showModalBottomSheet<Map<String, dynamic>>(
              context: context,
              isScrollControlled: true,
              builder: (_) => PosPaymentSheet(
                  lines: cart.lines,
                  method: method,
                  accountId: 'bank-1',
                  warehouseId: 'wh-1'),
            ),
            child: const Text('Bayar'),
          ),
        ),
      ),
    ),
  ));
  await tester.tap(find.text('Bayar'));
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 400));
}

void main() {
  testWidgets('ambiguous payments need a manual check at the exact price',
      (tester) async {
    final api = _Api(manual: true);
    await _openSheet(tester, api);
    expect(find.textContaining('Periksa mutasi'), findsOneWidget);
    await tester.pump(const Duration(seconds: 5));
    expect(api.sales, isEmpty);
    await tester.tap(find.text('Terima Rp 52.500'));
    await tester.pumpAndSettle();
    expect(api.sales.single['paid_amount'], 52500);
    expect(api.sales.single['qris_payment_id'], 'qp-1');
  });
  testWidgets(
      'QRIS asks for the exact total, and the cashier can confirm it by hand',
      (tester) async {
    final api = _Api();
    await _openSheet(tester, api);

    expect(api.opened, [52500]);
    final code = tester.widget<PosQrisCode>(find.byType(PosQrisCode));
    expect(code.data, contains('540552500'));
    expect(find.textContaining('kode unik'), findsNothing);
    expect(find.textContaining('Menunggu pembayaran'), findsOneWidget);

    await tester.tap(find.text('Terima Rp 52.500'));
    await tester.pumpAndSettle();
    expect(api.sales.single['payment_method'], 'qris');
    expect(api.sales.single['qris_payment_id'], 'qp-1');
    // Booked, so there is nothing to give back.
    expect(api.cancelled, isEmpty);
  });

  testWidgets('money reported by the phone books the sale by itself, once',
      (tester) async {
    final api = _Api(paidOnLook: 2);
    await _openSheet(tester, api);
    expect(api.sales, isEmpty);

    for (var i = 0; i < 4; i++) {
      await tester.pump(const Duration(seconds: 2));
    }
    await tester.pumpAndSettle();
    expect(api.sales, hasLength(1));
    expect(api.sales.single['qris_payment_id'], 'qp-1');
    expect(find.byType(PosPaymentSheet), findsNothing);
  });

  testWidgets('a sale booked on another device is not charged again here',
      (tester) async {
    final api = _Api(paidOnLook: 1, bookedElsewhere: true);
    await _openSheet(tester, api);

    for (var i = 0; i < 3; i++) {
      await tester.pump(const Duration(seconds: 2));
    }
    await tester.pumpAndSettle();
    expect(api.sales, isEmpty, reason: 'the sale already exists');
    expect(find.textContaining('sudah dicatat'), findsOneWidget);
    expect(tester.widget<FilledButton>(find.byType(FilledButton)).onPressed,
        isNull);
  });

  testWidgets('closing the sheet while waiting gives the amount back',
      (tester) async {
    final api = _Api();
    await _openSheet(tester, api);
    await tester.tap(find.byTooltip('Tutup pembayaran'));
    await tester.pumpAndSettle();
    expect(api.cancelled, ['qp-1']);
    expect(api.sales, isEmpty);
  });

  testWidgets(
      'without a shop QRIS the cashier is told why and can still confirm by hand',
      (tester) async {
    final api = _Api(configured: false);
    await _openSheet(tester, api);

    expect(find.byType(PosQrisCode), findsNothing);
    expect(find.textContaining('QRIS toko belum diatur'), findsOneWidget);
    await tester.tap(find.text('Terima Rp 52.500'));
    await tester.pumpAndSettle();
    expect(api.sales.single.containsKey('qris_payment_id'), isFalse);
  });

  testWidgets('cash and transfer do not open a QRIS payment', (tester) async {
    final api = _Api();
    await _openSheet(tester, api, method: 'transfer');
    expect(api.opened, isEmpty);
    expect(find.byType(PosQrisCode), findsNothing);
  });
}
