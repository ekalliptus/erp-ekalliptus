import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import '../../core/network/api_client.dart';
import 'printer_models.dart';
import 'printer_maintenance.dart';

int parsePageRangeCount(String? pageRange, int detectedPageCount) {
  final maxPages = detectedPageCount < 1 ? 1 : detectedPageCount;
  final trimmed = (pageRange ?? '').trim();
  if (trimmed.isEmpty) return maxPages;

  final unique = <int>{};
  for (final rawPart in trimmed.split(',')) {
    final part = rawPart.trim();
    if (part.isEmpty) continue;
    final rangeMatch = RegExp(r'^(\d+)\s*-\s*(\d+)$').firstMatch(part);
    if (rangeMatch != null) {
      final start = int.parse(rangeMatch.group(1)!);
      final end = int.parse(rangeMatch.group(2)!);
      if (start < 1 || end < start) {
        throw FormatException('Rentang halaman "$part" tidak valid.');
      }
      if (end > maxPages) {
        throw FormatException('Halaman $end melebihi $maxPages halaman.');
      }
      for (var p = start; p <= end; p++) {
        unique.add(p);
      }
      continue;
    }

    if (RegExp(r'^\d+$').hasMatch(part)) {
      final page = int.parse(part);
      if (page < 1 || page > maxPages) {
        throw FormatException('Halaman $page di luar rentang 1-$maxPages.');
      }
      unique.add(page);
      continue;
    }

    throw FormatException('Format halaman "$part" tidak valid (contoh: 1-3,5).');
  }

  if (unique.isEmpty) {
    throw const FormatException('Pilih minimal 1 halaman.');
  }
  return unique.length;
}

({BigInt unitPricePerPage, BigInt totalPrice}) calculatePrintPriceBigInt({
  required int pages,
  required int copies,
  required BigInt pricePerPage,
  required bool duplex,
  required BigInt duplexDiscountPerPage,
  required BigInt discountAmount,
}) {
  final effectiveUnit = duplex
      ? (pricePerPage > duplexDiscountPerPage
          ? pricePerPage - duplexDiscountPerPage
          : BigInt.zero)
      : pricePerPage;
  final safePages = BigInt.from(pages < 1 ? 1 : pages);
  final safeCopies = BigInt.from(copies < 1 ? 1 : copies);
  final gross = effectiveUnit * safePages * safeCopies;
  final safeDiscount = discountAmount < BigInt.zero ? BigInt.zero : discountAmount;
  final total = gross > safeDiscount ? gross - safeDiscount : BigInt.zero;
  return (unitPricePerPage: effectiveUnit, totalPrice: total);
}

class PrinterRepository {
  static const MethodChannel _channel = MethodChannel(
    'com.ekalliptus.myekalliptus/device_telemetry',
  );

  final ApiClient _api;

  PrinterRepository(this._api);

  Future<PickedPrintDocument?> pickDocumentFromDevice() async {
    if (kIsWeb) return null;
    final raw = await _channel.invokeMapMethod<dynamic, dynamic>('pickPrintDocument');
    if (raw == null || raw['cancelled'] == true) {
      return null;
    }
    final error = raw['error']?.toString().trim();
    if (error != null && error.isNotEmpty) {
      throw Exception(error);
    }
    final rawBytes = raw['bytes'];
    if (rawBytes is! Uint8List || rawBytes.isEmpty) {
      throw Exception('Berkas dokumen kosong atau gagal dibaca.');
    }
    return PickedPrintDocument(
      name: (raw['name'] ?? 'dokumen-cetak.pdf').toString(),
      mime: (raw['mime'] ?? 'application/octet-stream').toString(),
      size: (raw['size'] as num?)?.toInt() ?? rawBytes.length,
      bytes: rawBytes,
    );
  }

