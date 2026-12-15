// A repair job in the cashier's cart: the service with the options picked for it, its fitted
// parts, and the work order such a cart is charged through. A copy of `serviceOrders.ts` in the
// web app; keep the two alike.
import 'dart:math';

import 'pos_cart.dart';
import 'pos_catalog.dart';
import 'service_pricing.dart';

/// A product fitted on a job, priced at the catalog price.
class PosServicePart {
  PosServicePart({
    required this.inventoryItemId,
    required this.name,
    required this.qty,
    required this.unitPrice,
  });

  final String inventoryItemId;
  String name;
  int qty;
  int unitPrice;

  int get total => qty * unitPrice;

  Map<String, dynamic> toRequest() =>
      {'inventory_item_id': inventoryItemId, 'qty': qty};
}

/// A job the cashier picked the options of, as the sheet and the cart keep it.
class PosJob {
  PosJob({
    required this.serviceId,
    required List<String> optionIds,
    required this.customerSuppliedPart,
    required this.technicianNote,
    required List<PosServicePart> parts,
    this.laborPrice = 0,
    this.summary = '',
    this.error,
    this.price,
  })  : optionIds = List.of(optionIds),
        parts = List.of(parts);

  final String serviceId;
  final List<String> optionIds;
  final bool customerSuppliedPart;
  final String technicianNote;
  final List<PosServicePart> parts;

  /// The labor alone, from the base price and the options.
  final int laborPrice;

  /// The names of the options that changed the price, or an empty string.
  final String summary;

  /// Why the job cannot be priced yet, or null.
  final String? error;
  final ServicePrice? price;

  Map<String, dynamic> toRequest() => {
        'service_id': serviceId,
        'option_ids': optionIds,
        'customer_supplied_part': customerSuppliedPart,
        'technician_note':
            technicianNote.trim().isEmpty ? null : technicianNote.trim(),
        'parts': parts.map((part) => part.toRequest()).toList(),
      };
}

int _jobSeq = 0;

/// Whether tapping this catalog tile opens the options sheet. Options win; a service from before
/// options existed keeps its custom-price sheet only when it has a custom price.
bool opensServiceSheet(PosProduct product) =>
    product.modifierGroups.isNotEmpty ||
    (product.isService && !product.allowCustomPrice);

/// Puts a job on the cart. A job that cannot be priced is kept with its reason, so the cashier
/// sees it rather than a silent zero.
PosLine jobLine(PosProduct product, PosJob job,
    {String basis = 'base', String? key}) {
  final def = product.serviceDefinition;
  final known = {
    for (final g in def.modifierGroups)
      for (final o in g.options) o.id
  };
  final ids = job.optionIds.where(known.contains).toList();
  final result = priceService(def, ids, basis: basis);
  final partsTotal = job.parts.fold<int>(0, (sum, part) => sum + part.total);
  return PosLine(
    key: key ?? 'job-${++_jobSeq}',
    inventoryItemId: product.id,
    sku: product.sku,
    name: product.name,
    unit: product.unit,
    price: (result.price?.unitPrice ?? 0) + partsTotal,
    qty: 1,
    maxStock: null,
    isService: true,
    baseName: product.name,
    basePrice: product.price,
    job: PosJob(
      serviceId: product.id,
      optionIds: ids,
      customerSuppliedPart: job.customerSuppliedPart,
      technicianNote: job.technicianNote,
      parts: job.parts,
      laborPrice: result.price?.unitPrice ?? 0,
      summary: result.price == null
          ? ''
          : result.price!.modifiers
              .where((m) => m.priceDelta != 0)
              .map((m) => m.optionName)
              .join(', '),
      error: result.error,
      price: result.price,
    ),
  );
}

/// The selection after an option is tapped: a single group swaps, a multi group toggles.
List<String> chooseOption(ServiceDefinition def, List<String> selected,
    String groupId, String optionId) {
  final group = def.modifierGroups.where((g) => g.id == groupId).firstOrNull;
  if (group == null) return List.of(selected);
  final own = {for (final o in group.options) o.id};
  final kept = selected.where((id) => !own.contains(id)).toList();
  if (group.selection == 'single') return [...kept, optionId];
  if (selected.contains(optionId)) return kept;
  if (optionUnavailable(group, selected, optionId)) return List.of(selected);
  return [...kept, optionId];
}

