import 'package:ekalliptus_erp_mobile/core/auth/auth_service.dart';
import 'package:ekalliptus_erp_mobile/core/network/api_client.dart';
import 'package:ekalliptus_erp_mobile/core/providers/app_providers.dart';
import 'package:ekalliptus_erp_mobile/core/rbac/rbac_state.dart';
import 'package:ekalliptus_erp_mobile/core/theme/eucalyptus_theme.dart';
import 'package:ekalliptus_erp_mobile/features/finance/finance_screen.dart';
import 'package:ekalliptus_erp_mobile/features/pos/pos_payment_sheet.dart';
import 'package:ekalliptus_erp_mobile/features/pos/pos_register_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/date_symbol_data_local.dart';

/// The pieces of the ERP API the cashier screen talks to.
class _Api extends ApiClient {
  _Api({this.emptyCatalog = false, this.cashOnly = false})
      : super(auth: AuthService());

  final bool emptyCatalog;

  /// Only a cash account, as a shop that has not set up a bank or QRIS account yet.
  final bool cashOnly;
  final sales = <Map<String, dynamic>>[];
  int catalogLoads = 0;

  /// Stock the catalog reports for the paper; drops as it is sold, as the real server does.
  int paperStock = 14;

  /// How long each catalog read takes, to hold the screen in the middle of a refresh.
  Duration catalogDelay = Duration.zero;
  bool failNextSale = false;

  @override
  Future<Map<String, dynamic>> fetchPosCatalog() async {
    catalogLoads++;
    if (catalogDelay > Duration.zero) await Future<void>.delayed(catalogDelay);
    if (emptyCatalog) {
      return {
        'warehouses': [
          {'id': 'wh-1', 'name': 'Gudang Utama', 'is_default': true},
          {'id': 'wh-2', 'name': 'Gudang Cabang', 'is_default': false},
        ],
        'default_warehouse_id': 'wh-1',
        'accounts': [],
        'products': [],
      };
    }
    return {
      'warehouses': [
        {'id': 'wh-1', 'name': 'Gudang Utama', 'is_default': true},
        {'id': 'wh-2', 'name': 'Gudang Cabang', 'is_default': false},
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
        if (!cashOnly)
          {
            'id': 'bank-1',
            'name': 'BCA Toko',
            'type': 'bank',
            'balance': '5400000',
            'is_active': true
          },
      ],
      'products': [
        {
          'id': 'p1',
          'sku': 'SKU-001',
          'barcode': '8991',
          'name': 'Kertas HVS A4',
          'unit': 'rim',
          'sell_price': '52500',
          'total_stock': paperStock,
          'stocks_by_warehouse': {'wh-1': paperStock, 'wh-2': 0},
        },
      ],
    };
  }

  @override
  Future<Map<String, dynamic>> fetchPosSales(
          {String? status, String? paymentMethod}) async =>
      <String, dynamic>{'sales': <dynamic>[], 'report': <String, dynamic>{}};

  @override
  Future<Map<String, dynamic>> createPosSale(Map<String, dynamic> body) async {
    sales.add(body);
    if (failNextSale) {
      failNextSale = false;
      throw Exception('Tidak dapat menyimpan penjualan');
    }
    // The server takes the sold pieces out of stock.
    for (final raw in body['items'] as List) {
      final item = raw as Map<String, dynamic>;
      if (item['inventory_item_id'] == 'p1') {
        paperStock -= item['qty'] as int;
      }
    }
    final total = (body['items'] as List).fold<int>(0, (sum, raw) {
      final item = raw as Map<String, dynamic>;
      return sum + (item['unit_price'] as int) * (item['qty'] as int);
    });
    final paid = body['paid_amount'] as int? ?? total;
    return {
      'sale': {
        'id': 'sale-${sales.length}',
        'sale_number': 'POS-00${sales.length}',
        'created_at': '2026-12-12T09:00:00Z',
        'cashier_name': 'Kasir Toko',
        'payment_method': body['payment_method'],
        'status': 'completed',
        'items': body['items'],
        'subtotal': '$total',
        'discount_amount': '0',
        'tax_percent': 0,
        'tax_amount': '0',
        'total_amount': '$total',
        'paid_amount': '$paid',
        'change_amount': '${paid > total ? paid - total : 0}',
      },
      'txid': 'tx-${sales.length}',
      'low_stock_alerts': <dynamic>[],
    };
  }
}

