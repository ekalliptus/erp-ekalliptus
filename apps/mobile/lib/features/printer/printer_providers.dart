import 'package:flutter_riverpod/flutter_riverpod.dart';
import '../../core/providers/app_providers.dart';
import 'printer_models.dart';
import 'printer_maintenance.dart';
import 'printer_repository.dart';

final printerRepositoryProvider = Provider<PrinterRepository>((ref) {
  return PrinterRepository(ref.watch(apiClientProvider));
});

final printerStatusFilterProvider = StateProvider<String>((ref) => 'all');
final printerSourceFilterProvider = StateProvider<String>((ref) => 'all');
final printerSearchQueryProvider = StateProvider<String>((ref) => '');

final printerDashboardProvider =
    FutureProvider.autoDispose.family<PrintJobsBundle, bool>((ref, canViewFinance) async {
  final status = ref.watch(printerStatusFilterProvider);
  final source = ref.watch(printerSourceFilterProvider);
  final query = ref.watch(printerSearchQueryProvider);
  final repo = ref.watch(printerRepositoryProvider);
  return repo.fetchDashboard(
    status: status,
    source: source,
    query: query,
    includeFinanceAccounts: canViewFinance,
  );
});

/// The maintenance state of one printer, refreshed while a command is in progress.
final printerMaintenanceProvider =
    FutureProvider.autoDispose.family<PrintMaintenanceOverview, String>((ref, deviceId) async {
  final repo = ref.watch(printerRepositoryProvider);
  return repo.fetchMaintenance(deviceId);
});

final pendingPrintApprovalCountProvider = FutureProvider.autoDispose<int>((ref) async {
  final repo = ref.watch(printerRepositoryProvider);
  return repo.fetchPendingApprovalCount();
});
