import 'dart:io';
import 'dart:ui' as ui;

import 'package:ekalliptus_erp_mobile/core/auth/auth_service.dart';
import 'package:ekalliptus_erp_mobile/core/network/api_client.dart';
import 'package:ekalliptus_erp_mobile/core/providers/app_providers.dart';
import 'package:ekalliptus_erp_mobile/core/rbac/rbac_state.dart';
import 'package:ekalliptus_erp_mobile/core/theme/eucalyptus_theme.dart';
import 'package:ekalliptus_erp_mobile/core/updates/app_update_service.dart';
import 'package:ekalliptus_erp_mobile/features/printer/printer_providers.dart';
import 'package:ekalliptus_erp_mobile/features/pos/pos_register_screen.dart';
import 'package:ekalliptus_erp_mobile/features/shell/floating_nav_shell.dart';
import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

/// Renders the cashier's repair-job screens to PNG files, with the real navigation dock.
///
/// Skipped unless a folder is given:
/// `flutter test test/visual/pos_service_capture_test.dart --dart-define=CAPTURE_DIR=C:/out`
const _dir = String.fromEnvironment('CAPTURE_DIR');

class _Updates extends AppUpdateService {
  _Updates() : super(_Api());

  @override
  Future<AppVersionCheckResult> checkForUpdate() async =>
      const AppVersionCheckResult(
        platform: 'android',
        currentVersion: '1.0.0',
        currentBuild: 1,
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

Map<String, dynamic> _option(String id, String name, int amount,
        {bool isDefault = false}) =>
    {
      'id': id,
      'code': id,
      'name': name,
      'adjustment_type': 'fixed',
      'amount': '$amount',
      'percent_bp': 0,
      'extra_minutes': 0,
      'difficulty_points': 0,
      'is_active': true,
      'is_default': isDefault
    };

/// A stand-in for the ERP API with a long catalog, to see how the real screen lays out.
class _Api extends ApiClient {
  _Api() : super(auth: AuthService());

  /// False to show the state of an amount another waiting payment already uses.
  static var autoMatch = true;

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
          },
          {
            'id': 'qris-1',
            'name': 'QRIS DANA',
            'type': 'qris',
            'balance': '0',
            'is_active': true
          },
        ],
        'products': [
          {
            'id': 'svc-1',
            'sku': 'SVC-001',
            'name': 'Ganti Keyboard',
            'unit': 'jasa',
            'item_type': 'service',
            'sell_price': '100000',
            'allow_custom_price': false,
            'base_minutes': 60,
            'difficulty_points': 2,
            'diagnosis_required': true,
            'service_category': {
              'code': 'hardware',
              'name': 'Perbaikan Hardware'
            },
            'modifier_groups': [
              {
                'id': 'g1',
                'code': 'mount',
                'name': 'Tipe Pemasangan Keyboard',
                'scope': 'service',
                'selection': 'single',
                'required': true,
                'max_select': null,
                'options': [
                  _option('o-clip', 'Non-Tanam / Klip', 0, isDefault: true),
                  _option(
                      'o-screwed', 'Tanam Baut / Bongkar Mainboard', 100000),
                ],
              },
              {
                'id': 'g2',
                'code': 'extra',
                'name': 'Tambahan Keyboard',
                'scope': 'service',
                'selection': 'multi',
                'required': false,
                'max_select': 1,
                'options': [
                  _option('o-mac', 'MacBook / Layout Berbeda', 150000)
                ],
              },
              {
                'id': 'g3',
                'code': 'sla',
                'name': 'Kecepatan Pengerjaan',
                'scope': 'global',
                'selection': 'single',
                'required': false,
                'max_select': null,
                'options': [
                  _option('o-urgent', 'Kilat (selesai hari ini)', 50000),
                  _option('o-regular', 'Reguler (2-3 hari)', 0,
                      isDefault: true),
                ],
              },
            ],
          },
          {
            'id': 'svc-2',
            'sku': 'SVC-002',
            'name': 'Instal Ulang Windows + Driver',
            'unit': 'jasa',
            'item_type': 'service',
            'sell_price': '150000',
            'allow_custom_price': false,
            'base_minutes': 90,
            'difficulty_points': 3,
            'modifier_groups': [],
          },
          for (var i = 1; i <= 12; i++)
            {
              'id': 'p$i',
              'sku': 'PRD-00$i',
              'name': 'Aksesoris Laptop Nomor $i',
              'unit': 'pcs',
              'sell_price': '${25000 + i * 1000}',
              'total_stock': 9,
              'stocks_by_warehouse': {'wh-1': 9}
            },
        ],
      };

  /// A QRIS as long as a real dynamic one, so the code drawn is the size a wallet app would scan.
  @override
  Future<Map<String, dynamic>> openQrisPayment(int amount) async => {
        'id': 'qp-1',
        'amount': amount,
        'auto_match': autoMatch,
        'gross_amount': amount,
        'status': 'pending',
        'qris':
            '00020101021226630011ID.DANA.WWW011893600915000000000102150000000000000010303UMI51440014ID.CO.QRIS.WWW0215ID10200000000000303UMI5204899953033605405$amount'
                '5802ID5918Ekalliptus Digital6010Kota Tegal6105521116304ABCD',
        'merchant_name': 'Ekalliptus Digital',
      };

  @override
  Future<Map<String, dynamic>> fetchQrisPayment(String id) async =>
      {'id': id, 'status': 'pending'};

  @override
  Future<Map<String, dynamic>> fetchWorkOrders(
          {String status = 'open', int limit = 30, int offset = 0}) async =>
      {
        'work_orders': [
          for (final (n, st) in const [
            (3, 'pending_diagnosis'),
            (2, 'in_progress'),
            (1, 'ready'),
          ])
            {
              'id': 'wo-$n',
              'wo_number': 'WO-261215-000$n',
              'status': st,
              'customer_name': n == 1
                  ? 'Raden Ahmad Firdaus Pratama Wijaya'
                  : 'Budi Santoso $n',
              'device_label': 'Asus VivoBook X441UA i5 generasi ke-7',
              'estimate_min': '100000',
              'estimate_max': '350000',
              'total_amount': st == 'pending_diagnosis' ? '0' : '250000',
            },
        ],
      };
}

