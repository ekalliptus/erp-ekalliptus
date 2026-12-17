import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/network/api_client.dart';
import '../../core/providers/app_providers.dart';
import '../../core/theme/eucalyptus_theme.dart';
import '../../core/utils/formatters.dart';
import '../printer/qr_matrix_widget.dart';

/// The QR the customer scans: it already carries the amount, so their app fills it in.
class PosQrisCode extends StatelessWidget {
  const PosQrisCode({super.key, required this.data, this.merchantName});

  final String data;
  final String? merchantName;

  @override
  Widget build(BuildContext context) {
    return Column(
      children: [
        // White behind the code in both themes: a scanner needs the contrast.
        QrMatrixWidget(data: data, size: 232),
        if (merchantName != null) ...[
          const SizedBox(height: 4),
          Text(merchantName!,
              style: Theme.of(context)
                  .textTheme
                  .labelLarge
                  ?.copyWith(fontWeight: FontWeight.w700)),
        ],
      ],
    );
  }
}

/// Only an unambiguous merchant notification can trigger automatic checkout.
class PosQrisPanel extends ConsumerStatefulWidget {
  const PosQrisPanel({
    super.key,
    required this.amount,
    required this.onPayment,
    required this.onPaid,
    this.booking = false,
  });

  final int amount;

  /// True while the sale is being saved: the sheet closing then is not walking away.
  final bool booking;

  /// The payment that is open, or null when none could be opened; for a confirmation by hand.
  final ValueChanged<Map<String, dynamic>?> onPayment;

  /// Called once when the phone reported the money: the sheet books the sale.
  final VoidCallback onPaid;

  @override
  ConsumerState<PosQrisPanel> createState() => _PosQrisPanelState();
}

class _PosQrisPanelState extends ConsumerState<PosQrisPanel> {
  Map<String, dynamic>? _payment;
  Object? _error;
  String _status = 'pending';
  Timer? _timer;
  bool _checking = false;
  late final ApiClient _api;

  @override
  void initState() {
    super.initState();
    _api = ref.read(apiClientProvider);
    _open();
  }

  @override
  void dispose() {
    _timer?.cancel();
    final payment = _payment;
    // The server refuses when the money already arrived, so asking is always safe.
    if (payment != null && _status == 'pending' && !widget.booking) {
      unawaited(_api
          .cancelQrisPayment('${payment['id']}')
          .then((_) {}, onError: (_) {}));
    }
    super.dispose();
  }

  Future<void> _open() async {
    _timer?.cancel();
    setState(() {
      _payment = null;
      _error = null;
      _status = 'pending';
    });
    try {
      final payment = await _api.openQrisPayment(widget.amount);
      if (!mounted ||
          payment['amount'] != widget.amount ||
          payment['gross_amount'] != widget.amount ||
          payment['status'] != 'pending' ||
          payment['qris'] is! String ||
          payment['id'] is! String) {
        if (payment['id'] is String) {
          await _api.cancelQrisPayment(payment['id']);
        }
        if (!mounted) return;
        throw const ApiException('QRIS tidak cocok.');
      }
      setState(() => _payment = payment);
      widget.onPayment(payment);
      _timer = Timer.periodic(const Duration(seconds: 2), (_) => _look());
    } catch (err) {
      if (!mounted) return;
      setState(() => _error = err);
      widget.onPayment(
          err is ApiException && err.statusCode == 503 ? const {} : null);
    }
  }