/// Whether an option is switched off because its group is already full.
bool optionUnavailable(
    ModifierGroup group, List<String> selected, String optionId) {
  if (selected.contains(optionId) || group.selection == 'single') return false;
  final own = group.options.where((o) => selected.contains(o.id)).length;
  return group.maxSelect != null && own >= group.maxSelect!;
}

/// What an option does to the price, short enough for a chip: "+Rp 50.000", "+20% · Rp 20.000".
String optionBadge(ServiceDefinition def, ModifierOption option) {
  final delta = option.adjustmentType == 'fixed'
      ? option.amount
      : _percentOf(def.basePrice < 0 ? 0 : def.basePrice, option.percentBp);
  if (delta == 0) return 'Gratis';
  if (option.adjustmentType == 'percent') {
    return '+${_percentText(option.percentBp)}% · ${_rupiah(delta.abs())}';
  }
  return delta < 0 ? '-${_rupiah(delta.abs())}' : '+${_rupiah(delta)}';
}

/// How long a job takes: "3 j 5 m" in the sheet, "3 jam 5 menit" on the receipt.
String formatDuration(int minutes, {bool long = false}) {
  final hours = minutes ~/ 60;
  final rest = minutes % 60;
  if (hours == 0) return '$rest ${long ? 'menit' : 'm'}';
  if (rest == 0) return '$hours ${long ? 'jam' : 'j'}';
  return '$hours ${long ? 'jam' : 'j'} $rest ${long ? 'menit' : 'm'}';
}

/// Whether the cart holds a job, which has to be charged through a work order.
bool isWorkOrderCart(List<PosLine> cart) =>
    cart.any((line) => line.job != null);

/// Why the cart cannot become a work order, or null.
String? workOrderBlocker(List<PosLine> cart) {
  if (cart.where((line) => line.job != null).length > 20) {
    return 'Satu work order menampung paling banyak 20 jasa.';
  }
  for (final line in cart) {
    final name = line.baseName;
    final error = line.job?.error;
    if (error != null) return error;
    if (line.job != null) continue;
    if (line.inventoryItemId == null) {
      return 'Item manual ($name) tidak bisa ikut work order. Bayar terpisah.';
    }
    if (line.isService) {
      return 'Jasa $name belum dipilih opsi kesulitannya. Hapus dari keranjang, lalu pilih lagi.';
    }
    if (line.customAddon != 0) {
      return '$name memakai harga tambahan. Bayar terpisah.';
    }
  }
  return null;
}

/// The cart as the work order API takes it: the jobs, and the products sold with them.
Map<String, dynamic> workOrderItems(List<PosLine> cart) => {
      'lines': [
        for (final line in cart)
          if (line.job != null) line.job!.toRequest(),
      ],
      'parts': [
        for (final line in cart)
          if (line.job == null && line.inventoryItemId != null)
            {'inventory_item_id': line.inventoryItemId, 'qty': line.qty},
      ],
    };

/// Prices the cart again from a catalog that was just reloaded.
List<PosLine> repriceCart(List<PosLine> cart, List<PosProduct> products,
        {String basis = 'base'}) =>
    [
      for (final line in cart)
        if (line.job != null)
          _repricedJob(line, products, basis)
        else if (line.inventoryItemId != null && line.customAddon == 0)
          _repricedProduct(line, products)
        else
          line,
    ];

PosLine _repricedJob(PosLine line, List<PosProduct> products, String basis) {
  final product =
      products.where((p) => p.id == line.inventoryItemId).firstOrNull;
  if (product == null) {
    return PosLine(
      key: line.key,
      inventoryItemId: line.inventoryItemId,
      sku: line.sku,
      name: line.name,
      unit: line.unit,
      price: 0,
      qty: 1,
      maxStock: null,
      isService: true,
      job: PosJob(
        serviceId: line.job!.serviceId,
        optionIds: line.job!.optionIds,
        customerSuppliedPart: line.job!.customerSuppliedPart,
        technicianNote: line.job!.technicianNote,
        parts: line.job!.parts,
        error: 'Jasa ${line.name} tidak lagi tersedia di katalog.',
      ),
    );
  }
  final parts = [
    for (final part in line.job!.parts)
      () {
        final fresh =
            products.where((p) => p.id == part.inventoryItemId).firstOrNull;
        return fresh == null
            ? part
            : PosServicePart(
                inventoryItemId: part.inventoryItemId,
                name: fresh.name,
                qty: part.qty,
                unitPrice: fresh.price);
      }(),
  ];
  return jobLine(
    product,
    PosJob(
      serviceId: product.id,
      optionIds: line.job!.optionIds,
      customerSuppliedPart: line.job!.customerSuppliedPart,
      technicianNote: line.job!.technicianNote,
      parts: parts,
    ),
    basis: basis,
    key: line.key,
  );
}

