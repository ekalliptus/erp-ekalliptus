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

/// A stand-in for the ERP API: answers the dynamic QRIS the way the server does, or a 503.
class _Api extends ApiClient {
  _Api({this.configured = true}) : super(auth: AuthService());

  final bool configured;
  final qrisAsked = <int>[];
  final sales = <Map<String, dynamic>>[];

  @override
  Future<Map<String, dynamic>> fetchPosQris(int amount) async {
    qrisAsked.add(amount);
    if (!configured) {
      throw const ApiException('QRIS toko belum diatur. Hubungi Owner.',
          statusCode: 503);
    }
    return {
      // Tag 54 with the amount; the totals in these tests have five digits.
      'qris': '0002010102125405${amount}5802ID6304ABCD',
      'amount': amount,
      'merchant_name': 'Ekalliptus Digital',
      'merchant_city': 'Kota Tegal',
    };
  }

  @override
  Future<Map<String, dynamic>> createPosSale(Map<String, dynamic> body) async {
    sales.add(body);
    return {
      'sale': {'id': 'sale-1', 'sale_number': 'POS-1'}
    };
  }
}

Future<void> _openQrisSheet(WidgetTester tester, _Api api,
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
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('QRIS shows a QR that already carries the exact total',
      (tester) async {
    final api = _Api();
    await _openQrisSheet(tester, api);

    expect(api.qrisAsked, [52500]);
    final code = tester.widget<PosQrisCode>(find.byType(PosQrisCode));
    expect(code.data, contains('540552500'));
    expect(find.text('Ekalliptus Digital'), findsOneWidget);
    expect(find.textContaining('terisi otomatis'), findsOneWidget);

    await tester.tap(find.text('Terima Rp 52.500'));
    await tester.pumpAndSettle();
    expect(api.sales.single['payment_method'], 'qris');
    expect(api.sales.single['paid_amount'], 52500);
  });

  testWidgets(
      'without a shop QRIS the cashier is told why and can still confirm by hand',
      (tester) async {
    final api = _Api(configured: false);
    await _openQrisSheet(tester, api);

    expect(find.byType(PosQrisCode), findsNothing);
    expect(find.textContaining('QRIS toko belum diatur'), findsOneWidget);
    await tester.tap(find.text('Terima Rp 52.500'));
    await tester.pumpAndSettle();
    expect(api.sales, hasLength(1));
  });

  testWidgets('cash and transfer do not ask for a QR', (tester) async {
    final api = _Api();
    await _openQrisSheet(tester, api, method: 'transfer');
    expect(api.qrisAsked, isEmpty);
    expect(find.byType(PosQrisCode), findsNothing);
  });
}