  Future<void> _look() async {
    final payment = _payment;
    if (payment == null || _checking || widget.booking) return;
    _checking = true;
    try {
      final latest = await _api.fetchQrisPayment('${payment['id']}');
      if (!mounted || _status != 'pending') return;
      if (latest['id'] != payment['id']) return;
      if (latest['auto_match'] == false && payment['auto_match'] == true) {
        setState(() => payment['auto_match'] = false);
      }
      final status = '${latest['status']}';
      if (status == 'pending') return;
      _timer?.cancel();
      if (status == 'paid' && latest['sale_id'] != null) {
        // Booked somewhere else, as by the cashier on the web: nothing left to charge here.
        setState(() => _status = 'booked');
        widget.onPayment(null);
        return;
      }
      setState(() => _status = status);
      if (status == 'paid' &&
          latest['confirmed_via'] == 'relay' &&
          latest['sale_id'] == null &&
          payment['auto_match'] == true &&
          latest['gross_amount'] == widget.amount) {
        widget.onPaid();
      } else {
        widget.onPayment(null);
      }
    } catch (_) {
      // A missed look is tried again two seconds later.
    } finally {
      _checking = false;
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    final text = Theme.of(context).textTheme;
    final payment = _payment;
    final error = _error;
    if (error != null) {
      // Without a shop QRIS the customer scans the one at the counter and types the total.
      final missing = error is ApiException && error.statusCode == 503;
      return Container(
        width: double.infinity,
        padding: const EdgeInsets.all(12),
        decoration: BoxDecoration(
          color: t.surfaceSubtle,
          borderRadius: BorderRadius.circular(t.radiusMd),
        ),
        child: Column(
          children: [
            Text(
              missing
                  ? 'QRIS toko belum diatur, jadi QR berisi nominal belum bisa dibuat. Minta pelanggan membayar ${formatRupiah(widget.amount)} lewat QRIS di meja kasir.'
                  : 'QR tidak bisa dibuat. Periksa koneksi.',
              textAlign: TextAlign.center,
              style: text.bodySmall,
            ),
            if (!missing)
              TextButton(onPressed: _open, child: const Text('Coba lagi')),
          ],
        ),
      );
    }
    if (payment == null) {
      return Container(
        width: 232,
        height: 232,
        decoration: BoxDecoration(
          color: t.surfaceSubtle,
          borderRadius: BorderRadius.circular(12),
        ),
        alignment: Alignment.center,
        child: CircularProgressIndicator(color: t.accent),
      );
    }
    final Widget state;
    if (_status == 'booked') {
      state = Text('Penjualan ini sudah dicatat di perangkat lain. Tutup lembar ini.',
          textAlign: TextAlign.center,
          style: text.bodyMedium
              ?.copyWith(color: t.success, fontWeight: FontWeight.w700));
    } else if (_status == 'paid') {
      state = Text('Pembayaran diterima. Menyimpan penjualan…',
          textAlign: TextAlign.center,
          style: text.bodyMedium
              ?.copyWith(color: t.success, fontWeight: FontWeight.w700));
    } else if (_status == 'pending' && payment['auto_match'] != true) {
      state = Text(
          'Periksa mutasi DANA. Cocokkan nominal dan referensi sebelum konfirmasi manual.',
          textAlign: TextAlign.center,
          style: text.bodySmall);
    } else if (_status == 'pending') {
      state = Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Padding(
            padding: const EdgeInsets.only(top: 2, right: 8),
            child: SizedBox(
                width: 14,
                height: 14,
                child:
                    CircularProgressIndicator(strokeWidth: 2, color: t.accent)),
          ),
          Expanded(
            child: Text(
              'Menunggu pembayaran. Terima manual hanya setelah uang masuk di DANA.',
              style: text.bodySmall,
            ),
          ),
        ],
      );
    } else {
      state = Column(
        children: [
          Text('QR kedaluwarsa.',
              style: text.bodySmall?.copyWith(color: t.danger)),
          TextButton(onPressed: _open, child: const Text('Buat QR baru')),
        ],
      );
    }
    return Column(
      children: [
        if (_status == 'pending')
          PosQrisCode(
            data: '${payment['qris']}',
            merchantName: payment['merchant_name']?.toString(),
          ),
        const SizedBox(height: 8),
        state,
      ],
    );
  }
}
