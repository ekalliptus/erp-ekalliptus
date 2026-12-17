import 'package:ekalliptus_erp_mobile/core/auth/auth_service.dart';
import 'package:ekalliptus_erp_mobile/core/network/api_client.dart';
import 'package:ekalliptus_erp_mobile/core/providers/app_providers.dart';
import 'package:ekalliptus_erp_mobile/core/theme/eucalyptus_theme.dart';
import 'package:ekalliptus_erp_mobile/features/pos/pos_intake_sheet.dart';
import 'package:ekalliptus_erp_mobile/features/pos/pos_payment_sheet.dart';
import 'package:ekalliptus_erp_mobile/features/pos/pos_register_screen.dart';
import 'package:ekalliptus_erp_mobile/features/pos/pos_service_sheet.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

/// A stand-in for the ERP API that records the work orders the cashier sends.
class _Api extends ApiClient {
  _Api() : super(auth: AuthService());

  final workOrders = <Map<String, dynamic>>[];
  final receipts = <String>[];
  final invoices = <Map<String, dynamic>>[];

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
            'id': 'svc-1',
            'sku': 'SVC-1',
            'name': 'Ganti Keyboard',
            'unit': 'jasa',
            'item_type': 'service',
            'sell_price': '100000',
            'allow_custom_price': false,
            'base_minutes': 60,
            'difficulty_points': 2,
            'diagnosis_required': true,
            'modifier_groups': [
              {
                'id': 'g-mount',
                'code': 'mount',
                'name': 'Tipe Pemasangan',
                'scope': 'service',
                'selection': 'single',
                'required': true,
                'max_select': null,
                'options': [
                  {
                    'id': 'o-clip',
                    'code': 'clip',
                    'name': 'Klip',
                    'adjustment_type': 'fixed',
                    'amount': '0',
                    'percent_bp': 0,
                    'extra_minutes': 0,
                    'difficulty_points': 0,
                    'is_default': true
                  },
                  {
                    'id': 'o-screwed',
                    'code': 'screwed',
                    'name': 'Tanam Baut',
                    'adjustment_type': 'fixed',
                    'amount': '100000',
                    'percent_bp': 0,
                    'extra_minutes': 60,
                    'difficulty_points': 2,
                    'is_default': false
                  },
                ],
              },
            ],
          },
        ],
      };

  @override
  Future<Map<String, dynamic>> createWorkOrder(
      Map<String, dynamic> body) async {
    workOrders.add(body);
    return {
      'work_order': {'id': 'wo-1', 'wo_number': 'WO-1'},
      'sale': null,
      'low_stock_alerts': []
    };
  }

  @override
  Future<Map<String, dynamic>> invoiceWorkOrder(
      String id, Map<String, dynamic> body) async {
    invoices.add({'id': id, ...body});
    return {
      'work_order': {'id': id},
      'sale': {'id': 'sale-1', 'sale_number': 'POS-1'},
      'low_stock_alerts': []
    };
  }

  /// Status of the one order on the list, moved by [setWorkOrderStatus] as the server would.
  String orderStatus = 'pending_diagnosis';
  final statusChanges = <(String, String, String?)>[];

  @override
  Future<Map<String, dynamic>> setWorkOrderStatus(String id,
      {required String status, String? cancelReason}) async {
    statusChanges.add((id, status, cancelReason));
    orderStatus = status;
    return {
      'work_order': {'id': id, 'status': status}
    };
  }

  @override
  Future<Map<String, dynamic>> fetchWorkOrders(
          {String status = 'open', int limit = 30, int offset = 0}) async =>
      {
        'work_orders': [
          if (status != 'open' ||
              const ['pending_diagnosis', 'in_progress', 'ready']
                  .contains(orderStatus))
            {
              'id': 'wo-9',
              'wo_number': 'WO-9',
              'status': orderStatus,
              'customer_name': 'Budi',
              'device_label': 'Asus X441',
              'estimate_min': '100000',
              'estimate_max': '200000',
              'total_amount': '0',
            },
        ],
      };

  @override
  Future<Map<String, dynamic>> fetchWorkOrder(String id) async => {
        'work_order': {
          'id': id,
          'status': orderStatus,
          'items': [
            {
              'id': 'it-1',
              'line_kind': 'service_labor',
              'inventory_item_id': 'svc-1',
              'item_name': 'Ganti Keyboard',
              'qty': 1,
              'customer_supplied_part': false,
              'technician_note': null,
              'modifiers': [
                {'modifier_option_id': 'o-clip'}
              ]
            },
          ],
        }
      };
}

