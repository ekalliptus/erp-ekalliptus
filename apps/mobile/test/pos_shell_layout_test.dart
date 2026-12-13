import 'package:ekalliptus_erp_mobile/core/auth/auth_service.dart';
import 'package:ekalliptus_erp_mobile/core/network/api_client.dart';
import 'package:ekalliptus_erp_mobile/core/providers/app_providers.dart';
import 'package:ekalliptus_erp_mobile/core/rbac/rbac_state.dart';
import 'package:ekalliptus_erp_mobile/core/theme/eucalyptus_theme.dart';
import 'package:ekalliptus_erp_mobile/core/updates/app_update_service.dart';
import 'package:ekalliptus_erp_mobile/features/finance/finance_screen.dart';
import 'package:ekalliptus_erp_mobile/features/pos/pos_cart_panel.dart';
import 'package:ekalliptus_erp_mobile/features/pos/pos_register_screen.dart';
import 'package:ekalliptus_erp_mobile/features/printer/printer_providers.dart';
import 'package:ekalliptus_erp_mobile/features/shell/floating_nav_shell.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/date_symbol_data_local.dart';

/// The cashier as the app really shows it: inside the shell, with the floating dock over the
/// bottom of the screen. The other cashier tests pump the screen alone, where no dock exists.
class _Api extends ApiClient {
  _Api() : super(auth: AuthService());

  @override
  Future<Map<String, dynamic>> fetchPosCatalog() async => {
        'warehouses': [
          {'id': 'wh-1', 'name': 'Gudang Utama', 'is_default': true}
        ],
        'default_warehouse_id': 'wh-1',
        'accounts': [
          {
            'id': 'cash-1',
            'name': 'Kas Kecil',
            'type': 'cash',
            'balance': '250000',
            'is_active': true
          }
        ],
        'products': [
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
        ],
      };

  @override
  Future<Map<String, dynamic>> fetchPosSales(
          {String? status, String? paymentMethod}) async =>
      <String, dynamic>{'sales': <dynamic>[], 'report': <String, dynamic>{}};
}

class _NoUpdateService extends AppUpdateService {
  _NoUpdateService() : super(_Api());

  @override
  Future<AppVersionCheckResult> checkForUpdate() async =>
      const AppVersionCheckResult(
        platform: 'android',
        currentVersion: '1.3.5',
        currentBuild: 9,
        hasUpdate: false,
        latest: null,
        pendingReleases: [],
        releases: [],
      );
}

class _NoUnread extends UnreadNotificationsController {
  @override
  Future<int> build() async => 0;
}

const _profile = ErpProfile(
  employeeId: 'emp-1',
  employeeCode: 'EK-001',
  fullName: 'Kasir Toko',
  email: 'kasir@ekalliptus.com',
  username: 'kasir',
  roleCode: 'owner',
  roleName: 'Owner',
  permissions: {'finance:view', 'finance:create'},
  kpis: ErpKpis(
      totalCashBalance: '0',
      lowStockAlerts: 0,
      pendingAttendanceApprovals: 0,
      draftPayrollRuns: 0),
);

final _dock = find.byKey(const ValueKey('floating-nav-dock'));

Future<void> _pumpInShell(WidgetTester tester, {required Size size}) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = size;
  // A status bar above and gesture navigation below, as on a current phone.
  tester.view.padding = const FakeViewPadding(top: 32, bottom: 24);
  tester.view.viewPadding = const FakeViewPadding(top: 32, bottom: 24);
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        apiClientProvider.overrideWithValue(_Api()),
        appUpdateServiceProvider.overrideWithValue(_NoUpdateService()),
        pendingOfflineCountProvider.overrideWith((ref) async => 0),
        pendingPrintApprovalCountProvider.overrideWith((ref) async => 0),
        unreadNotificationsProvider.overrideWith(_NoUnread.new),
      ],
      child: MaterialApp(
        theme: AppTheme.build(Brightness.light),
        home: const FloatingNavShell(
          profile: _profile,
          currentLocation: '/finance',
          child: FinanceScreen(profile: _profile),
        ),
      ),
    ),
  );
  for (var i = 0; i < 8; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

/// Makes a tap that lands on something else fail the test, the way it fails for the cashier.
void _failMissedTaps() {
  WidgetController.hitTestWarningShouldBeFatal = true;
  addTearDown(() => WidgetController.hitTestWarningShouldBeFatal = false);
}

Future<void> _tapTile(WidgetTester tester) async {
  await tester.tap(find.text('Kertas HVS A4'));
  await tester.pump(const Duration(milliseconds: 100));
}

void main() {
  setUpAll(() async {
    await initializeDateFormatting('id_ID');
  });

  for (final (label, size) in const [
    ('360x640', Size(360, 640)),
    ('412x915', Size(412, 915)),
  ]) {
    testWidgets(
        'the cart bar is above the floating dock on $label and opens the cart',
        (tester) async {
      await _pumpInShell(tester, size: size);
      await _tapTile(tester);
      await tester.pump(const Duration(milliseconds: 400));

      final bar = tester.getRect(find.byType(PosCartBar));
      final dock = tester.getRect(_dock);
      expect(bar.bottom, lessThanOrEqualTo(dock.top),
          reason: 'the dock is painted over the cart bar');

      // The total the cashier sees must open the cart, not the tab underneath.
      _failMissedTaps();
      await tester.tap(find.text('1 item di keranjang'));
      await tester.pump(const Duration(milliseconds: 300));
      expect(find.byType(PosCartPanel), findsOneWidget);
    });

    testWidgets(
        'the cart panel keeps its total and payment buttons above the dock on $label',
        (tester) async {
      await _pumpInShell(tester, size: size);
      for (var i = 0; i < 5; i++) {
        await _tapTile(tester);
      }
      await tester.pump(const Duration(milliseconds: 400));
      _failMissedTaps();
      await tester.tap(find.text('5 item di keranjang'));
      await tester.pump(const Duration(milliseconds: 400));

      final dock = tester.getRect(_dock);
      for (final method in ['Tunai', 'QRIS', 'Transfer', 'E-Wallet']) {
        expect(tester.getRect(find.text(method)).bottom,
            lessThanOrEqualTo(dock.top),
            reason: '$method is under the dock');
      }
      final totals = find.descendant(
          of: find.byType(PosCartPanel), matching: find.text('Rp 262.500'));
      expect(totals, findsNWidgets(2), reason: 'the line and the total');
      for (final element in totals.evaluate()) {
        expect(tester.getRect(find.byWidget(element.widget)).bottom,
            lessThanOrEqualTo(dock.top),
            reason: 'a total is under the dock');
      }
      expect(tester.takeException(), isNull);
    });

    testWidgets(
        'the keyboard on a small phone does not break the layout behind it',
        (tester) async {
      await _pumpInShell(tester, size: const Size(360, 640));

      // The cashier types in the search field and the keyboard rises.
      await tester.tap(find.byType(TextField));
      tester.view.viewInsets = const FakeViewPadding(bottom: 280);
      for (var i = 0; i < 5; i++) {
        await tester.pump(const Duration(milliseconds: 100));
      }
      expect(tester.takeException(), isNull,
          reason: 'the register does not fit the room left above the keyboard');

      // Closing the keyboard brings the whole register back.
      tester.view.viewInsets = FakeViewPadding.zero;
      for (var i = 0; i < 5; i++) {
        await tester.pump(const Duration(milliseconds: 100));
      }
      final dock = tester.getRect(_dock);
      expect(tester.getRect(find.byType(PosCartBar)).bottom,
          lessThanOrEqualTo(dock.top));
      expect(tester.takeException(), isNull);
    });
  }
}
