/// What the printer maintenance tab shows and when it lets the user run something.
///
/// Kept free of widgets so it can be checked on its own.
library;

const List<String> maintenanceActions = [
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

enum MaintenanceStatus { queued, running, succeeded, failed, needsScan, unknown }

const Map<String, String> _actionLabels = {
  'clean_1': 'Bersihkan nozzle (tingkat 1)',
  'clean_2': 'Bersihkan nozzle (tingkat 2)',
  'clean_3': 'Bersihkan nozzle (tingkat 3)',
  'verify_page': 'Cetak halaman verifikasi',
  'quality_report': 'Cetak halaman uji kualitas cetak',
  'align': 'Selaraskan kepala cetak',
  'status_report': 'Cetak laporan status printer',
  'paper_feed_clean': 'Bersihkan roda penarik kertas',
  'smear_clean': 'Bersihkan noda pada hasil cetak',
};

const Map<String, String> _actionNotes = {
  'clean_1':
      'Untuk garis-garis halus atau warna yang pudar. Memakai sedikit tinta dan tidak memakai kertas.',
  'clean_2': 'Pembersihan lebih dalam, bila hasil tingkat 1 belum bersih. Memakai lebih banyak tinta.',
  'clean_3': 'Pembersihan paling dalam, bila tingkat 1 dan 2 belum membantu. Memakai tinta paling banyak.',
  'verify_page':
      'Mencetak satu halaman untuk melihat apakah hasil setelah pembersihan sudah bersih. Memakai satu lembar kertas.',
  'quality_report':
      'Mencetak satu halaman pola warna dan garis untuk memeriksa kualitas cetak. Memakai satu lembar kertas.',
  'align':
      'Mencetak satu halaman penyelarasan. Setelah itu halaman harus dipindai di printer untuk menyelesaikannya.',
  'status_report':
      'Mencetak informasi printer, jaringan, dan perkiraan tinta. Memakai satu lembar kertas.',
  'paper_feed_clean': 'Membersihkan roda yang menarik kertas, bila kertas sering macet atau miring.',
  'smear_clean': 'Membersihkan tinta yang menempel di dalam printer, bila hasil cetak bernoda.',
};

/// Groups shown as headings, each with the actions listed under it.
const List<({String title, List<String> actions})> maintenanceGroups = [
  (title: 'Periksa hasil cetak', actions: ['quality_report', 'verify_page']),
  (title: 'Bersihkan nozzle', actions: ['clean_1', 'clean_2', 'clean_3']),
  (title: 'Lainnya', actions: ['align', 'paper_feed_clean', 'smear_clean', 'status_report']),
];

String maintenanceActionLabel(String action) =>
    _actionLabels[action] ?? action.replaceAll('_', ' ');

String maintenanceActionNote(String action) =>
    _actionNotes[action] ?? 'Jalankan perawatan ini pada printer.';

String maintenanceStatusLabel(MaintenanceStatus status) => switch (status) {
  MaintenanceStatus.queued => 'Menunggu bridge',
  MaintenanceStatus.running => 'Berjalan',
  MaintenanceStatus.succeeded => 'Selesai',
  MaintenanceStatus.failed => 'Gagal',
  MaintenanceStatus.needsScan => 'Menunggu pindai',
  MaintenanceStatus.unknown => 'Tidak diketahui',
};

/// Why an action cannot run, or `null` when it can.
String? maintenanceDisabledReason({
  required bool available,
  required bool busy,
  required bool supported,
  required bool canMaintain,
}) {
  if (!canMaintain) return 'Anda tidak memiliki izin untuk menjalankan perawatan.';
  if (!supported) return 'Printer ini tidak mendukung perawatan tersebut.';
  if (busy) return 'Masih ada perawatan yang berjalan. Tunggu sampai selesai.';
  if (!available) {
    return 'Printer sedang offline atau sedang mencetak. Nyalakan printer dan pastikan bridge tersambung.';
  }
  return null;
}

/// What the history says about a run whose result needs explaining.
String? maintenanceStatusHelp(MaintenanceStatus status) => switch (status) {
  MaintenanceStatus.queued => 'Menunggu bridge di toko mengambil perintah ini.',
  MaintenanceStatus.running => 'Printer sedang menjalankan perintah ini.',
  MaintenanceStatus.needsScan => 'Halaman penyelarasan sudah dicetak. Pindai halaman itu di printer untuk menyelesaikannya.',
  MaintenanceStatus.unknown => 'Bridge berhenti menjawab. Periksa printer sebelum mengulang perawatan ini.',
  MaintenanceStatus.succeeded || MaintenanceStatus.failed => null,
};

/// The status names the API sends, each mapped to its Dart name.
const Map<String, MaintenanceStatus> _statuses = {
  'queued': MaintenanceStatus.queued,
  'running': MaintenanceStatus.running,
  'succeeded': MaintenanceStatus.succeeded,
  'failed': MaintenanceStatus.failed,
  'needs_scan': MaintenanceStatus.needsScan,
  'unknown': MaintenanceStatus.unknown,
};

class PrintMaintenanceRun {
  final String id;
  final String action;
  final MaintenanceStatus status;
  final String? requestedByName;
  /// The request time as the server sent it; it is formatted only when shown.
  final String? requestedAt;
  final String? message;

  const PrintMaintenanceRun({
    required this.id,
    required this.action,
    required this.status,
    this.requestedByName,
    this.requestedAt,
    this.message,
  });

  factory PrintMaintenanceRun.fromJson(Map<String, dynamic> json) {
    return PrintMaintenanceRun(
      id: json['id'].toString(),
      action: (json['action'] ?? '').toString(),
      status: _statuses[json['status']] ?? MaintenanceStatus.unknown,
      requestedByName: json['requested_by_name']?.toString(),
      requestedAt: (json['requested_at'] ?? '').toString().isEmpty
          ? null
          : json['requested_at'].toString(),
      message: json['message']?.toString(),
    );
  }
}

class PrintMaintenanceOverview {
  final List<String> actions;
  final bool available;
  final bool busy;
  final List<PrintMaintenanceRun> history;

  const PrintMaintenanceOverview({
    required this.actions,
    required this.available,
    required this.busy,
    required this.history,
  });

  factory PrintMaintenanceOverview.fromJson(Map<String, dynamic> json) {
    final actions = <String>[];
    final rawActions = json['actions'];
    if (rawActions is List) {
      for (final action in rawActions) {
        final name = action.toString();
        if (maintenanceActions.contains(name)) actions.add(name);
      }
    }
    final history = <PrintMaintenanceRun>[];
    final rawHistory = json['history'];
    if (rawHistory is List) {
      for (final item in rawHistory) {
        if (item is Map) history.add(PrintMaintenanceRun.fromJson(Map<String, dynamic>.from(item)));
      }
    }
    return PrintMaintenanceOverview(
      actions: actions,
      available: json['available'] == true,
      busy: json['busy'] == true,
      history: history,
    );
  }
}