PosLine _repricedProduct(PosLine line, List<PosProduct> products) {
  final product =
      products.where((p) => p.id == line.inventoryItemId).firstOrNull;
  return product == null
      ? line
      : PosLine(
          key: line.key,
          inventoryItemId: line.inventoryItemId,
          sku: line.sku,
          name: line.name,
          unit: line.unit,
          price: product.price,
          qty: line.qty,
          maxStock: line.maxStock,
          isService: line.isService,
          basePrice: product.price,
        );
}

/// A work order as the cart that can bill it, so the cashier can adjust the options first.
({List<PosLine> cart, String? error}) cartFromWorkOrder(
    Map<String, dynamic> order, List<PosProduct> products,
    {String basis = 'base'}) {
  final items =
      ((order['items'] as List?) ?? const []).cast<Map<String, dynamic>>();
  final cart = <PosLine>[];
  for (final item in items) {
    if (item['line_kind'] == 'service_labor') {
      final serviceId = item['inventory_item_id']?.toString();
      final product = products.where((p) => p.id == serviceId).firstOrNull;
      if (product == null) {
        return (
          cart: const [],
          error: 'Jasa ${item['item_name']} tidak lagi tersedia di katalog.'
        );
      }
      final parts = <PosServicePart>[];
      for (final fitted in items) {
        if (fitted['labor_item_id'] != item['id']) continue;
        final partId = fitted['inventory_item_id']?.toString();
        final part = products.where((p) => p.id == partId).firstOrNull;
        if (part == null) {
          return (
            cart: const [],
            error:
                'Sparepart ${fitted['item_name']} tidak lagi tersedia di katalog.'
          );
        }
        parts.add(PosServicePart(
          inventoryItemId: part.id,
          name: part.name,
          qty: _whole(fitted['qty']),
          unitPrice: part.price,
        ));
      }
      final modifiers = ((item['modifiers'] as List?) ?? const [])
          .cast<Map<String, dynamic>>();
      cart.add(jobLine(
        product,
        PosJob(
          serviceId: product.id,
          optionIds: [
            for (final m in modifiers)
              if (m['modifier_option_id'] != null)
                m['modifier_option_id'].toString(),
          ],
          customerSuppliedPart: item['customer_supplied_part'] == true,
          technicianNote: (item['technician_note'] ?? '').toString(),
          parts: parts,
        ),
        basis: basis,
        key: 'job-${item['id']}',
      ));
    } else if (item['labor_item_id'] == null &&
        item['inventory_item_id'] != null) {
      final product = products
          .where((p) => p.id == item['inventory_item_id'].toString())
          .firstOrNull;
      if (product == null) {
        return (
          cart: const [],
          error: 'Produk ${item['item_name']} tidak lagi tersedia di katalog.'
        );
      }
      cart.add(PosLine(
        key: 'part-${item['id']}',
        inventoryItemId: product.id,
        sku: product.sku,
        name: product.name,
        unit: product.unit,
        price: product.price,
        qty: _whole(item['qty']),
        maxStock: product.stock,
        isService: product.isService,
        basePrice: product.price,
      ));
    }
  }
  return (cart: cart, error: null);
}

/// What the cashier typed on the intake form.
class PosIntake {
  const PosIntake({
    required this.customerName,
    required this.phone,
    required this.deviceLabel,
    required this.serial,
    required this.complaint,
    required this.receivedWith,
  });

  final String customerName;
  final String phone;
  final String deviceLabel;
  final String serial;
  final String complaint;
  final String receivedWith;

  PosIntake copyWith({
    String? customerName,
    String? phone,
    String? deviceLabel,
    String? serial,
    String? complaint,
    String? receivedWith,
  }) =>
      PosIntake(
        customerName: customerName ?? this.customerName,
        phone: phone ?? this.phone,
        deviceLabel: deviceLabel ?? this.deviceLabel,
        serial: serial ?? this.serial,
        complaint: complaint ?? this.complaint,
        receivedWith: receivedWith ?? this.receivedWith,
      );
}

bool _within(String text, int min, int max) {
  final length = text.trim().length;
  return length >= min && length <= max;
}

