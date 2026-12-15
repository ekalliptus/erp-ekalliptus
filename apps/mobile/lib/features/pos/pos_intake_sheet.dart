import 'package:flutter/material.dart';

import '../../core/theme/eucalyptus_theme.dart';
import '../../core/utils/formatters.dart';
import 'pos_jobs.dart';

/// Bottom sheet that takes in the unit: who brought it, what it is, and what is wrong with it.
class PosIntakeSheet extends StatefulWidget {
  const PosIntakeSheet({
    super.key,
    required this.forDiagnosis,
    required this.total,
    this.estimate,
    this.busy = false,
  });

  /// True when the job waits for a technician and nothing is charged yet.
  final bool forDiagnosis;
  final int total;

  /// What a job that waits for diagnosis is expected to cost.
  final (int, int)? estimate;
  final bool busy;

  @override
  State<PosIntakeSheet> createState() => _PosIntakeSheetState();
}

class _PosIntakeSheetState extends State<PosIntakeSheet> {
  final _formKey = GlobalKey<FormState>();
  final _nameCtrl = TextEditingController();
  final _phoneCtrl = TextEditingController();
  final _deviceCtrl = TextEditingController();
  final _serialCtrl = TextEditingController();
  final _complaintCtrl = TextEditingController();
  final _receivedCtrl = TextEditingController();
  bool _tried = false;

  @override
  void dispose() {
    for (final controller in [
      _nameCtrl,
      _phoneCtrl,
      _deviceCtrl,
      _serialCtrl,
      _complaintCtrl,
      _receivedCtrl,
    ]) {
      controller.dispose();
    }
    super.dispose();
  }

  PosIntake get _form => PosIntake(
        customerName: _nameCtrl.text,
        phone: _phoneCtrl.text,
        deviceLabel: _deviceCtrl.text,
        serial: _serialCtrl.text,
        complaint: _complaintCtrl.text,
        receivedWith: _receivedCtrl.text,
      );

  void _submit() {
    setState(() => _tried = true);
    if (intakeError(_form) != null) return;
    Navigator.of(context).pop(_form);
  }

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    final error = _tried ? intakeError(_form) : null;
    Widget field(String label, TextEditingController controller,
        {int? maxLength, TextInputType? type, int? lines, String? hint}) {
      return Padding(
        padding: const EdgeInsets.only(bottom: 10),
        child: TextFormField(
          controller: controller,
          maxLength: maxLength,
          keyboardType: type,
          minLines: lines,
          maxLines: lines,
          decoration: InputDecoration(
            labelText: label,
            hintText: hint,
            border: const OutlineInputBorder(),
            counterText: '',
          ),
        ),
      );
    }

    return Padding(
      padding: EdgeInsets.only(
        left: 16,
        right: 16,
        top: 16,
        bottom: MediaQuery.viewInsetsOf(context).bottom + 16,
      ),
      // The total and the buttons stay on screen; on a small phone the form alone fills it.
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Flexible(
            child: SingleChildScrollView(
              child: Form(
                key: _formKey,
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Row(
                      children: [
                        Icon(Icons.devices_rounded, color: t.accent, size: 22),
                        const SizedBox(width: 8),
                        Expanded(
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Text('Work order',
                                  style: Theme.of(context).textTheme.bodySmall),
                              Text(
                                widget.forDiagnosis
                                    ? 'Terima unit untuk diagnosa'
                                    : 'Siapa yang membawa unit ini?',
                                style: Theme.of(context)
                                    .textTheme
                                    .titleLarge
                                    ?.copyWith(fontWeight: FontWeight.w700),
                              ),
                            ],
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: 12),
                    field('Nama pelanggan', _nameCtrl, maxLength: 120),
                    field('Nomor WhatsApp (opsional)', _phoneCtrl,
                        maxLength: 32, type: TextInputType.phone),
                    field('Perangkat', _deviceCtrl,
                        maxLength: 120, hint: 'Contoh: Asus VivoBook X441'),
                    field('Nomor seri (opsional)', _serialCtrl, maxLength: 80),
                    field('Keluhan', _complaintCtrl,
                        maxLength: 1000,
                        lines: 3,
                        hint: 'Contoh: beberapa tombol keyboard mati'),
                    field('Kelengkapan yang dibawa (opsional)', _receivedCtrl,
                        maxLength: 300, hint: 'Contoh: charger, tas'),
                  ],
                ),
              ),
            ),
          ),
          Container(
            padding: const EdgeInsets.all(12),
            decoration: BoxDecoration(
              color: t.accentSoft,
              borderRadius: BorderRadius.circular(t.radiusMd),
              border: Border.all(color: t.accent.withValues(alpha: 0.35)),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                // A price range is wide: it drops under the label instead of squeezing it.
                Wrap(
                  alignment: WrapAlignment.spaceBetween,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  spacing: 12,
                  runSpacing: 2,
                  children: [
                    Text(
                      widget.forDiagnosis
                          ? 'Perkiraan biaya'
                          : 'Total yang akan ditagih',
                      style: Theme.of(context)
                          .textTheme
                          .bodyMedium
                          ?.copyWith(fontWeight: FontWeight.w600),
                    ),
                    Text(
                      widget.forDiagnosis && widget.estimate != null
                          ? '${formatRupiah(widget.estimate!.$1)} - ${formatRupiah(widget.estimate!.$2)}'
                          : formatRupiah(widget.total),
                      style: Theme.of(context).textTheme.titleLarge?.copyWith(
                        fontWeight: FontWeight.w800,
                        fontFeatures: const [FontFeature.tabularFigures()],
                      ),
                    ),
                  ],
                ),
                if (widget.forDiagnosis)
                  Text(
                    'Harga pasti ditetapkan setelah teknisi memeriksa unit. Belum ada pembayaran.',
                    style: Theme.of(context).textTheme.bodySmall,
                  ),
              ],
            ),
          ),
          if (error != null)
            Padding(
              padding: const EdgeInsets.only(top: 10),
              child: Text(
                error,
                key: const ValueKey('intake-error'),
                style: Theme.of(context)
                    .textTheme
                    .bodySmall
                    ?.copyWith(color: t.danger),
              ),
            ),
          const SizedBox(height: 14),
          Row(
            children: [
              Expanded(
                child: OutlinedButton(
                  onPressed: () => Navigator.of(context).pop(),
                  style: OutlinedButton.styleFrom(
                    minimumSize: const Size.fromHeight(48),
                  ),
                  child: const Text('Kembali'),
                ),
              ),
              const SizedBox(width: 10),
              Expanded(
                flex: 2,
                child: FilledButton(
                  key: const ValueKey('intake-submit'),
                  onPressed: widget.busy ? null : _submit,
                  style: FilledButton.styleFrom(
                    minimumSize: const Size.fromHeight(48),
                  ),
                  child: Text(widget.busy
                      ? 'Menyimpan'
                      : widget.forDiagnosis
                          ? 'Simpan, tunggu diagnosa'
                          : 'Lanjut ke pembayaran'),
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }
}