ErpProfile get _profile => const ErpProfile(
      employeeId: 'emp-1',
      employeeCode: 'EK-001',
      fullName: 'Alul Saputra',
      email: 'alul@ekalliptus.com',
      username: 'alul',
      roleCode: 'owner',
      roleName: 'Owner',
      permissions: {
        'finance:view',
        'finance:create',
        'attendance:view',
        'payroll:view'
      },
      kpis: ErpKpis(
        totalCashBalance: '0',
        lowStockAlerts: 0,
        pendingAttendanceApprovals: 0,
        draftPayrollRuns: 0,
      ),
    );

/// Android draws these screens in Roboto, so every family of the theme is drawn with it here.
Future<void> _loadFonts(WidgetTester tester) async {
  await tester.runAsync(() async {
    const dir = 'C:/dev/flutter/bin/cache/artifacts/material_fonts';
    Future<ByteData> font(String file) async =>
        ByteData.sublistView(File('$dir/$file').readAsBytesSync());
    for (final family in ['Inter', 'Plus Jakarta Sans', 'JetBrains Mono']) {
      await (FontLoader(family)
            ..addFont(font('roboto-regular.ttf'))
            ..addFont(font('roboto-medium.ttf'))
            ..addFont(font('roboto-bold.ttf'))
            ..addFont(font('roboto-black.ttf')))
          .load();
    }
    await (FontLoader('MaterialIcons')
          ..addFont(font('materialicons-regular.otf')))
        .load();
  });
}

