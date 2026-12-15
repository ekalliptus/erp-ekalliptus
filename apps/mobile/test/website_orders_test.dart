import 'dart:async';
import 'dart:convert';

import 'package:dio/dio.dart';
import 'package:ekalliptus_erp_mobile/core/auth/auth_service.dart';
import 'package:ekalliptus_erp_mobile/core/network/api_client.dart';
import 'package:ekalliptus_erp_mobile/core/providers/app_providers.dart';
import 'package:ekalliptus_erp_mobile/core/rbac/rbac_state.dart';
import 'package:ekalliptus_erp_mobile/core/theme/eucalyptus_theme.dart';
import 'package:ekalliptus_erp_mobile/core/updates/app_update_service.dart';
import 'package:ekalliptus_erp_mobile/features/common/shimmer_skeleton.dart';
import 'package:ekalliptus_erp_mobile/features/printer/printer_providers.dart';
import 'package:ekalliptus_erp_mobile/features/shell/floating_nav_shell.dart';
import 'package:ekalliptus_erp_mobile/features/website_orders/website_orders_screen.dart';
import 'package:ekalliptus_erp_mobile/router/app_router.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/date_symbol_data_local.dart';

/// Pesanan dari formulir website; makin kecil [n], makin baru.
Map<String, dynamic> _order(int n,
        {String service = 'website', String whatsapp = '6281234567890'}) =>
    {
      'id': '00000000-0000-4000-8000-${n.toString().padLeft(12, '0')}',
      'customer_name': 'Pelanggan $n',
      'whatsapp': whatsapp,
      'description': 'Butuh landing page untuk usaha ke-$n.',
      'service_type': service,
      'created_at': DateTime.utc(2026, 12, 14, 2, 30)
          .subtract(Duration(minutes: n))
          .toIso8601String(),
    };

Map<String, dynamic> _page(Iterable<int> ns, {required bool hasMore}) => {
      'orders': [for (final n in ns) _order(n)],
      'has_more': hasMore,
    };

typedef _Handler = Future<Map<String, dynamic>> Function(int limit, int offset);

class _OrdersApi extends ApiClient {
  _OrdersApi(this.handler) : super(auth: AuthService());

  _Handler handler;
  final calls = <(int, int)>[];

  @override
  Future<Map<String, dynamic>> fetchWebsiteOrders(
      {int limit = 30, int offset = 0}) {
    calls.add((limit, offset));
    return handler(limit, offset);
  }
}

class _Updates extends AppUpdateService {
  _Updates() : super(_OrdersApi((_, __) async => const {}));

  bool opens = true;
  final opened = <String>[];

  @override
  Future<AppVersionCheckResult> checkForUpdate() async =>
      const AppVersionCheckResult(
        platform: 'android',
        currentVersion: '1.3.7',
        currentBuild: 11,
        hasUpdate: false,
        latest: null,
        pendingReleases: [],
        releases: [],
      );

  @override
  Future<bool> openUpdateUrl(String url) async {
    opened.add(url);
    return opens;
  }
}

class _NoUnread extends UnreadNotificationsController {
  @override
  Future<int> build() async => 0;
}

ErpProfile _profile(String role) => ErpProfile(
      employeeId: 'emp-$role',
      employeeCode: 'EK-001',
      fullName: 'Alul Saputra',
      email: 'alul@ekalliptus.com',
      username: 'alul',
      roleCode: role,
      roleName: role == 'owner' ? 'Owner' : 'Finance',
      permissions: const {
        'finance:view',
        'finance:create',
        'attendance:view',
        'payroll:view'
      },
      kpis: const ErpKpis(
        totalCashBalance: '0',
        lowStockAlerts: 0,
        pendingAttendanceApprovals: 0,
        draftPayrollRuns: 0,
      ),
    );

final _owner = _profile('owner');
final _dock = find.byKey(const ValueKey('floating-nav-dock'));

List<Override> _overrides(_OrdersApi api, _Updates updates) => [
      apiClientProvider.overrideWithValue(api),
      appUpdateServiceProvider.overrideWithValue(updates),
      pendingOfflineCountProvider.overrideWith((ref) async => 0),
      pendingPrintApprovalCountProvider.overrideWith((ref) async => 0),
      unreadNotificationsProvider.overrideWith(_NoUnread.new),
    ];

void _phone(WidgetTester tester, Size size) {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = size;
  tester.view.padding = const FakeViewPadding(top: 32, bottom: 24);
  tester.view.viewPadding = const FakeViewPadding(top: 32, bottom: 24);
  addTearDown(tester.view.reset);
}

