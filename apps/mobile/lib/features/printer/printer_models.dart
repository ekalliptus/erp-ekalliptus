import 'dart:typed_data';

const List<String> kPrintPaperSizes = ['a4', 'f4', 'legal', 'letter', 'a5', '4x6', '5x7'];
const List<String> kPrintColorModes = ['color', 'mono'];
const List<String> kPrintQualities = ['draft', 'normal', 'high'];
const List<String> kPrintOrientations = ['auto', 'portrait', 'landscape'];
const List<String> kPrintFits = ['contain', 'cover', 'stretch'];

class PickedPrintDocument {
  final String name;
  final String mime;
  final int size;
  final Uint8List bytes;

  const PickedPrintDocument({
    required this.name,
    required this.mime,
    required this.size,
    required this.bytes,
  });
}

const Map<String, String> _reasonLabels = {
  'media-empty-report': 'Baki kertas kosong (cek & isi ulang kertas)',
  'media-empty': 'Kertas printer habis',
  'media-needed': 'Printer menunggu kertas dimasukkan',
  'media-jam': 'Kertas macet di dalam printer',
  'toner-empty': 'Tinta / toner habis',
  'marker-supply-empty': 'Tinta warna printer habis',
  'marker-supply-low': 'Tinta printer menipis',
  'toner-low': 'Tinta / toner menipis',
  'offline': 'Printer tidak merespons di Wi-Fi',
  'paused': 'Antrean printer sedang dijeda',
  'door-open': 'Penutup printer terbuka',
  'cover-open': 'Penutup printer terbuka',
};

String? formatPrintDeviceReasons(List<String> reasons) {
  final normalized = reasons
      .map((r) => r.trim())
      .where((r) => r.isNotEmpty && r != 'none' && r != 'other')
      .toList(growable: false);
  if (normalized.isEmpty) return null;
  return normalized.map((r) => _reasonLabels[r.toLowerCase()] ?? r).join('; ');
}

({String label, String severity}) getPrintDeviceHealth(PrintDevice dev) {
  if (!dev.isOnline) {
    return (label: 'Bridge Offline', severity: 'danger');
  }
  final reasons = dev.printerStateReasons.map((r) => r.trim().toLowerCase()).toSet();
  if (dev.printerState == 'stopped' ||
      reasons.contains('media-jam') ||
      reasons.contains('door-open') ||
      reasons.contains('cover-open') ||
      reasons.contains('offline')) {
    return (label: 'Printer Bermasalah (${dev.printerState})', severity: 'danger');
  }
  if (reasons.contains('media-empty-report') ||
      reasons.contains('media-empty') ||
      reasons.contains('media-needed') ||
      reasons.contains('marker-supply-empty') ||
      reasons.contains('marker-supply-low') ||
      reasons.contains('toner-low')) {
    return (label: 'Perlu Cek Printer (${dev.printerState})', severity: 'warning');
  }
  if (dev.printerState == 'processing') {
    return (label: 'Sedang Mencetak', severity: 'info');
  }
  return (label: 'Bridge Online (${dev.printerState})', severity: 'success');
}

bool isTankPrinterModel(String model) {
  return RegExp(
    r'smart\s*tank|ink\s*tank|ecotank|megatank|pixma\s*g',
    caseSensitive: false,
  ).hasMatch(model);
}

String _detectInkChannel(String rawName, String? rawColor) {
  final n = rawName.toLowerCase();
  if (n.contains('cyan')) return 'cyan';
  if (n.contains('magenta')) return 'magenta';
  if (n.contains('yellow')) return 'yellow';
  if (n.contains('black') || n.contains('hitam')) return 'black';
  final c = (rawColor ?? '').trim().toLowerCase();
  if (c == '#00ffff' || c == '#06b6d4') return 'cyan';
  if (c == '#ff00ff' || c == '#ec4899') return 'magenta';
  if (c == '#ffff00' || c == '#eab308') return 'yellow';
  if (c == '#000000') return 'black';
  return 'other';
}

String formatInkDisplayName(String rawName) {
  final n = rawName.toLowerCase();
  if (n.contains('cyan')) return 'Cyan';
  if (n.contains('magenta')) return 'Magenta';
  if (n.contains('yellow')) return 'Yellow';
  if (n.contains('black') || n.contains('hitam')) return 'Black';
  final cleaned = rawName.replaceAll(RegExp(r'\s+ink$', caseSensitive: false), '').trim();
  if (cleaned.isEmpty) return 'Ink';
  return '${cleaned[0].toUpperCase()}${cleaned.substring(1)}';
}