Future<void> _pumpRegister(WidgetTester tester, _Api api) async {
  await tester.pumpWidget(ProviderScope(
    overrides: [apiClientProvider.overrideWithValue(api)],
    child: MaterialApp(
      theme: AppTheme.build(Brightness.light),
      home: Scaffold(
          body: PosRegisterScreen(
              canCreate: true,
              onSale: (sale) => api.receipts.add(sale['id'].toString()))),
    ),
  ));
  for (var i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

final _payButton = find.descendant(
    of: find.byType(PosPaymentSheet), matching: find.byType(FilledButton));

/// Puts the job on the cart with the option that costs Rp 100.000 more than the base price.
Future<void> _addJob(WidgetTester tester) async {
  await tester.tap(find.text('Ganti Keyboard'));
  await tester.pumpAndSettle();
  expect(find.byType(PosServiceSheet), findsOneWidget);
  await tester.tap(find.byKey(const ValueKey('option-o-screwed')));
  await tester.pumpAndSettle();
  await tester.tap(find.byKey(const ValueKey('service-add')));
  await tester.pumpAndSettle();
}

/// Taps "Tunai" in the cart panel. [cartBar] opens the panel first when only its bar is showing.
Future<void> _openCashPayment(WidgetTester tester,
    {bool cartBar = true}) async {
  if (cartBar) {
    await tester.tap(find.byType(PosCartBar));
    await tester.pumpAndSettle();
  }
  await tester.tap(find.text('Tunai'));
  await tester.pumpAndSettle();
}

Future<void> _fillIntake(WidgetTester tester) async {
  final fields = find.byType(TextFormField);
  await tester.enterText(fields.at(0), 'Budi Santoso');
  await tester.enterText(fields.at(2), 'Asus VivoBook X441');
  await tester.enterText(fields.at(4), 'Beberapa tombol keyboard mati');
  await tester.pump();
  // The form scrolls when it is taller than the screen, as on a phone with the keyboard up.
  await tester.ensureVisible(find.byKey(const ValueKey('intake-submit')));
  await tester.pumpAndSettle();
  await tester.tap(find.byKey(const ValueKey('intake-submit')));
  await tester.pumpAndSettle();
}

void main() {
  testWidgets(
      'a job is priced by its options, and charged as a work order after asking about the unit',
      (tester) async {
    final api = _Api();
    await _pumpRegister(tester, api);
    await _addJob(tester);
    expect(find.textContaining('200.000'), findsWidgets);

    await _openCashPayment(tester);
    expect(find.byType(PosIntakeSheet), findsOneWidget);
    expect(api.workOrders, isEmpty);
    await _fillIntake(tester);
    expect(find.byType(PosPaymentSheet), findsOneWidget);

    await tester.tap(find.text('Uang pas'));
    await tester.pump();
    await tester.tap(_payButton);
    await tester.pumpAndSettle();

    final order = api.workOrders.single;
    expect(order['status'], 'in_progress');
    expect(order['customer_name'], 'Budi Santoso');
    expect(order['device_label'], 'Asus VivoBook X441');
    expect((order['lines'] as List).single['option_ids'], ['o-screwed']);
    expect(order['checkout']['expected_total'], 200000);
    expect(order['checkout']['paid_amount'], 200000);
    expect(find.byType(PosPaymentSheet), findsNothing);
  });

  testWidgets('"Tunggu Diagnosa" saves the job without charging it',
      (tester) async {
    final api = _Api();
    await _pumpRegister(tester, api);
    await tester.tap(find.text('Ganti Keyboard'));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('diagnosis')));
    await tester.pumpAndSettle();
    expect(find.byType(PosIntakeSheet), findsOneWidget);
    // The customer is told a range, since the price is set after the technician looks.
    expect(find.textContaining('Rp 100.000 - Rp 200.000'), findsOneWidget);

    await _fillIntake(tester);
    expect(find.byType(PosPaymentSheet), findsNothing);
    final order = api.workOrders.single;
    expect(order['status'], 'pending_diagnosis');
    expect(order.containsKey('checkout'), isFalse);
  });

  testWidgets(
      'an order waiting for diagnosis is taken from the list and charged on that order',
      (tester) async {
    final api = _Api();
    await _pumpRegister(tester, api);
    await tester.tap(find.byKey(const ValueKey('open-work-orders')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('bill-wo-9')));
    await tester.pumpAndSettle();

    // The order opens with its cart already pulled up.
    await _openCashPayment(tester, cartBar: false);
    expect(find.byType(PosIntakeSheet), findsNothing);
    expect(find.byType(PosPaymentSheet), findsOneWidget);
    await tester.tap(find.text('Uang pas'));
    await tester.pump();
    await tester.tap(_payButton);
    await tester.pumpAndSettle();

    expect(api.workOrders, isEmpty);
    final invoice = api.invoices.single;
    expect(invoice['id'], 'wo-9');
    expect((invoice['lines'] as List).single['service_id'], 'svc-1');
    expect(invoice['checkout']['paid_amount'], 100000);
    expect(api.receipts, ['sale-1']);
  });

  testWidgets(
      'an order waiting for diagnosis is started, then marked done, as on the web',
      (tester) async {
    final api = _Api();
    await _pumpRegister(tester, api);
    await tester.tap(find.byKey(const ValueKey('open-work-orders')));
    await tester.pumpAndSettle();
    // Only the next step is offered: an order waiting for diagnosis cannot be done yet.
    expect(find.byKey(const ValueKey('done-wo-9')), findsNothing);

    await tester.tap(find.byKey(const ValueKey('start-wo-9')));
    await tester.pumpAndSettle();
    expect(api.statusChanges, [('wo-9', 'in_progress', null)]);
    expect(find.text('Dikerjakan'), findsOneWidget);
    expect(find.byKey(const ValueKey('start-wo-9')), findsNothing);

    await tester.tap(find.byKey(const ValueKey('done-wo-9')));
    await tester.pumpAndSettle();
    expect(api.statusChanges.last, ('wo-9', 'ready', null));
    expect(find.text('Selesai dikerjakan'), findsOneWidget);
    // A finished order is still billed from the list.
    expect(find.byKey(const ValueKey('bill-wo-9')), findsOneWidget);
  });

  testWidgets('cancelling asks why, and the order leaves the open list',
      (tester) async {
    final api = _Api();
    await _pumpRegister(tester, api);
    await tester.tap(find.byKey(const ValueKey('open-work-orders')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('cancel-wo-9')));
    await tester.pumpAndSettle();

    final confirm = find.byKey(const ValueKey('cancel-confirm'));
    await tester.enterText(find.byKey(const ValueKey('cancel-reason')), 'ok');
    await tester.pump();
    expect(tester.widget<FilledButton>(confirm).onPressed, isNull);
    await tester.enterText(
        find.byKey(const ValueKey('cancel-reason')), '  Pelanggan batal  ');
    await tester.pump();
    await tester.tap(confirm);
    await tester.pumpAndSettle();

    expect(api.statusChanges, [('wo-9', 'cancelled', 'Pelanggan batal')]);
    expect(find.text('WO-9'), findsNothing);
  });
}