const _profile = ErpProfile(
  employeeId: 'emp-1',
  employeeCode: 'EMP-001',
  fullName: 'Kasir Toko',
  email: 'kasir@ekalliptus.com',
  username: 'kasir',
  roleCode: 'cashier',
  roleName: 'Kasir',
  permissions: {'finance:view', 'finance:create'},
  kpis: ErpKpis(
      totalCashBalance: '0',
      lowStockAlerts: 0,
      pendingAttendanceApprovals: 0,
      draftPayrollRuns: 0),
);

const _viewer = ErpProfile(
  employeeId: 'emp-2',
  employeeCode: 'EMP-002',
  fullName: 'Admin Lihat',
  email: 'lihat@ekalliptus.com',
  username: 'lihat',
  roleCode: 'viewer',
  roleName: 'Viewer',
  permissions: {'finance:view'},
  kpis: ErpKpis(
      totalCashBalance: '0',
      lowStockAlerts: 0,
      pendingAttendanceApprovals: 0,
      draftPayrollRuns: 0),
);

Future<void> _pumpFinance(WidgetTester tester, ApiClient api,
    {ErpProfile profile = _profile, Size size = const Size(412, 915)}) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = size;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [apiClientProvider.overrideWithValue(api)],
      child: MaterialApp(
        theme: AppTheme.build(Brightness.light),
        home: Scaffold(body: FinanceScreen(profile: profile)),
      ),
    ),
  );
  for (var i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

Finder _payButton() => find.descendant(
    of: find.byType(PosPaymentSheet), matching: find.byType(FilledButton));

Future<void> _tapVisible(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.pump(const Duration(milliseconds: 60));
  await tester.tap(finder);
  await tester.pump(const Duration(milliseconds: 80));
}

/// Pumps long enough for a bottom sheet to finish sliding in.
Future<void> _settleSheet(WidgetTester tester) async {
  for (var i = 0; i < 10; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

void main() {
  setUp(() async {
    await initializeDateFormatting('id_ID');
  });

  testWidgets(
      'selling from the Finance tab records the sale, reloads, and shows the receipt',
      (tester) async {
    final api = _Api();
    await _pumpFinance(tester, api);
    expect(find.byType(PosRegisterScreen), findsOneWidget);
    // The screen's warehouse list and the tiles come from one read of the catalog.
    final loadsBefore = api.catalogLoads;
    expect(loadsBefore, 1, reason: 'the catalog is read more than once');

    await tester.tap(find.text('Kertas HVS A4'));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.text('1 item di keranjang'));
    await tester.pump(const Duration(milliseconds: 300));
    await tester.tap(find.text('Tunai'));
    await _settleSheet(tester);

    // Nothing is typed yet, so the cashier must choose how much was handed over.
    expect(find.text('Terima Rp 0'), findsOneWidget);
    expect(tester.widget<FilledButton>(_payButton()).onPressed, isNull);
    await _tapVisible(tester, find.text('Uang pas'));
    expect(find.text('Terima Rp 52.500'), findsOneWidget);
    await tester.tap(_payButton());
    for (var i = 0; i < 8; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }

    final sale = api.sales.single;
    expect(sale['payment_method'], 'cash');
    expect(sale['account_id'], 'cash-1');
    expect(sale['warehouse_id'], 'wh-1');
    expect(sale['paid_amount'], 52500);
    // The catalog is read once more for the tiles' new stock, not once more per widget.
    expect(api.catalogLoads, loadsBefore + 1);
    expect(find.text('Struk POS-001'), findsOneWidget);
    // The receipt shows what was actually paid.
    expect(find.text('Dibayar'), findsOneWidget);
    expect(find.text('Rp 52.500'), findsWidgets);
  });

  testWidgets(
      'after a sale the stock on the tiles is refreshed without the cashier screen blinking away',
      (tester) async {
    final api = _Api();
    await _pumpFinance(tester, api);
    expect(find.text('Stok 14'), findsOneWidget);

    await tester.tap(find.text('Kertas HVS A4'));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.text('1 item di keranjang'));
    await tester.pump(const Duration(milliseconds: 300));
    await tester.tap(find.text('Tunai'));
    await _settleSheet(tester);
    await _tapVisible(tester, find.text('Uang pas'));

    // The refresh after saving is held back, as on a slow connection.
    api.catalogDelay = const Duration(milliseconds: 900);
    await tester.tap(_payButton());
    for (var i = 0; i < 5; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }

    // While the numbers are being read again the register stays on screen instead of a skeleton.
    expect(find.byType(PosRegisterScreen), findsOneWidget);
    expect(find.text('Keranjang kosong'), findsOneWidget);

    await tester.pump(const Duration(milliseconds: 1200));
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    // The receipt covers the tiles, so it is put away first (it closes on a tap outside).
    expect(find.text('Struk POS-001'), findsOneWidget);
    await tester.tapAt(const Offset(10, 10));
    await _settleSheet(tester);
    // The tile now shows what is left after the sale, so the next one cannot oversell.
    expect(find.text('Stok 13'), findsOneWidget);
    expect(find.text('Stok 14'), findsNothing);
  });

  testWidgets('a sale that fails to save keeps the cart and shows why',
      (tester) async {
    final api = _Api()..failNextSale = true;
    await _pumpFinance(tester, api);
    await tester.tap(find.text('Kertas HVS A4'));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.text('1 item di keranjang'));
    await tester.pump(const Duration(milliseconds: 300));
    await tester.tap(find.text('Tunai'));
    await _settleSheet(tester);
    await _tapVisible(tester, find.text('Uang pas'));
    await tester.tap(_payButton());
    await tester.pumpAndSettle();

    expect(
        find.textContaining('Tidak dapat menyimpan penjualan'), findsOneWidget);
    // Nothing was lost: the cashier can try again straight away.
    expect(find.text('Terima Rp 52.500'), findsOneWidget);
    expect(tester.widget<FilledButton>(_payButton()).onPressed, isNotNull);
  });

  testWidgets(
      'a typed item can still be sold when the catalog has no products and no account blocks the sale',
      (tester) async {
    final api = _Api(emptyCatalog: true);
    await _pumpFinance(tester, api);
    expect(find.byType(PosRegisterScreen), findsOneWidget);

    await tester.tap(find.byTooltip('Item manual'));
    await _settleSheet(tester);
    await tester.enterText(
        find.widgetWithText(TextFormField, 'Nama item / jasa'), 'Jasa Pasang');
    await tester.enterText(
        find.widgetWithText(TextFormField, 'Harga (Rp)'), '25000');
    await tester.tap(find.text('Tambah ke keranjang'));
    await _settleSheet(tester);

    // The cart panel opens on the item that was just typed in.
    expect(find.text('Jasa Pasang'), findsOneWidget);
    // No active cash account: the payment sheet does not even open, and the reason is given.
    await tester.tap(find.text('Tunai').first);
    await _settleSheet(tester);
    expect(find.byType(PosPaymentSheet), findsNothing);
    expect(find.textContaining('Belum ada akun kas'), findsOneWidget);
    expect(api.sales, isEmpty);
    // The item is still there, so it can be sold once an account exists.
    expect(find.text('Jasa Pasang'), findsOneWidget);
  });

  testWidgets(
      'QRIS with no bank and no QRIS account is refused instead of being booked as cash',
      (tester) async {
    final api = _Api(cashOnly: true);
    await _pumpFinance(tester, api);
    await tester.tap(find.text('Kertas HVS A4'));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.text('1 item di keranjang'));
    await tester.pump(const Duration(milliseconds: 300));
    await tester.tap(find.text('QRIS'));
    await _settleSheet(tester);

    expect(find.byType(PosPaymentSheet), findsNothing);
    expect(
        find.textContaining('Belum ada akun QRIS atau bank'), findsOneWidget);
    expect(api.sales, isEmpty);
  });

  testWidgets(
      'switching the warehouse empties the cart instead of selling the old stock',
      (tester) async {
    final api = _Api();
    await _pumpFinance(tester, api);
    await tester.tap(find.text('Kertas HVS A4'));
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('1 item di keranjang'), findsOneWidget);

    final loadsBefore = api.catalogLoads;
    await tester.tap(find.text('Gudang Cabang'));
    await tester.pump(const Duration(milliseconds: 400));

    // Nothing is left in Cabang, so the product is gone and the cart is empty.
    expect(find.text('Keranjang kosong'), findsOneWidget);
    expect(find.text('Kertas HVS A4'), findsNothing);
    expect(api.sales, isEmpty);
    // The other warehouse's stock is read once; the list of warehouses comes with it.
    expect(api.catalogLoads, loadsBefore + 1);
  });

  testWidgets('a user who may only view finance cannot sell', (tester) async {
    final api = _Api();
    await _pumpFinance(tester, api, profile: _viewer);
    expect(find.byTooltip('Item manual'), findsNothing);
    await tester.tap(find.text('Kertas HVS A4'));
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('Keranjang kosong'), findsOneWidget);
    expect(api.sales, isEmpty);
  });
}
