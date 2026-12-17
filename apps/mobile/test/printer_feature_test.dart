import 'dart:convert';
import 'package:crypto/crypto.dart';
import 'package:ekalliptus_erp_mobile/core/auth/auth_service.dart';
import 'package:ekalliptus_erp_mobile/core/network/api_client.dart';
import 'package:ekalliptus_erp_mobile/core/providers/app_providers.dart';
import 'package:ekalliptus_erp_mobile/core/rbac/rbac_state.dart';
import 'package:ekalliptus_erp_mobile/core/security/biometric_guard.dart';
import 'package:ekalliptus_erp_mobile/core/theme/eucalyptus_theme.dart';
import 'package:ekalliptus_erp_mobile/core/updates/app_update_service.dart';
import 'package:ekalliptus_erp_mobile/features/printer/printer_models.dart';
import 'package:ekalliptus_erp_mobile/features/printer/printer_providers.dart';
import 'package:ekalliptus_erp_mobile/features/printer/printer_repository.dart';
import 'package:ekalliptus_erp_mobile/features/printer/printer_screen.dart';
import 'package:ekalliptus_erp_mobile/features/printer/qr_matrix_widget.dart';
import 'package:ekalliptus_erp_mobile/features/shell/floating_nav_shell.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/date_symbol_data_local.dart';

class _FakePrinterApiClient extends ApiClient {
  final Map<String, dynamic> deviceCapabilities;
  final List<({String id, Map<String, dynamic> body})> wifiActions = [];

  _FakePrinterApiClient({
    this.deviceCapabilities = const <String, dynamic>{},
  }) : super(auth: AuthService());

  @override
  Future<Map<String, dynamic>> fetchPrintDevices() async {
    return {
      'devices': [
        {
          'id': 'dev-1',
          'device_name': 'HP Smart Tank 583 Kasir',
          'host': '192.168.0.8',
          'mdns_host': 'HP48EA6283D5C2.local',
          'model': 'HP Smart Tank 580-590 series',
          'is_active': true,
          'is_online': true,
          'printer_state': 'idle',
          'printer_state_reasons': ['media-empty-report'],
          'openwa_status': 'qr_required',
          'openwa_qr_code': '2@TEST_QR_PAYLOAD_EKALLIPTUS',
          'openwa_link_code': '87654321',
          'capabilities': deviceCapabilities,
          'ink_levels': [
            {'name': 'Cyan', 'level': 88, 'color': '#00FFFF'},
            {'name': 'Black', 'level': 92, 'color': '#000000'},
          ],
        },
      ],
    };
  }

  @override
  Future<Map<String, dynamic>> sendPrintDeviceWifiAction(
    String id,
    Map<String, dynamic> body,
  ) async {
    wifiActions.add((id: id, body: Map<String, dynamic>.from(body)));
    final action = body['action']?.toString() ?? 'scan_wifi';
    return {
      'device': {
        'id': id,
        'device_name': 'HP Smart Tank 583 Kasir',
        'host': '192.168.0.8',
        'mdns_host': 'HP48EA6283D5C2.local',
        'model': 'HP Smart Tank 580-590 series',
        'is_active': true,
        'is_online': true,
        'printer_state': 'idle',
        'printer_state_reasons': const <String>[],
        'openwa_status': 'qr_required',
        'capabilities': deviceCapabilities,
        'ink_levels': const <dynamic>[],
        'pending_command': null,
      },
      'queued_command': action,
    };
  }

  @override
  Future<Map<String, dynamic>> fetchPrintPricing() async {
    return {
      'pricing_rules': [
        {
          'id': 'rule-1',
          'paper_size': 'a4',
          'color_mode': 'color',
          'price_per_page': '1500',
          'duplex_discount_per_page': '250',
          'is_active': true,
        },
      ],
    };
  }