({String displayName, String statusLabel, double fillFraction, String tone, String channel})
    describeInkMarker(
  PrintInkMarker marker, {
  required bool isTank,
}) {
  final displayName = formatInkDisplayName(marker.name);
  final channel = _detectInkChannel(marker.name, marker.color);
  final rawLevel = marker.level;
  if (rawLevel == null || rawLevel < 0) {
    return (
      displayName: displayName,
      statusLabel: 'N/A',
      fillFraction: 0.0,
      tone: 'neutral',
      channel: channel,
    );
  }

  final clamped = rawLevel.clamp(0, 100);
  if (isTank) {
    if (clamped <= 5) {
      return (
        displayName: displayName,
        statusLabel: 'Habis',
        fillFraction: (clamped < 8 ? 8 : clamped) / 100.0,
        tone: 'danger',
        channel: channel,
      );
    }
    if (clamped <= 15) {
      return (
        displayName: displayName,
        statusLabel: 'Rendah',
        fillFraction: (clamped < 15 ? 15 : clamped) / 100.0,
        tone: 'warning',
        channel: channel,
      );
    }
    return (
      displayName: displayName,
      statusLabel: 'Normal',
      fillFraction: 1.0,
      tone: 'ok',
      channel: channel,
    );
  }

  final tone = clamped <= 5
      ? 'danger'
      : clamped <= 15
          ? 'warning'
          : 'ok';
  return (
    displayName: displayName,
    statusLabel: '$clamped%',
    fillFraction: clamped / 100.0,
    tone: tone,
    channel: channel,
  );
}

BigInt parseBigIntStrict(Object? raw, {BigInt? fallback}) {
  if (raw == null) return fallback ?? BigInt.zero;
  if (raw is BigInt) return raw;
  if (raw is int) return BigInt.from(raw);
  final text = raw.toString().trim();
  if (text.isEmpty) return fallback ?? BigInt.zero;
  return BigInt.tryParse(text) ?? (fallback ?? BigInt.zero);
}

class PrintInkMarker {
  final String name;
  final int? level;
  final String? color;

  const PrintInkMarker({
    required this.name,
    required this.level,
    this.color,
  });

  factory PrintInkMarker.fromJson(Map<String, dynamic> json) {
    final rawLevel = json['level'];
    return PrintInkMarker(
      name: (json['name'] ?? '').toString(),
      level: rawLevel is num ? rawLevel.toInt() : int.tryParse(rawLevel?.toString() ?? ''),
      color: json['color']?.toString(),
    );
  }
}

class PrinterWifiNetwork {
  final String ssid;
  final int signalPercent;
  final String security;
  final String band;
  final bool bandSupported;

  const PrinterWifiNetwork({
    required this.ssid,
    required this.signalPercent,
    required this.security,
    required this.band,
    required this.bandSupported,
  });

  factory PrinterWifiNetwork.fromJson(Map<String, dynamic> json) {
    final rawSig = json['signal_percent'] ?? json['signalPercent'] ?? 0;
    final parsedSig = rawSig is num ? rawSig.toInt() : int.tryParse(rawSig.toString()) ?? 0;
    final bandRaw = (json['band'] ?? '2.4ghz').toString().trim();
    final supportedRaw = json['band_supported'] ?? json['bandSupported'];
    final supported = supportedRaw is bool ? supportedRaw : bandRaw != '5ghz';

    return PrinterWifiNetwork(
      ssid: (json['ssid'] ?? '').toString().trim(),
      signalPercent: parsedSig.clamp(0, 100),
      security: (json['security'] ?? 'wpa2').toString().trim().toLowerCase(),
      band: bandRaw.isNotEmpty ? bandRaw : '2.4ghz',
      bandSupported: supported,
    );
  }
}

class PrinterConnectivity {
  final String transport;
  final bool usbConnected;
  final String? usbDeviceName;
  final String? usbPortName;
  final bool winusbAvailable;
  final bool wifiConnected;
  final String? wifiSsid;
  final String? wifiIp;
  final String? wifiScannedAt;
  final List<PrinterWifiNetwork> wifiNetworks;