/// What is wrong with the intake form, in words for the cashier; null when it can be sent.
String? intakeError(PosIntake form) {
  const checks = [
    ('Nama pelanggan harus 2 sampai 120 karakter.', 2, 120),
    ('Nomor telepon paling panjang 32 karakter.', 0, 32),
    ('Perangkat harus dinamai, 2 sampai 120 karakter.', 2, 120),
    ('Nomor seri paling panjang 80 karakter.', 0, 80),
    ('Keluhan harus 3 sampai 1000 karakter.', 3, 1000),
    ('Kelengkapan yang dibawa paling panjang 300 karakter.', 0, 300),
  ];
  final lengths = [
    form.customerName,
    form.phone,
    form.deviceLabel,
    form.serial,
    form.complaint,
    form.receivedWith,
  ];
  for (var i = 0; i < checks.length; i++) {
    if (!_within(lengths[i], checks[i].$2, checks[i].$3)) {
      return checks[i].$1;
    }
  }
  return null;
}

/// The intake form as the API takes it: trimmed, and empty optional fields as null.
Map<String, dynamic> intakePayload(PosIntake form) => {
      'customer_name': form.customerName.trim(),
      'customer_phone': _optional(form.phone),
      'device_label': form.deviceLabel.trim(),
      'device_serial': _optional(form.serial),
      'complaint': form.complaint.trim(),
      'received_with': _optional(form.receivedWith),
    };

String? _optional(String text) => text.trim().isEmpty ? null : text.trim();

/// What the receipt prints under a sale line: the base and each option that changed the price.
List<(String, int)> receiptModifierLines(Map<String, dynamic> item) {
  final modifiers =
      ((item['modifiers'] as List?) ?? const []).cast<Map<String, dynamic>>();
  final changed =
      modifiers.where((m) => _whole(m['price_delta']) != 0).toList();
  if (changed.isEmpty) return const [];
  final deltas =
      modifiers.fold<int>(0, (sum, m) => sum + _whole(m['price_delta']));
  final lines = [('Jasa dasar', _whole(item['unit_price']) - deltas)];
  for (final m in changed) {
    final delta = _whole(m['price_delta']);
    final share = m['adjustment_type'] == 'percent'
        ? ' (+${_percentText(_whole(m['percent_bp']))}% jasa dasar)'
        : '';
    lines.add(('${m['option_name']}$share', delta));
  }
  return lines;
}

/// The two totals in the 409 that says the catalog changed under the cashier, or null.
(int, int)? priceConflict(Object? details) {
  if (details is! Map) return null;
  final expected = details['expected_total'];
  final actual = details['actual_total'];
  if (details['error'] is! String || expected == null || actual == null) {
    return null;
  }
  final e = int.tryParse(expected.toString());
  final a = int.tryParse(actual.toString());
  return e == null || a == null ? null : (e, a);
}

/// One request id per submission, so a retried submission is not booked twice.
class RequestIdKeeper {
  RequestIdKeeper(this._newId);
  final String Function() _newId;
  String? _key;
  String _id = '';

  String idFor(String submission) {
    if (_key != submission) {
      _key = submission;
      _id = _newId();
    }
    return _id;
  }

  void reset() => _key = null;
}

/// A random UUID v4, as the work order API takes for `request_id`.
String newRequestId() {
  final bytes = List<int>.generate(16, (_) => _random.nextInt(256));
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  final hex = bytes.map((b) => b.toRadixString(16).padLeft(2, '0')).join();
  return '${hex.substring(0, 8)}-${hex.substring(8, 12)}-${hex.substring(12, 16)}-${hex.substring(16, 20)}-${hex.substring(20)}';
}

final _random = Random.secure();

int _whole(Object? value) => int.tryParse(value?.toString() ?? '') ?? 0;

/// `20` for 2000 basis points, written the way an Indonesian types it.
String _percentText(int basisPoints) {
  final whole = basisPoints ~/ 100;
  final cents = basisPoints % 100;
  return cents == 0
      ? '$whole'
      : '$whole,${'$cents'.padLeft(2, '0').replaceFirst(RegExp(r'0$'), '')}';
}

int _percentOf(int amount, int basisPoints) {
  final scaled = amount * basisPoints;
  return scaled.sign * ((scaled.abs() + 5000) ~/ 10000);
}

String _rupiah(int amount) {
  final digits = amount.toString();
  final buf = StringBuffer('Rp ');
  for (var i = 0; i < digits.length; i++) {
    if (i > 0 && (digits.length - i) % 3 == 0) buf.write('.');
    buf.write(digits[i]);
  }
  return buf.toString();
}