  Future<bool> openDocumentUrl(String url) async {
    final trimmed = url.trim();
    if (!trimmed.startsWith('https://')) {
      return false;
    }
    if (kIsWeb) return false;
    try {
      final opened = await _channel.invokeMethod<bool>(
        'openExternalUrl',
        {'url': trimmed},
      );
      return opened == true;
    } catch (_) {
      return false;
    }
  }

  Future<PrintJobsBundle> fetchDashboard({
    String? status,
    String? source,
    String? query,
    bool includeFinanceAccounts = false,
  }) async {
    final devicesFuture = _api.fetchPrintDevices();
    final pricingFuture = _api.fetchPrintPricing();
    final jobsFuture = _api.fetchPrintJobs(
      status: status,
      source: source,
      query: query,
      limit: 60,
    );
    final accountsFuture = includeFinanceAccounts
        ? _api.fetchFinanceAccounts().catchError((_) => <dynamic>[])
        : Future.value(<dynamic>[]);

    final devicesRes = await devicesFuture;
    final pricingRes = await pricingFuture;
    final jobsRes = await jobsFuture;
    final accountsRaw = await accountsFuture;

    final devices = (devicesRes['devices'] as List<dynamic>? ?? const [])
        .whereType<Map>()
        .map((m) => PrintDevice.fromJson(Map<String, dynamic>.from(m)))
        .toList();

    final rules = (pricingRes['pricing_rules'] as List<dynamic>? ?? const [])
        .whereType<Map>()
        .map((m) => PrintPricingRule.fromJson(Map<String, dynamic>.from(m)))
        .toList();

    final jobs = (jobsRes['jobs'] as List<dynamic>? ?? const [])
        .whereType<Map>()
        .map((m) => PrintJob.fromJson(Map<String, dynamic>.from(m)))
        .toList();

    final summaryRaw = jobsRes['summary'] is Map
        ? Map<String, dynamic>.from(jobsRes['summary'] as Map)
        : <String, dynamic>{};

    final accounts = accountsRaw
        .whereType<Map>()
        .map((m) => Map<String, dynamic>.from(m))
        .where((m) => m['is_active'] != false)
        .toList();

    return PrintJobsBundle(
      devices: devices,
      pricingRules: rules,
      jobs: jobs,
      summary: PrintJobsSummary.fromJson(summaryRaw),
      financeAccounts: accounts,
    );
  }

  Future<int> fetchPendingApprovalCount() async {
    try {
      final res = await _api.fetchPrintJobs(status: 'pending_approval', limit: 1);
      final summary = res['summary'];
      if (summary is Map && summary['pending_approval'] is num) {
        return (summary['pending_approval'] as num).toInt();
      }
      return 0;
    } catch (_) {
      return 0;
    }
  }

  Future<({PrintJob job, String? downloadUrl})> fetchJobDetail(String id) async {
    final res = await _api.fetchPrintJobDetail(id);
    final rawJob = Map<String, dynamic>.from(res['job'] as Map);
    return (
      job: PrintJob.fromJson(rawJob),
      downloadUrl: res['download_url']?.toString(),
    );
  }