  const PrinterConnectivity({
    required this.transport,
    required this.usbConnected,
    this.usbDeviceName,
    this.usbPortName,
    this.winusbAvailable = false,
    required this.wifiConnected,
    this.wifiSsid,
    this.wifiIp,
    this.wifiScannedAt,
    this.wifiNetworks = const [],
  });

  String get transportLabel {
    switch (transport) {
      case 'usb_and_wifi':
        return 'USB + Wi-Fi';
      case 'usb_only':
        return 'USB Saja (Wi-Fi Offline)';
      case 'wifi':
        return 'Wi-Fi';
      default:
        return 'Offline';
    }
  }

  factory PrinterConnectivity.fromCapabilities(Map<String, dynamic>? capabilities) {
    final caps = capabilities ?? const <String, dynamic>{};
    final usbRaw = caps['usb'];
    final usbMap = usbRaw is Map ? Map<String, dynamic>.from(usbRaw) : const <String, dynamic>{};
    final wifiRaw = caps['wifi'];
    final wifiMap = wifiRaw is Map ? Map<String, dynamic>.from(wifiRaw) : const <String, dynamic>{};

    final usbConnected = usbMap['connected'] == true;
    final wifiConnected = wifiMap['connected'] == true;

    final rawTransport = caps['connection_transport']?.toString().trim() ?? '';
    final String transport;
    if (rawTransport == 'usb_and_wifi' ||
        rawTransport == 'usb_only' ||
        rawTransport == 'wifi' ||
        rawTransport == 'offline') {
      transport = rawTransport;
    } else if (usbConnected && wifiConnected) {
      transport = 'usb_and_wifi';
    } else if (usbConnected) {
      transport = 'usb_only';
    } else if (wifiConnected) {
      transport = 'wifi';
    } else {
      transport = 'offline';
    }

    final networks = <PrinterWifiNetwork>[];
    final netsRaw = wifiMap['networks'];
    if (netsRaw is List) {
      for (final item in netsRaw) {
        if (item is Map) {
          final parsed = PrinterWifiNetwork.fromJson(Map<String, dynamic>.from(item));
          if (parsed.ssid.isNotEmpty) {
            networks.add(parsed);
          }
        }
      }
    }
    networks.sort((a, b) {
      if (a.bandSupported != b.bandSupported) return a.bandSupported ? -1 : 1;
      if (b.signalPercent != a.signalPercent) return b.signalPercent.compareTo(a.signalPercent);
      return a.ssid.compareTo(b.ssid);
    });

    return PrinterConnectivity(
      transport: transport,
      usbConnected: usbConnected,
      usbDeviceName: (usbMap['device_name'] ?? usbMap['deviceName'])?.toString(),
      usbPortName: (usbMap['port_name'] ?? usbMap['portName'])?.toString(),
      winusbAvailable: (usbMap['winusb_available'] ?? usbMap['winusbAvailable']) == true,
      wifiConnected: wifiConnected,
      wifiSsid: wifiMap['ssid']?.toString(),
      wifiIp: wifiMap['ip']?.toString(),
      wifiScannedAt: (wifiMap['scanned_at'] ?? wifiMap['scannedAt'])?.toString(),
      wifiNetworks: networks,
    );
  }
}

class PrintDevice {
  final String id;
  final String deviceName;
  final String? host;
  final String? mdnsHost;
  final String model;
  final bool isActive;
  final bool isOnline;
  final String? lastHeartbeatAt;
  final String printerState;
  final List<String> printerStateReasons;
  final List<PrintInkMarker> inkLevels;
  final String openwaStatus;
  final String? openwaQrCode;
  final String? openwaLinkCode;
  final String? openwaQrUpdatedAt;
  final bool dryRunMode;
  final String? pendingCommand;
  final String? pendingCommandAt;
  final String? lastCommandResult;
  final Map<String, dynamic> capabilities;

  const PrintDevice({
    required this.id,
    required this.deviceName,
    this.host,
    this.mdnsHost,
    required this.model,
    required this.isActive,
    required this.isOnline,
    this.lastHeartbeatAt,
    required this.printerState,
    this.printerStateReasons = const [],
    required this.inkLevels,
    required this.openwaStatus,
    this.openwaQrCode,
    this.openwaLinkCode,
    this.openwaQrUpdatedAt,
    this.dryRunMode = false,
    this.pendingCommand,
    this.pendingCommandAt,
    this.lastCommandResult,
    this.capabilities = const {},
  });

