import 'package:ekalliptus_erp_mobile/core/auth/auth_service.dart';
import 'package:ekalliptus_erp_mobile/core/network/api_client.dart';
import 'package:ekalliptus_erp_mobile/core/providers/app_providers.dart';
import 'package:ekalliptus_erp_mobile/core/rbac/rbac_state.dart';
import 'package:ekalliptus_erp_mobile/core/theme/eucalyptus_theme.dart';
import 'package:ekalliptus_erp_mobile/core/updates/app_update_service.dart';
import 'package:ekalliptus_erp_mobile/features/printer/printer_maintenance.dart';
import 'package:ekalliptus_erp_mobile/features/printer/printer_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/date_symbol_data_local.dart';

const _allActions = [
  'clean_1',
  'clean_2',
  'clean_3',
  'verify_page',
  'quality_report',
  'align',
  'status_report',
  'paper_feed_clean',
  'smear_clean',
];

const _device = {
  'id': 'dev-1',
  'device_name': 'HP Smart Tank 583 Kasir',
  'model': 'HP Smart Tank 580-590 series',
  'is_active': true,
  'is_online': true,
  'printer_state': 'idle',
  'openwa_status': 'disconnected',
  'ink_levels': <Map<String, dynamic>>[],
};

const _summary = {'pending_approval': 0, 'queued': 0, 'printing': 0, 'printed': 0, 'failed': 0};

/// A fake API that answers the printer screen and records the maintenance requests it receives.
class _MaintenanceApiClient extends ApiClient {
  _MaintenanceApiClient({this.overview}) : super(auth: AuthService());

  Map<String, dynamic>? overview;
  final requested = <Map<String, dynamic>>[];

  @override
  Future<Map<String, dynamic>> fetchPrintDevices() async => {'devices': [_device]};

  @override
  Future<Map<String, dynamic>> fetchPrintPricing() async => {'pricing_rules': []};

  @override
  Future<Map<String, dynamic>> fetchPrintJobs({
    String? status,
    String? source,
    String? query,
    int limit = 60,
  }) async => {'jobs': [], 'summary': _summary};

  @override
  Future<Map<String, dynamic>> fetchPrintDeviceMaintenance(String id) async =>
      overview ??
      {
        'actions': _allActions,
        'available': true,
        'busy': false,
        'history': [
          {
            'id': 'run-1',
            'action': 'clean_1',
            'status': 'succeeded',
            'requested_by_name': 'Pemilik Toko',
            'requested_at': '2026-12-11T13:57:53.530Z',
            'started_at': '2026-12-11T13:57:54.000Z',
            'finished_at': '2026-12-11T13:57:58.000Z',
            'message': null,
          },
        ],
      };

  @override
  Future<Map<String, dynamic>> requestPrintDeviceMaintenance(
    String id,
    Map<String, dynamic> body,
  ) async {
    requested.add(body);
    return {
      'run': {'id': body['request_id'], 'action': body['action'], 'status': 'queued'},
    };
  }
}

ErpProfile _profile(Set<String> permissions) => ErpProfile(
  employeeId: 'emp-1',
  employeeCode: 'EK-001',
  fullName: 'Penguji',
  email: 'u@example.test',
  username: 'tester',
  roleCode: permissions.contains('printer:maintain') ? 'owner' : 'staff',
  roleName: 'Role',
  permissions: permissions,
  kpis: const ErpKpis(
    totalCashBalance: '0',
    lowStockAlerts: 0,
    pendingAttendanceApprovals: 0,
    draftPayrollRuns: 0,
  ),
);

Widget _app(_MaintenanceApiClient client, Set<String> permissions) => ProviderScope(
  overrides: [
    apiClientProvider.overrideWithValue(client),
    appUpdateServiceProvider.overrideWithValue(AppUpdateService(client)),
  ],
  child: MaterialApp(
    theme: AppTheme.build(Brightness.light),
    home: Scaffold(body: PrinterScreen(profile: _profile(permissions))),
  ),
);

/// The tab refreshes itself on a timer, so the frames never settle; time is advanced by hand instead.
Future<void> _settle(WidgetTester tester) async {
  for (var i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 150));
  }
}

Future<_MaintenanceApiClient> _openMaintenanceTab(
  WidgetTester tester, {
  Set<String> permissions = const {'printer:view', 'printer:maintain'},
  Map<String, dynamic>? overview,
}) async {
  final client = _MaintenanceApiClient(overview: overview);
  await tester.pumpWidget(_app(client, permissions));
  await _settle(tester);
  await tester.tap(find.text('Perawatan'));
  await _settle(tester);
  return client;
}