  Future<PrintJob> createManualDocumentJob({
    required String filename,
    required String contentType,
    required Uint8List bytes,
    int detectedPageCount = 1,
    String? customerName,
    String? customerNote,
    String paperSize = 'a4',
    String colorMode = 'color',
    String quality = 'normal',
    int copies = 1,
    bool autoApprove = true,
    bool autoPostFinance = false,
    String? financeAccountId,
    String? deviceId,
  }) async {
    final lower = filename.toLowerCase();
    if (lower.endsWith('.html') ||
        lower.endsWith('.htm') ||
        lower.endsWith('.xhtml') ||
        lower.endsWith('.svg') ||
        contentType == 'text/html' ||
        contentType == 'image/svg+xml') {
      throw Exception(
        'Format HTML/SVG diblokir demi keamanan. Gunakan PDF, gambar, teks, atau Office.',
      );
    }
    if (bytes.length > 26_214_400) {
      throw Exception('Ukuran file maksimal 25 MB.');
    }

    final objectKey = await _api.uploadObject(
      category: 'print-jobs',
      filename: filename,
      contentType: contentType,
      bytes: bytes,
    );
    final res = await _api.createManualPrintJob({
      'file_name': filename,
      'file_mime': contentType,
      'file_size_bytes': bytes.length,
      'file_object_key': objectKey,
      'detected_page_count': detectedPageCount < 1 ? 1 : detectedPageCount,
      if (customerName != null && customerName.trim().isNotEmpty)
        'customer_name': customerName.trim(),
      if (customerNote != null && customerNote.trim().isNotEmpty)
        'customer_note': customerNote.trim(),
      'paper_size': paperSize,
      'color_mode': colorMode,
      'quality': quality,
      'copies': copies < 1 ? 1 : copies,
      'auto_approve': autoApprove,
      'auto_post_finance': autoApprove && autoPostFinance && financeAccountId != null,
      if (autoApprove && autoPostFinance && financeAccountId != null)
        'finance_account_id': financeAccountId,
      if (autoApprove && deviceId != null && deviceId.trim().isNotEmpty)
        'device_id': deviceId.trim(),
      'source': 'manual_mobile',
    });
    return PrintJob.fromJson(Map<String, dynamic>.from(res['job'] as Map));
  }

  Future<PrintJob> createManualImageJob({
    required String filename,
    required String contentType,
    required Uint8List bytes,
    String? customerName,
    String paperSize = 'a4',
    String colorMode = 'color',
    int copies = 1,
    bool autoApprove = true,
  }) {
    return createManualDocumentJob(
      filename: filename,
      contentType: contentType,
      bytes: bytes,
      detectedPageCount: 1,
      customerName: customerName,
      paperSize: paperSize,
      colorMode: colorMode,
      copies: copies,
      autoApprove: autoApprove,
    );
  }

  Future<PrintPricingRule> upsertPricing({
    required String paperSize,
    required String colorMode,
    required String pricePerPage,
    String duplexDiscountPerPage = '0',
    bool isActive = true,
  }) async {
    final res = await _api.upsertPrintPricing({
      'paper_size': paperSize,
      'color_mode': colorMode,
      'price_per_page': pricePerPage,
      'duplex_discount_per_page': duplexDiscountPerPage,
      'is_active': isActive,
    });
    return PrintPricingRule.fromJson(Map<String, dynamic>.from(res['pricing_rule'] as Map));
  }

  Future<({PrintDevice device, String agentToken})> registerDevice({
    required String deviceName,
    String? host,
    String? mdnsHost,
    String model = 'HP Smart Tank 580-590 series',
  }) async {
    final res = await _api.registerPrintDevice({
      'device_name': deviceName.trim(),
      'host': host != null && host.trim().isNotEmpty ? host.trim() : null,
      'mdns_host': mdnsHost != null && mdnsHost.trim().isNotEmpty ? mdnsHost.trim() : null,
      'model': model.trim().isNotEmpty ? model.trim() : 'HP Smart Tank 580-590 series',
    });
    return (
      device: PrintDevice.fromJson(Map<String, dynamic>.from(res['device'] as Map)),
      agentToken: (res['agent_token'] ?? '').toString(),
    );
  }

  Future<PrintDevice> updateDevice(
    String id, {
    required String deviceName,
    String? host,
    String? mdnsHost,
    required String model,
    required bool dryRunMode,
    required bool isActive,
  }) async {
    final res = await _api.updatePrintDevice(id, {
      'device_name': deviceName.trim(),
      'host': host != null && host.trim().isNotEmpty ? host.trim() : null,
      'mdns_host': mdnsHost != null && mdnsHost.trim().isNotEmpty ? mdnsHost.trim() : null,
      'model': model.trim().isNotEmpty ? model.trim() : 'HP Smart Tank 580-590 series',
      'dry_run_mode': dryRunMode,
      'is_active': isActive,
    });
    return PrintDevice.fromJson(Map<String, dynamic>.from(res['device'] as Map));
  }

