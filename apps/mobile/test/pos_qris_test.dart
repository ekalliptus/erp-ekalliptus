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

/// A stand-in for the ERP API: opens QRIS payments with unique code 37, and reports one paid when
/// [paidOnLook] looks have passed, as if the merchant's phone had seen the money.
class _Api extends ApiClient {
  _Api({this.configured = true, this.paidOnLook}) : super(auth: AuthService());

  final bool configured;
  final int? paidOnLook;
  final opened = <int>[];
  final cancelled = <String>[];
  final sales = <Map<String, dynamic>>[];
  int _looks = 0;

  Map<String, dynamic> _payment(int amount, String status) => {
        'id': 'qp-1',
        'amount': amount,
        'unique_code': 37,
        'gross_amount': amount - 37,
        'status': status,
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
      // Tag 54 with the amount less the code; the totals here have five digits.
      'qris': '0002010102125405${amount - 37}5802ID6304ABCD',
      'merchant_name': 'Ekalliptus Digital',
    };
  }

  @override
  Future<Map<String, dynamic>> fetchQrisPayment(String id) async {
    _looks += 1;
    final paid = paidOnLook != null && _looks >= paidOnLook!;
    return _payment(opened.last, paid ? 'paid' : 'pending');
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
  testWidgets(
      'QRIS asks for the total less a unique code, and the cashier can confirm it by hand',
      (tester) async {
    final api = _Api();
    await _openSheet(tester, api);

    expect(api.opened, [52500]);
    final code = tester.widget<PosQrisCode>(find.byType(PosQrisCode));
    expect(code.data, contains('540552463'));
    // "Rp 37" is joined by a no-break space so it never splits across lines.
    expect(
        find.textContaining('dipotong kode unik Rp\u00A037',
            findRichText: true),
        findsOneWidget);
    expect(find.textContaining('Menunggu pembayaran'), findsOneWidget);

    await tester.tap(find.text('Terima Rp 52.463'));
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