  @override
  Future<Map<String, dynamic>> fetchPrintJobs({
    String? status,
    String? source,
    String? query,
    int limit = 60,
  }) async {
    return {
      'jobs': [
        {
          'id': 'job-1',
          'job_code': 'PRT-20261125-ABC123',
          'source': 'whatsapp',
          'customer_name': 'Budi Santoso',
          'customer_phone': '6281999900306',
          'file_name': 'skripsi-bab1.pdf',
          'file_mime': 'application/pdf',
          'file_size_bytes': '102400',
          'file_object_key': 'print-jobs/2026/11/skripsi-bab1.pdf',
          'detected_page_count': 4,
          'paper_size': 'a4',
          'color_mode': 'color',
          'quality': 'normal',
          'copies': 1,
          'orientation': 'auto',
          'fit': 'contain',
          'borderless': false,
          'duplex': false,
          'pages_to_print': 4,
          'unit_price_per_page': '1500',
          'discount_amount': '0',
          'total_price': '6000',
          'status': 'failed',
          'error_message': 'Kertas pada baki printer kosong.',
          'created_at': '2026-11-25T10:00:00.000Z',
        },
      ],
      'summary': {
        'pending_approval': 1,
        'queued': 0,
        'printing': 0,
        'failed': 1,
        'printed_today': 2,
        'revenue_today': '18000',
      },
    };
  }

  @override
  Future<List<dynamic>> fetchFinanceAccounts() async {
    return [
      {'id': 'acc-1', 'name': 'Kas Operasional', 'type': 'cash', 'is_active': true},
    ];
  }
}

ErpProfile _buildProfile(String role, Set<String> perms) {
  return ErpProfile(
    employeeId: 'emp-1',
    employeeCode: 'EK-001',
    fullName: 'Alul Owner',
    email: 'alul@ekalliptus.com',
    username: 'alul',
    roleCode: role,
    roleName: role.toUpperCase(),
    permissions: perms,
    kpis: const ErpKpis(
      totalCashBalance: '0',
      lowStockAlerts: 0,
      pendingAttendanceApprovals: 0,
      draftPayrollRuns: 0,
    ),
  );
}

class _NoPrinterUpdateService extends AppUpdateService {
  _NoPrinterUpdateService() : super(ApiClient(auth: AuthService()));

  @override
  Future<AppVersionCheckResult> checkForUpdate() async =>
      const AppVersionCheckResult(
        platform: 'android',
        currentVersion: '1.3.11',
        currentBuild: 15,
        hasUpdate: false,
        latest: null,
        pendingReleases: [],
        releases: [],
      );
}

class _NoUnreadPrinter extends UnreadNotificationsController {
  @override
  Future<int> build() async => 0;
}