  Future<({PrintDevice device, String agentToken})> rotateDeviceToken(String id) async {
    final res = await _api.rotatePrintDeviceToken(id);
    return (
      device: PrintDevice.fromJson(Map<String, dynamic>.from(res['device'] as Map)),
      agentToken: (res['agent_token'] ?? '').toString(),
    );
  }

  Future<void> deleteDevice(String id) async {
    await _api.deletePrintDevice(id);
  }

  Future<PrintDevice> sendWhatsappAction(
    String id, {
    required String action,
    String? phone,
  }) async {
    final res = await _api.sendPrintDeviceWhatsappAction(id, {
      'action': action,
      if (phone != null && phone.trim().isNotEmpty) 'phone': phone.trim(),
    });
    return PrintDevice.fromJson(Map<String, dynamic>.from(res['device'] as Map));
  }

  Future<({PrintDevice device, String queuedCommand})> sendWifiAction(
    String id, {
    required String action,
    String? ssid,
    String? password,
    String? securityMode,
    String? printerPin,
  }) async {
    final res = await _api.sendPrintDeviceWifiAction(id, {
      'action': action,
      if (ssid != null && ssid.trim().isNotEmpty) 'ssid': ssid.trim(),
      if (password != null && password.trim().isNotEmpty) 'password': password.trim(),
      if (securityMode != null && securityMode.trim().isNotEmpty)
        'security_mode': securityMode.trim(),
      if (printerPin != null && printerPin.trim().isNotEmpty) 'printer_pin': printerPin.trim(),
    });
    return (
      device: PrintDevice.fromJson(Map<String, dynamic>.from(res['device'] as Map)),
      queuedCommand: (res['queued_command'] ?? action).toString(),
    );
  }

  Future<PrintMaintenanceOverview> fetchMaintenance(String deviceId) async {
    final res = await _api.fetchPrintDeviceMaintenance(deviceId);
    return PrintMaintenanceOverview.fromJson(res);
  }

  Future<PrintMaintenanceRun> requestMaintenance(String deviceId, String action, String requestId) async {
    final res = await _api.requestPrintDeviceMaintenance(deviceId, {
      'action': action,
      'request_id': requestId,
    });
    return PrintMaintenanceRun.fromJson(Map<String, dynamic>.from(res['run'] as Map));
  }

  Future<PrintJob> updateOptions(String id, Map<String, dynamic> body) async {
    final res = await _api.updatePrintJobOptions(id, body);
    return PrintJob.fromJson(Map<String, dynamic>.from(res['job'] as Map));
  }

  Future<PrintJob> approveJob(String id, Map<String, dynamic> body) async {
    final res = await _api.approvePrintJob(id, body);
    return PrintJob.fromJson(Map<String, dynamic>.from(res['job'] as Map));
  }

  Future<PrintJob> rejectJob(String id, String reason) async {
    final res = await _api.rejectPrintJob(id, reason);
    return PrintJob.fromJson(Map<String, dynamic>.from(res['job'] as Map));
  }

  Future<PrintJob> reprintJob(String id, {String? deviceId}) async {
    final res = await _api.reprintPrintJob(id, deviceId: deviceId);
    return PrintJob.fromJson(Map<String, dynamic>.from(res['job'] as Map));
  }

  Future<PrintJob> postFinance(String id, String financeAccountId) async {
    final res = await _api.postPrintJobFinance(id, financeAccountId);
    return PrintJob.fromJson(Map<String, dynamic>.from(res['job'] as Map));
  }

  Future<PrintJob> deleteJobFile(String id) async {
    final res = await _api.deletePrintJobFile(id);
    return PrintJob.fromJson(Map<String, dynamic>.from(res['job'] as Map));
  }
}