Future<void> _settle(WidgetTester tester) async {
  for (var i = 0; i < 8; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

/// The screen as the owner sees it: inside the real shell, under the floating dock.
Future<void> _pumpInShell(
  WidgetTester tester,
  _OrdersApi api, {
  _Updates? updates,
  ErpProfile? profile,
  Size size = const Size(412, 915),
  Brightness brightness = Brightness.light,
}) async {
  _phone(tester, size);
  final who = profile ?? _owner;
  await tester.pumpWidget(
    ProviderScope(
      overrides: _overrides(api, updates ?? _Updates()),
      child: MaterialApp(
        theme: AppTheme.build(brightness),
        home: FloatingNavShell(
          profile: who,
          currentLocation: websiteOrdersRoute,
          child: WebsiteOrdersScreen(profile: who),
        ),
      ),
    ),
  );
  await _settle(tester);
}

Finder get _list => find
    .descendant(
        of: find.byType(WebsiteOrdersScreen), matching: find.byType(Scrollable))
    .first;

Finder _button(String label) => find.ancestor(
      of: find.text(label),
      matching: find.byWidgetPredicate((w) => w is ButtonStyleButton),
    );

Future<void> _scrollToEnd(WidgetTester tester) async {
  for (var i = 0; i < 6; i++) {
    final position = tester.state<ScrollableState>(_list).position;
    position.jumpTo(position.maxScrollExtent);
    await tester.pump(const Duration(milliseconds: 100));
  }
}

class _JwtAuth extends AuthService {
  @override
  Future<String?> readStoredJwt() async => 'jwt-test';
}

/// Answers every request locally; nothing leaves the machine.
class _Adapter implements HttpClientAdapter {
  final requests = <RequestOptions>[];

  @override
  Future<ResponseBody> fetch(
    RequestOptions options,
    Stream<Uint8List>? requestStream,
    Future<void>? cancelFuture,
  ) async {
    requests.add(options);
    return ResponseBody.fromString(
      jsonEncode(_page([1], hasMore: true)),
      200,
      headers: {
        Headers.contentTypeHeader: [Headers.jsonContentType],
      },
    );
  }

  @override
  void close({bool force = false}) {}
}

void main() {
  setUpAll(() async {
    await initializeDateFormatting('id_ID');
  });

  group('Website order model', () {
    test('parses an order and names its service', () {
      final order = WebsiteOrder.fromJson(_order(1, service: 'mobile'));
      expect(order.id, '00000000-0000-4000-8000-000000000001');
      expect(order.customerName, 'Pelanggan 1');
      expect(order.whatsapp, '6281234567890');
      expect(order.description, 'Butuh landing page untuk usaha ke-1.');
      expect(order.serviceLabel, 'Aplikasi Mobile');
      expect(order.createdAt, DateTime.utc(2026, 12, 14, 2, 29));
      expect(WebsiteOrder.fromJson(_order(1)).serviceLabel, 'Website');
      expect(
          WebsiteOrder.fromJson(_order(1, service: 'maintenance')).serviceLabel,
          'Maintenance');
    });

    test('shows time in WIB whatever the device zone or input offset', () {
      expect(formatWibDateTime(DateTime.parse('2026-12-14T02:30:00Z')),
          '14 Des 2026, 09:30 WIB');
      expect(formatWibDateTime(DateTime.parse('2026-12-14T18:45:00.000Z')),
          '15 Des 2026, 01:45 WIB');
      expect(formatWibDateTime(DateTime.parse('2026-12-14T09:30:00+07:00')),
          '14 Des 2026, 09:30 WIB');
    });

    test('builds a wa.me link only from a plain international number', () {
      expect(whatsappChatUri('6281234567890').toString(),
          'https://wa.me/6281234567890');
      for (final bad in [
        '',
        '0812',
        '+6281234567890',
        '62 812 3456',
        '62812abc4567',
        '6281234567890123456'
      ]) {
        expect(whatsappChatUri(bad), isNull, reason: bad);
      }
    });
  });

  test('ApiClient asks the server for one page of website orders', () async {
    final adapter = _Adapter();
    final api = ApiClient(
      auth: _JwtAuth(),
      dio: Dio(BaseOptions(baseUrl: 'http://api.test'))
        ..httpClientAdapter = adapter,
    );

    final first = await api.fetchWebsiteOrders();
    await api.fetchWebsiteOrders(offset: 30);

    expect(first['has_more'], isTrue);
    expect(adapter.requests.map((r) => r.method), ['GET', 'GET']);
    expect(adapter.requests.map((r) => r.uri.path),
        ['/api/website-orders', '/api/website-orders']);
    expect(adapter.requests.first.uri.queryParameters,
        {'limit': '30', 'offset': '0'});
    expect(adapter.requests.last.uri.queryParameters,
        {'limit': '30', 'offset': '30'});
    expect(adapter.requests.first.headers['Authorization'], 'Bearer jwt-test');
  });

  group('Pesanan Website screen', () {
    for (final (label, size) in const [
      ('360x640', Size(360, 640)),
      ('412x915', Size(412, 915)),
    ]) {
      for (final brightness in Brightness.values) {
        final mode = brightness.name;
        testWidgets(
            'owner reads the newest orders and pages on above the dock on $label $mode',
            (tester) async {
          final api = _OrdersApi((limit, offset) async => offset == 0
              ? _page(List.generate(30, (i) => i + 1), hasMore: true)
              : _page([31, 32], hasMore: false));
          await _pumpInShell(tester, api, size: size, brightness: brightness);

          expect(api.calls, [(30, 0)]);
          expect(find.text('Pesanan Website'), findsOneWidget);
          expect(find.text('Pelanggan 1'), findsOneWidget);
          expect(find.text('Website · 14 Des 2026, 09:29 WIB'), findsOneWidget);
          expect(find.text('Butuh landing page untuk usaha ke-1.'),
              findsOneWidget);
          expect(find.text('+6281234567890'), findsWidgets);

          await tester.scrollUntilVisible(find.text('Muat lebih banyak'), 400,
              scrollable: _list);
          await _scrollToEnd(tester);
          expect(tester.getRect(find.text('Muat lebih banyak')).bottom,
              lessThanOrEqualTo(tester.getRect(_dock).top),
              reason: 'the dock covers the load-more button');

          WidgetController.hitTestWarningShouldBeFatal = true;
          addTearDown(
              () => WidgetController.hitTestWarningShouldBeFatal = false);
          await tester.tap(find.text('Muat lebih banyak'));
          await _settle(tester);

          expect(api.calls, [(30, 0), (30, 30)]);
          await _scrollToEnd(tester);
          expect(find.text('Pelanggan 32'), findsOneWidget);
          expect(find.text('Muat lebih banyak'), findsNothing);
          expect(tester.takeException(), isNull);
        });
      }
    }

    testWidgets('shows a skeleton while the first page loads', (tester) async {
      final pending = Completer<Map<String, dynamic>>();
      await _pumpInShell(tester, _OrdersApi((_, __) => pending.future));

      expect(find.byType(SkeletonBox), findsWidgets);
      expect(find.text('Pelanggan 1'), findsNothing);

      pending.complete(_page([1], hasMore: false));
      await _settle(tester);
      expect(find.byType(SkeletonBox), findsNothing);
      expect(find.text('Pelanggan 1'), findsOneWidget);
    });

    testWidgets('says so when the website has no orders yet', (tester) async {
      await _pumpInShell(
          tester, _OrdersApi((_, __) async => _page([], hasMore: false)));

      expect(find.text('Belum ada pesanan website'), findsOneWidget);
      expect(find.text('Muat lebih banyak'), findsNothing);
    });

    testWidgets('shows the error and retries', (tester) async {
      var fail = true;
      final api = _OrdersApi((_, __) async {
        if (fail) {
          throw const ApiException('Server sedang sibuk.', statusCode: 503);
        }
        return _page([1], hasMore: false);
      });
      await _pumpInShell(tester, api);

      expect(find.text('Server sedang sibuk.'), findsOneWidget);
      fail = false;
      await tester.tap(find.text('Coba Lagi'));
      await _settle(tester);

      expect(api.calls, [(30, 0), (30, 0)]);
      expect(find.text('Pelanggan 1'), findsOneWidget);
      expect(find.text('Server sedang sibuk.'), findsNothing);
    });

    testWidgets('refresh reloads the first page instead of appending',
        (tester) async {
      final api = _OrdersApi((_, __) async => _page([1, 2], hasMore: false));
      await _pumpInShell(tester, api);
      expect(find.byType(RefreshIndicator), findsOneWidget,
          reason: 'pull to refresh');

      api.handler = (_, __) async => _page([7], hasMore: false);
      await tester.tap(find.byTooltip('Muat ulang'));
      await _settle(tester);

      expect(api.calls, [(30, 0), (30, 0)]);
      expect(find.text('Pelanggan 7'), findsOneWidget);
      expect(find.text('Pelanggan 1'), findsNothing);
    });

    testWidgets('WhatsApp opens wa.me, or copies the number when it cannot',
        (tester) async {
      String? copied;
      tester.binding.defaultBinaryMessenger
          .setMockMethodCallHandler(SystemChannels.platform, (call) async {
        if (call.method == 'Clipboard.setData') {
          copied = (call.arguments as Map)['text'] as String?;
        }
        return null;
      });
      addTearDown(() => tester.binding.defaultBinaryMessenger
          .setMockMethodCallHandler(SystemChannels.platform, null));

      final updates = _Updates();
      await _pumpInShell(
        tester,
        _OrdersApi((_, __) async => {
              'orders': [_order(1), _order(2, whatsapp: '0812-abc')],
              'has_more': false,
            }),
        updates: updates,
      );

      final buttons = _button('WhatsApp');
      expect(buttons, findsNWidgets(2));
      expect(tester.widget<ButtonStyleButton>(buttons.last).onPressed, isNull,
          reason: 'a number that is not plain digits must not become a link');

      await tester.tap(buttons.first);
      await _settle(tester);
      expect(updates.opened, ['https://wa.me/6281234567890']);
      expect(copied, isNull);

      updates.opens = false;
      await tester.tap(buttons.first);
      await _settle(tester);
      expect(copied, '+6281234567890');
      expect(find.textContaining('disalin'), findsOneWidget);
    });

    testWidgets('is closed to everyone but the owner', (tester) async {
      final api = _OrdersApi((_, __) async => _page([1], hasMore: false));
      await _pumpInShell(tester, api, profile: _profile('finance'));

      expect(find.text('Khusus Role Owner'), findsOneWidget);
      expect(find.text('Pelanggan 1'), findsNothing);
      expect(api.calls, isEmpty);
    });
  });

  group('Quick action entry', () {
    for (final role in ['owner', 'finance']) {
      testWidgets(
          'Pesanan Website is ${role == 'owner' ? 'offered to' : 'hidden from'} $role',
          (tester) async {
        _phone(tester, const Size(412, 915));
        final profile = _profile(role);
        await tester.pumpWidget(
          ProviderScope(
            overrides:
                _overrides(_OrdersApi((_, __) async => const {}), _Updates()),
            child: MaterialApp(
              theme: AppTheme.build(Brightness.light),
              home: FloatingNavShell(
                profile: profile,
                currentLocation: '/dashboard',
                child: const SizedBox.expand(),
              ),
            ),
          ),
        );
        await _settle(tester);

        await tester.tap(find.byTooltip('Aksi Cepat & Modul Lainnya').first);
        await _settle(tester);
        expect(find.text('Aksi Cepat & Modul'), findsOneWidget);
        expect(find.text('Pesanan Website'),
            role == 'owner' ? findsOneWidget : findsNothing);
      });
    }

    testWidgets(
        'owner opens Pesanan Website through the real router and comes back',
        (tester) async {
      _phone(tester, const Size(412, 915));
      final api = _OrdersApi((_, __) async => _page([1], hasMore: false));
      final container = ProviderContainer(overrides: [
        ..._overrides(api, _Updates()),
        sessionProfileProvider.overrideWith((ref) async => _owner),
      ]);
      addTearDown(container.dispose);
      final router = container.read(routerProvider)..go('/dashboard');

      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp.router(
            theme: AppTheme.build(Brightness.light),
            routerConfig: router,
          ),
        ),
      );
      await _settle(tester);
      expect(find.text('Halo, Alul'), findsOneWidget);

      await tester.tap(find.byTooltip('Aksi Cepat & Modul Lainnya').first);
      await _settle(tester);
      await tester.tap(find.text('Pesanan Website'));
      await _settle(tester);

      expect(router.state.uri.path, websiteOrdersRoute);
      expect(find.byType(WebsiteOrdersScreen), findsOneWidget);
      expect(find.text('Pelanggan 1'), findsOneWidget);
      expect(_dock, findsOneWidget, reason: 'the page lives inside the shell');

      await tester.tap(find.byTooltip('Kembali'));
      await _settle(tester);
      expect(router.state.uri.path, '/dashboard');
      expect(find.byType(WebsiteOrdersScreen), findsNothing);
      expect(tester.takeException(), isNull);
    });
  });
}
