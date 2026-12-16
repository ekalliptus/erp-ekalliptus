import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/network/api_client.dart';
import '../../core/providers/app_providers.dart';
import '../../core/theme/eucalyptus_theme.dart';
import '../../core/utils/formatters.dart';
import '../printer/qr_matrix_widget.dart';

/// The shop's QRIS for one amount, as the server makes it; asked once while the sheet is open.
final posQrisProvider =
    FutureProvider.autoDispose.family<Map<String, dynamic>, int>((ref, amount) {
  return ref.read(apiClientProvider).fetchPosQris(amount);
});

/// The QR the customer scans: it already carries [amount], so their app fills it in.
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

/// The QRIS part of the payment sheet: the code, or why there is none.
class PosQrisPanel extends ConsumerWidget {
  const PosQrisPanel({super.key, required this.amount});

  final int amount;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final t = EucalyptusTokens.of(context);
    final text = Theme.of(context).textTheme;
    final qris = ref.watch(posQrisProvider(amount));
    final hint = Text(
      'Pelanggan scan dengan aplikasi bank atau e-wallet; nominal ${formatRupiah(amount)} terisi otomatis. Tekan terima setelah notifikasi uang masuk.',
      textAlign: TextAlign.center,
      style: text.bodySmall,
    );
    return qris.when(
      loading: () => Column(
        children: [
          Container(
            width: 232,
            height: 232,
            decoration: BoxDecoration(
              color: t.surfaceSubtle,
              borderRadius: BorderRadius.circular(12),
            ),
            alignment: Alignment.center,
            child: CircularProgressIndicator(color: t.accent),
          ),
          const SizedBox(height: 8),
          hint,
        ],
      ),
      data: (body) => Column(
        children: [
          PosQrisCode(
            data: '${body['qris']}',
            merchantName: body['merchant_name']?.toString(),
          ),
          const SizedBox(height: 8),
          hint,
        ],
      ),
      error: (err, _) {
        // Without a shop QRIS the customer scans the one at the counter and types the total.
        final missing = err is ApiException && err.statusCode == 503;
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
                    ? 'QRIS toko belum diatur, jadi QR berisi nominal belum bisa dibuat. Minta pelanggan membayar ${formatRupiah(amount)} lewat QRIS di meja kasir.'
                    : 'QR tidak bisa dimuat. Periksa koneksi.',
                textAlign: TextAlign.center,
                style: text.bodySmall,
              ),
              if (!missing)
                TextButton(
                  onPressed: () => ref.invalidate(posQrisProvider(amount)),
                  child: const Text('Coba lagi'),
                ),
            ],
          ),
        );
      },
    );
  }
}