/// A small phone (360 by 640) and a common one (412 by 915), each with a status bar above and
/// gesture navigation below.
Future<void> _pump(
    WidgetTester tester, Size size, Brightness brightness) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = size;
  tester.view.padding = const FakeViewPadding(top: 32, bottom: 24);
  tester.view.viewPadding = const FakeViewPadding(top: 32, bottom: 24);
  addTearDown(tester.view.reset);
  await tester.pumpWidget(ProviderScope(
    overrides: [
      apiClientProvider.overrideWithValue(_Api()),
      appUpdateServiceProvider.overrideWithValue(_Updates()),
      pendingOfflineCountProvider.overrideWith((ref) async => 0),
      pendingPrintApprovalCountProvider.overrideWith((ref) async => 0),
      unreadNotificationsProvider.overrideWith(_NoUnread.new),
    ],
    child: RepaintBoundary(
      // A new tree every time, so a sheet left open by the scene before is really gone.
      key: UniqueKey(),
      child: MaterialApp(
        debugShowCheckedModeBanner: false,
        theme: AppTheme.build(brightness),
        home: FloatingNavShell(
          profile: _profile,
          currentLocation: '/finance',
          // As the finance screen does: room under the register, so the cart bar sits above the dock.
          child: Builder(
            builder: (context) => Padding(
              padding: EdgeInsets.only(
                  bottom: FloatingNavShell.dockClearance(context)),
              child: const Scaffold(
                body:
                    PosRegisterScreen(canCreate: true, canManageCatalog: true),
              ),
            ),
          ),
        ),
      ),
    ),
  ));
  await _settle(tester);
}

Future<void> _settle(WidgetTester tester) async {
  for (var i = 0; i < 8; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

Future<void> _shot(WidgetTester tester, String path) async {
  await tester.runAsync(() async {
    final boundary = tester.firstRenderObject<RenderRepaintBoundary>(
        find.byType(RepaintBoundary).first);
    final image = await boundary.toImage(pixelRatio: 2);
    final bytes = await image.toByteData(format: ui.ImageByteFormat.png);
    File(path).writeAsBytesSync(bytes!.buffer.asUint8List());
  });
}

/// Puts the keyboard job on the cart with the option that costs Rp 100.000 more, panel open.
Future<void> _openCartPanel(WidgetTester tester) async {
  await tester.tap(find.text('Ganti Keyboard'));
  await _settle(tester);
  await tester.tap(find.byKey(const ValueKey('option-o-screwed')));
  await _settle(tester);
  await tester.tap(find.byKey(const ValueKey('service-add')));
  await _settle(tester);
  await tester.tap(find.byType(PosCartBar));
  await _settle(tester);
}

final _scenes = <String, Future<void> Function(WidgetTester)>{
  'service-sheet': (tester) async {
    await tester.tap(find.text('Ganti Keyboard'));
    await _settle(tester);
  },
  'cart-panel': _openCartPanel,
  'intake-pay': (tester) async {
    await _openCartPanel(tester);
    await tester.tap(find.text('Tunai'));
    await _settle(tester);
  },
  'intake-diagnosis': (tester) async {
    await tester.tap(find.text('Ganti Keyboard'));
    await _settle(tester);
    await tester.tap(find.byKey(const ValueKey('diagnosis')));
    await _settle(tester);
  },
  'work-orders': (tester) async {
    await tester.tap(find.byKey(const ValueKey('open-work-orders')));
    await _settle(tester);
  },
  'pay-qris-manual': (tester) async {
    _Api.autoMatch = false;
    await tester.tap(find.text('Aksesoris Laptop Nomor 1'));
    await _settle(tester);
    await tester.tap(find.byType(PosCartBar));
    await _settle(tester);
    await tester.tap(find.text('QRIS'));
    await _settle(tester);
    _Api.autoMatch = true;
  },
  'pay-qris': (tester) async {
    await tester.tap(find.text('Aksesoris Laptop Nomor 1'));
    await _settle(tester);
    await tester.tap(find.byType(PosCartBar));
    await _settle(tester);
    await tester.tap(find.text('QRIS'));
    await _settle(tester);
  },
};

void main() {
  testWidgets('render repair job screens', (tester) async {
    final out = Directory(_dir)..createSync(recursive: true);
    await _loadFonts(tester);
    for (final size in const [Size(360, 640), Size(412, 915)]) {
      for (final brightness in Brightness.values) {
        for (final scene in _scenes.entries) {
          await _pump(tester, size, brightness);
          await scene.value(tester);
          await _shot(
              tester,
              '${out.path}${Platform.pathSeparator}'
              '${scene.key}-${size.width.toInt()}x${size.height.toInt()}'
              '-${brightness.name}.png');
        }
      }
    }
  }, skip: _dir.isEmpty, timeout: const Timeout(Duration(minutes: 10)));
}