void main() {
  setUpAll(() async {
    // Dates in the history are formatted in Indonesian, which needs its locale data.
    await initializeDateFormatting('id_ID');
  });

  test('gives every maintenance action an Indonesian label and a note', () {
    expect(maintenanceActions.length, 9);
    for (final action in maintenanceActions) {
      expect(maintenanceActionLabel(action), isNot(contains('clean')));
      expect(maintenanceActionNote(action), isNotEmpty);
    }
    expect(maintenanceActionLabel('clean_1'), contains('nozzle'));
    expect(maintenanceStatusLabel(MaintenanceStatus.needsScan), 'Menunggu pindai');
    expect(maintenanceStatusLabel(MaintenanceStatus.unknown), 'Tidak diketahui');
    // Every action is listed under exactly one heading.
    final grouped = maintenanceGroups.expand((group) => group.actions).toList()..sort();
    expect(grouped, [...maintenanceActions]..sort());
  });

  test('explains why an action is unavailable instead of leaving a dead button', () {
    String? reason({
      bool available = true,
      bool busy = false,
      bool supported = true,
      bool canMaintain = true,
    }) => maintenanceDisabledReason(
      available: available,
      busy: busy,
      supported: supported,
      canMaintain: canMaintain,
    );

    expect(reason(), isNull);
    expect(reason(canMaintain: false), contains('izin'));
    expect(reason(supported: false), contains('tidak mendukung'));
    expect(reason(busy: true), contains('berjalan'));
    expect(reason(available: false), contains('offline'));
    // Not having permission outranks every other reason.
    expect(reason(available: false, busy: true, canMaintain: false), contains('izin'));
  });

  test('reads the overview and keeps the action order the server sent', () {
    final overview = PrintMaintenanceOverview.fromJson({
      'actions': ['quality_report', 'clean_1'],
      'available': false,
      'busy': true,
      'history': [
        {
          'id': 'a',
          'action': 'clean_1',
          'status': 'needs_scan',
          'requested_by_name': null,
          'requested_at': '2026-12-11T13:57:53.530Z',
        },
      ],
    });
    expect(overview.actions, ['quality_report', 'clean_1']);
    expect(overview.available, isFalse);
    expect(overview.busy, isTrue);
    expect(overview.history.single.status, MaintenanceStatus.needsScan);
    expect(overview.history.single.message, isNull);
    expect(overview.history.single.requestedAt, '2026-12-11T13:57:53.530Z');
  });

  testWidgets('shows the actions, asks for confirmation, then sends one request', (tester) async {
    final client = await _openMaintenanceTab(tester);

    // The name appears once in the action list and once in the history.
    expect(find.text('Bersihkan nozzle (tingkat 1)'), findsNWidgets(2));
    expect(find.text('Riwayat perawatan'), findsOneWidget);

    // Nothing is sent before the user confirms.
    final cleanTile = find.ancestor(
      of: find.text('Bersihkan nozzle (tingkat 1)').first,
      matching: find.byType(Column),
    ).first;
    final cleanButton = find.descendant(
      of: cleanTile,
      matching: find.widgetWithText(FilledButton, 'Jalankan'),
    );
    await tester.scrollUntilVisible(
      cleanButton,
      200,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.pump(const Duration(milliseconds: 300));
    expect(
      tester.widget<FilledButton>(cleanButton).onPressed,
      isNotNull,
      reason: 'an idle printer with permission must let the user start cleaning',
    );
    await tester.tap(cleanButton);
    await _settle(tester);
    expect(client.requested, isEmpty);
    expect(find.textContaining('Pastikan printer menyala'), findsOneWidget);

    await tester.tap(find.text('Ya, jalankan'));
    await _settle(tester);

    expect(client.requested, hasLength(1));
    expect(client.requested.single['action'], 'clean_1');
    expect(client.requested.single['request_id'], matches(RegExp(r'^[0-9a-f-]{36}$')));
  });

  testWidgets('a user without permission sees the history but cannot run anything', (tester) async {
    await _openMaintenanceTab(tester, permissions: {'printer:view'});
    expect(find.text('Riwayat perawatan'), findsOneWidget);
    expect(find.textContaining('tidak memiliki izin'), findsOneWidget);
    expect(find.widgetWithText(FilledButton, 'Jalankan'), findsNothing);
  });

  testWidgets('a busy printer says so and switches the buttons off', (tester) async {
    final client = await _openMaintenanceTab(
      tester,
      overview: {'actions': _allActions, 'available': false, 'busy': true, 'history': <Object>[]},
    );

    expect(find.textContaining('sedang menjalankan perawatan'), findsOneWidget);
    final button = tester.widget<FilledButton>(
      find.widgetWithText(FilledButton, 'Jalankan').first,
    );
    expect(button.onPressed, isNull);
    expect(client.requested, isEmpty);
  });
}