void main() {
  setUpAll(() async {
    await initializeDateFormatting('id_ID', null);
  });

  test('Smart Printer BIGINT parsing & page range calculation', () {
    expect(parseBigIntStrict('9007199254740993'), BigInt.parse('9007199254740993'));
    expect(parsePageRangeCount(null, 5), 5);
    expect(parsePageRangeCount('1-3,5', 10), 4);
    expect(() => parsePageRangeCount('6-7', 5), throwsFormatException);

    final calc = calculatePrintPriceBigInt(
      pages: 4,
      copies: 2,
      pricePerPage: BigInt.from(1500),
      duplex: true,
      duplexDiscountPerPage: BigInt.from(250),
      discountAmount: BigInt.from(500),
    );
    expect(calc.unitPricePerPage, BigInt.from(1250));
    expect(calc.totalPrice, BigInt.from(9500));
  });

  test('Ink marker status distinguishes tank sensors vs cartridge percentages', () {
    expect(isTankPrinterModel('HP Smart Tank 580-590 series'), isTrue);
    expect(isTankPrinterModel('HP LaserJet Pro M404'), isFalse);

    final okTank = describeInkMarker(
      const PrintInkMarker(name: 'cyan ink', level: 88, color: '#00FFFF'),
      isTank: true,
    );
    expect(okTank.displayName, 'Cyan');
    expect(okTank.statusLabel, 'Normal');
    expect(okTank.fillFraction, 1.0);
    expect(okTank.channel, 'cyan');

    final lowTank = describeInkMarker(
      const PrintInkMarker(name: 'magenta ink', level: 12, color: '#FF00FF'),
      isTank: true,
    );
    expect(lowTank.displayName, 'Magenta');
    expect(lowTank.statusLabel, 'Rendah');
    expect(lowTank.tone, 'warning');

    final emptyTank = describeInkMarker(
      const PrintInkMarker(name: 'black ink', level: 2, color: '#000000'),
      isTank: true,
    );
    expect(emptyTank.displayName, 'Black');
    expect(emptyTank.statusLabel, 'Habis');
    expect(emptyTank.tone, 'danger');

    final naTank = describeInkMarker(
      const PrintInkMarker(name: 'yellow ink', level: null, color: '#FFFF00'),
      isTank: true,
    );
    expect(naTank.statusLabel, 'N/A');

    final cartridge = describeInkMarker(
      const PrintInkMarker(name: 'Cyan', level: 88, color: '#00FFFF'),
      isTank: false,
    );
    expect(cartridge.statusLabel, '88%');
  });

  test('Role navigation prioritizes Printer for finance and staff within 4 tabs', () {
    final owner = _buildProfile('owner', {
      'finance:view',
      'inventory:view',
      'payroll:view',
      'rbac:view',
      'printer:view',
    });
    expect(owner.primaryBottomTabs().length, 4);
    expect(owner.overflowDestinations(), contains(ErpDestination.printer));

    final finance = _buildProfile('finance', {
      'finance:view',
      'payroll:view',
      'audit:view',
      'printer:view',
      'printer:update',
      'printer:approve',
    });
    expect(finance.primaryBottomTabs(), contains(ErpDestination.printer));

    final staff = _buildProfile('staff', {
      'attendance:view',
      'attendance:create',
      'inventory:view',
      'payroll:view',
      'printer:view',
      'printer:create',
      'printer:approve',
    });
    expect(staff.primaryBottomTabs(), contains(ErpDestination.printer));
    expect(staff.primaryBottomTabs().length <= 4, isTrue);

    final hr = _buildProfile('hr', {'attendance:view', 'payroll:view', 'rbac:view'});
    expect(hr.primaryBottomTabs(), isNot(contains(ErpDestination.printer)));
    expect(hr.overflowDestinations(), isNot(contains(ErpDestination.printer)));
  });

  test('BiometricGuard.verifySensitiveAccess fails closed when unavailable', () async {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
      const MethodChannel('plugins.flutter.io/local_auth'),
      (call) async {
        if (call.method == 'isDeviceSupported' || call.method == 'deviceSupportsBiometrics') {
          return false;
        }
        if (call.method == 'getAvailableBiometrics') {
          return <String>[];
        }
        return false;
      },
    );
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(const MethodChannel('plugins.flutter.io/local_auth'), null);
    });

    final guard = BiometricGuard();
    final allowed = await guard.verifySensitiveAccess(reason: 'Akses slip gaji');
    expect(allowed, isFalse);
  });

  test('AppUpdateService enforces HTTPS-only URLs and valid SHA-256 metadata', () async {
    final service = AppUpdateService(ApiClient(auth: AuthService()));
    expect(await service.openUpdateUrl('http://my.ekalliptus.com/app.apk'), isFalse);

    final validSha = sha256.convert(utf8.encode('apk-bytes')).toString();
    final release = AppReleaseInfo.fromJson({
      'id': 'rel-1',
      'platform': 'android',
      'version': '1.3.4',
      'build_number': 8,
      'title': 'v1.3.4',
      'changelog': ['Smart Printer Mobile'],
      'download_url': 'http://my.ekalliptus.com/insecure.apk',
      'sha256': validSha,
      'has_apk': true,
      'is_mandatory': false,
      'published_at': '2026-12-08T00:00:00Z',
    });
    expect(release.sha256, validSha);
    await expectLater(
      service.downloadApk(release),
      throwsA(isA<Exception>()),
    );
  });

  testWidgets('PrinterScreen renders hardware alert, queue, pricing tab, and OpenWA QR sheet', (
    tester,
  ) async {
    final profile = _buildProfile('owner', {
      'printer:view',
      'printer:create',
      'printer:update',
      'printer:approve',
      'printer:delete',
      'finance:view',
    });

    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          apiClientProvider.overrideWithValue(_FakePrinterApiClient()),
        ],
        child: MaterialApp(
          theme: AppTheme.build(Brightness.light),
          home: Scaffold(body: PrinterScreen(profile: profile)),
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('HP Smart Tank 583 Kasir'), findsOneWidget);
    expect(find.text('Perlu Cek Printer (idle)'), findsOneWidget);
    expect(find.textContaining('Baki kertas kosong'), findsOneWidget);
    expect(find.text('Cyan'), findsOneWidget);
    expect(find.text('Black'), findsOneWidget);
    expect(find.text('Normal'), findsNWidgets(2));
    expect(find.textContaining('Sensor seri Smart Tank hanya membaca status Normal/Rendah'), findsOneWidget);

    await tester.scrollUntilVisible(
      find.text('PRT-20261125-ABC123 - skripsi-bab1.pdf'),
      200,
      scrollable: find.byType(Scrollable).first,
    );
    expect(find.text('PRT-20261125-ABC123 - skripsi-bab1.pdf'), findsOneWidget);
    expect(find.text('Kertas pada baki printer kosong.'), findsOneWidget);

    await tester.scrollUntilVisible(
      find.text('Tarif (1)'),
      -200,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.tap(find.text('Tarif (1)'));
    await tester.pumpAndSettle();
    expect(find.textContaining('A4 - Warna'), findsOneWidget);

    await tester.tap(find.text('Perangkat (1)'));
    await tester.pumpAndSettle();
    expect(find.text('Tambah Bridge'), findsOneWidget);

    await tester.tap(find.text('WhatsApp'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));

    expect(find.byType(QrMatrixWidget), findsOneWidget);
    expect(find.text('87654321'), findsOneWidget);
  });

  test('PrintDevice parses USB and Wi-Fi connectivity capabilities cleanly', () {
    final device = PrintDevice.fromJson({
      'id': 'dev-usb',
      'device_name': 'HP Smart Tank 583 Kasir',
      'model': 'HP Smart Tank 580-590 series',
      'is_active': true,
      'is_online': true,
      'printer_state': 'idle',
      'openwa_status': 'connected',
      'capabilities': {
        'connection_transport': 'usb_only',
        'usb': {
          'connected': true,
          'device_name': 'HP Smart Tank 580-590 series',
          'port_name': 'USB001',
          'winusb_available': true,
        },
        'wifi': {
          'connected': false,
          'ssid': null,
          'ip': null,
          'networks': [
            {
              'ssid': 'Kantor_5G',
              'signal_percent': 95,
              'security': 'wpa2',
              'band': '5ghz',
              'band_supported': false,
            },
            {
              'ssid': 'Toko_24G',
              'signal_percent': 84,
              'security': 'wpa2',
              'band': '2.4ghz',
              'band_supported': true,
            },
          ],
        },
      },
    });

    final conn = device.connectivity;
    expect(conn.transport, 'usb_only');
    expect(conn.usbConnected, isTrue);
    expect(conn.usbPortName, 'USB001');
    expect(conn.wifiConnected, isFalse);
    expect(conn.wifiNetworks.length, 2);
    expect(conn.wifiNetworks.first.ssid, 'Toko_24G');
    expect(conn.wifiNetworks.first.bandSupported, isTrue);
    expect(conn.wifiNetworks.last.ssid, 'Kantor_5G');
    expect(conn.wifiNetworks.last.bandSupported, isFalse);
  });

  testWidgets(
      'Edit sheet auto-shows Wi-Fi setup controls when printer USB is connected and submits scan/configure commands',
      (tester) async {
    final profile = _buildProfile('owner', {
      'printer:view',
      'printer:create',
      'printer:update',
      'printer:approve',
      'printer:delete',
    });
    final fakeApi = _FakePrinterApiClient(
      deviceCapabilities: {
        'connection_transport': 'usb_only',
        'usb': {
          'connected': true,
          'device_name': 'HP Smart Tank 580-590 series',
          'port_name': 'USB001',
          'winusb_available': true,
        },
        'wifi': {
          'connected': false,
          'networks': [
            {
              'ssid': 'Toko_24G',
              'signal_percent': 84,
              'security': 'wpa2',
              'band': '2.4ghz',
              'band_supported': true,
            },
          ],
        },
      },
    );

    await tester.pumpWidget(
      ProviderScope(
        overrides: [apiClientProvider.overrideWithValue(fakeApi)],
        child: MaterialApp(
          theme: AppTheme.build(Brightness.light),
          home: Scaffold(body: PrinterScreen(profile: profile)),
        ),
      ),
    );
    await tester.pumpAndSettle();

    await tester.tap(find.text('Perangkat (1)'));
    await tester.pumpAndSettle();

    expect(find.text('USB Saja (Wi-Fi Offline)'), findsOneWidget);

    await tester.tap(find.text('Edit'));
    await tester.pumpAndSettle();

    expect(find.text('Scan Wi-Fi'), findsOneWidget);
    expect(find.textContaining('Toko_24G'), findsOneWidget);
    expect(find.text('Hubungkan Wi-Fi'), findsOneWidget);

    await tester.ensureVisible(find.text('Scan Wi-Fi'));
    await tester.tap(find.text('Scan Wi-Fi'));
    await tester.pumpAndSettle();
    expect(fakeApi.wifiActions.any((c) => c.body['action'] == 'scan_wifi'), isTrue);

    await tester.ensureVisible(find.byKey(const ValueKey('printer-wifi-password-input')));
    await tester.enterText(
      find.byKey(const ValueKey('printer-wifi-password-input')),
      'Rahasia2026',
    );
    await tester.pumpAndSettle();

    await tester.ensureVisible(find.text('Hubungkan Wi-Fi'));
    await tester.tap(find.text('Hubungkan Wi-Fi'));
    await tester.pumpAndSettle();

    final cfgCalls = fakeApi.wifiActions.where((c) => c.body['action'] == 'configure_wifi').toList();
    expect(cfgCalls.length, 1);
    expect(cfgCalls.first.body['ssid'], 'Toko_24G');
    expect(cfgCalls.first.body['password'], 'Rahasia2026');
  });

  testWidgets('Edit sheet shows honest USB connect notice when USB is not connected', (
    tester,
  ) async {
    final profile = _buildProfile('owner', {
      'printer:view',
      'printer:update',
    });
    final fakeApi = _FakePrinterApiClient(
      deviceCapabilities: const {
        'connection_transport': 'wifi',
        'usb': {'connected': false},
        'wifi': {'connected': true, 'ssid': 'Toko_24G', 'ip': '172.17.47.174'},
      },
    );

    await tester.pumpWidget(
      ProviderScope(
        overrides: [apiClientProvider.overrideWithValue(fakeApi)],
        child: MaterialApp(
          theme: AppTheme.build(Brightness.light),
          home: Scaffold(body: PrinterScreen(profile: profile)),
        ),
      ),
    );
    await tester.pumpAndSettle();

    await tester.tap(find.text('Perangkat (1)'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Edit'));
    await tester.pumpAndSettle();

    expect(find.text('Hubungkan Wi-Fi'), findsNothing);
    expect(find.textContaining('kabel USB'), findsOneWidget);
  });

  for (final (label, size) in const [
    ('360x640', Size(360, 640)),
    ('412x915', Size(412, 915)),
  ]) {
    testWidgets(
        'PrinterScreen clears FloatingNavShell dock cleanly and opens Edit sheet on $label',
        (tester) async {
      tester.view.devicePixelRatio = 1;
      tester.view.physicalSize = size;
      tester.view.padding = const FakeViewPadding(top: 32, bottom: 24);
      tester.view.viewPadding = const FakeViewPadding(top: 32, bottom: 24);
      addTearDown(tester.view.reset);

      final profile = _buildProfile('owner', {
        'printer:view',
        'printer:create',
        'printer:update',
        'printer:approve',
        'printer:delete',
        'finance:view',
      });
      final fakeApi = _FakePrinterApiClient(
        deviceCapabilities: const {
          'connection_transport': 'usb_only',
          'usb': {'connected': true, 'port_name': 'USB001'},
          'wifi': {'connected': false, 'networks': []},
        },
      );

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            apiClientProvider.overrideWithValue(fakeApi),
            appUpdateServiceProvider.overrideWithValue(_NoPrinterUpdateService()),
            pendingOfflineCountProvider.overrideWith((ref) async => 0),
            pendingPrintApprovalCountProvider.overrideWith((ref) async => 0),
            unreadNotificationsProvider.overrideWith(_NoUnreadPrinter.new),
          ],
          child: MaterialApp(
            theme: AppTheme.build(Brightness.light),
            home: FloatingNavShell(
              profile: profile,
              currentLocation: '/printer',
              child: PrinterScreen(profile: profile),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);

      final dockFinder = find.byKey(const ValueKey('floating-nav-dock'));
      expect(dockFinder, findsOneWidget);
      final dockRect = tester.getRect(dockFinder);

      await tester.tap(find.text('Perangkat (1)'));
      await tester.pumpAndSettle();

      await tester.scrollUntilVisible(
        find.text('Hapus'),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.pumpAndSettle();
      expect(
        tester.getRect(find.text('Hapus')).bottom,
        lessThanOrEqualTo(dockRect.top),
        reason: 'device action buttons must stay above the floating nav dock on $label',
      );

      await tester.tap(find.text('Edit'));
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      expect(find.text('Hubungkan Wi-Fi'), findsOneWidget);
    });
  }
}