  PrinterConnectivity get connectivity => PrinterConnectivity.fromCapabilities(capabilities);

  factory PrintDevice.fromJson(Map<String, dynamic> json) {
    final inksRaw = json['ink_levels'];
    final inks = <PrintInkMarker>[];
    if (inksRaw is List) {
      for (final item in inksRaw) {
        if (item is Map<String, dynamic>) {
          inks.add(PrintInkMarker.fromJson(item));
        } else if (item is Map) {
          inks.add(PrintInkMarker.fromJson(Map<String, dynamic>.from(item)));
        }
      }
    }
    final reasonsRaw = json['printer_state_reasons'];
    final reasons = <String>[];
    if (reasonsRaw is List) {
      for (final r in reasonsRaw) {
        final s = r?.toString().trim() ?? '';
        if (s.isNotEmpty) reasons.add(s);
      }
    }
    return PrintDevice(
      id: (json['id'] ?? '').toString(),
      deviceName: (json['device_name'] ?? 'Print Bridge').toString(),
      host: json['host']?.toString(),
      mdnsHost: json['mdns_host']?.toString(),
      model: (json['model'] ?? 'HP Smart Tank 580-590 series').toString(),
      isActive: json['is_active'] == true,
      isOnline: json['is_online'] == true,
      lastHeartbeatAt: json['last_heartbeat_at']?.toString(),
      printerState: (json['printer_state'] ?? 'unknown').toString(),
      printerStateReasons: reasons,
      inkLevels: inks,
      openwaStatus: (json['openwa_status'] ?? 'disconnected').toString(),
      openwaQrCode: json['openwa_qr_code']?.toString(),
      openwaLinkCode: json['openwa_link_code']?.toString(),
      openwaQrUpdatedAt: json['openwa_qr_updated_at']?.toString(),
      dryRunMode: json['dry_run_mode'] == true,
      pendingCommand: json['pending_command']?.toString(),
      pendingCommandAt: json['pending_command_at']?.toString(),
      lastCommandResult: json['last_command_result']?.toString(),
      capabilities: json['capabilities'] is Map
          ? Map<String, dynamic>.from(json['capabilities'] as Map)
          : const <String, dynamic>{},
    );
  }
}

class PrintPricingRule {
  final String id;
  final String paperSize;
  final String colorMode;
  final BigInt pricePerPage;
  final BigInt duplexDiscountPerPage;
  final bool isActive;

  const PrintPricingRule({
    required this.id,
    required this.paperSize,
    required this.colorMode,
    required this.pricePerPage,
    required this.duplexDiscountPerPage,
    required this.isActive,
  });

  factory PrintPricingRule.fromJson(Map<String, dynamic> json) {
    return PrintPricingRule(
      id: (json['id'] ?? '').toString(),
      paperSize: (json['paper_size'] ?? 'a4').toString(),
      colorMode: (json['color_mode'] ?? 'color').toString(),
      pricePerPage: parseBigIntStrict(json['price_per_page']),
      duplexDiscountPerPage: parseBigIntStrict(json['duplex_discount_per_page']),
      isActive: json['is_active'] != false,
    );
  }
}

class PrintJob {
  final String id;
  final String jobCode;
  final String source;
  final String? deviceId;
  final String? customerName;
  final String? customerPhone;
  final String? customerNote;
  final String fileName;
  final String fileMime;
  final BigInt fileSizeBytes;
  final String fileObjectKey;
  final int detectedPageCount;
  final String paperSize;
  final String colorMode;
  final String quality;
  final int copies;
  final String orientation;
  final String fit;
  final bool borderless;
  final bool duplex;
  final String? pageRange;
  final int pagesToPrint;
  final BigInt unitPricePerPage;
  final BigInt discountAmount;
  final BigInt totalPrice;
  final String status;
  final String? rejectReason;
  final String? errorMessage;
  final String? financeAccountId;
  final String? financeTransactionId;
  final String? printedAt;
  final String? fileDeletedAt;
  final String createdAt;

  const PrintJob({
    required this.id,
    required this.jobCode,
    required this.source,
    this.deviceId,
    this.customerName,
    this.customerPhone,
    this.customerNote,
    required this.fileName,
    required this.fileMime,
    required this.fileSizeBytes,
    required this.fileObjectKey,
    required this.detectedPageCount,
    required this.paperSize,
    required this.colorMode,
    required this.quality,
    required this.copies,
    required this.orientation,
    required this.fit,
    required this.borderless,
    required this.duplex,
    this.pageRange,
    required this.pagesToPrint,
    required this.unitPricePerPage,
    required this.discountAmount,
    required this.totalPrice,
    required this.status,
    this.rejectReason,
    this.errorMessage,
    this.financeAccountId,
    this.financeTransactionId,
    this.printedAt,
    this.fileDeletedAt,
    required this.createdAt,
  });

  factory PrintJob.fromJson(Map<String, dynamic> json) {
    return PrintJob(
      id: (json['id'] ?? '').toString(),
      jobCode: (json['job_code'] ?? '').toString(),
      source: (json['source'] ?? 'whatsapp').toString(),
      deviceId: json['device_id']?.toString(),
      customerName: json['customer_name']?.toString(),
      customerPhone: json['customer_phone']?.toString(),
      customerNote: json['customer_note']?.toString(),
      fileName: (json['file_name'] ?? 'document').toString(),
      fileMime: (json['file_mime'] ?? 'application/pdf').toString(),
      fileSizeBytes: parseBigIntStrict(json['file_size_bytes']),
      fileObjectKey: (json['file_object_key'] ?? '').toString(),
      detectedPageCount: (json['detected_page_count'] as num?)?.toInt() ?? 1,
      paperSize: (json['paper_size'] ?? 'a4').toString(),
      colorMode: (json['color_mode'] ?? 'color').toString(),
      quality: (json['quality'] ?? 'normal').toString(),
      copies: (json['copies'] as num?)?.toInt() ?? 1,
      orientation: (json['orientation'] ?? 'auto').toString(),
      fit: (json['fit'] ?? 'contain').toString(),
      borderless: json['borderless'] == true,
      duplex: json['duplex'] == true,
      pageRange: json['page_range']?.toString(),
      pagesToPrint: (json['pages_to_print'] as num?)?.toInt() ?? 1,
      unitPricePerPage: parseBigIntStrict(json['unit_price_per_page']),
      discountAmount: parseBigIntStrict(json['discount_amount']),
      totalPrice: parseBigIntStrict(json['total_price']),
      status: (json['status'] ?? 'pending_approval').toString(),
      rejectReason: json['reject_reason']?.toString(),
      errorMessage: json['error_message']?.toString(),
      financeAccountId: json['finance_account_id']?.toString(),
      financeTransactionId: json['finance_transaction_id']?.toString(),
      printedAt: json['printed_at']?.toString(),
      fileDeletedAt: json['file_deleted_at']?.toString(),
      createdAt: (json['created_at'] ?? '').toString(),
    );
  }
}

class PrintJobsSummary {
  final int pendingApproval;
  final int queued;
  final int printing;
  final int failed;
  final int printedToday;
  final BigInt revenueToday;

  const PrintJobsSummary({
    required this.pendingApproval,
    required this.queued,
    required this.printing,
    this.failed = 0,
    required this.printedToday,
    required this.revenueToday,
  });

  factory PrintJobsSummary.fromJson(Map<String, dynamic> json) {
    return PrintJobsSummary(
      pendingApproval: (json['pending_approval'] as num?)?.toInt() ?? 0,
      queued: (json['queued'] as num?)?.toInt() ?? 0,
      printing: (json['printing'] as num?)?.toInt() ?? 0,
      failed: (json['failed'] as num?)?.toInt() ?? 0,
      printedToday: (json['printed_today'] as num?)?.toInt() ?? 0,
      revenueToday: parseBigIntStrict(json['revenue_today']),
    );
  }
}

class PrintJobsBundle {
  final List<PrintDevice> devices;
  final List<PrintPricingRule> pricingRules;
  final List<PrintJob> jobs;
  final PrintJobsSummary summary;
  final List<Map<String, dynamic>> financeAccounts;

  const PrintJobsBundle({
    required this.devices,
    required this.pricingRules,
    required this.jobs,
    required this.summary,
    required this.financeAccounts,
  });
}
