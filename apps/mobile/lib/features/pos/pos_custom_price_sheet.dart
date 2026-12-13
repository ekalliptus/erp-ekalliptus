import 'package:flutter/material.dart';

import '../../core/theme/eucalyptus_theme.dart';
import '../../core/utils/formatters.dart';
import 'pos_cart.dart';

/// Result returned from [PosCustomPriceSheet] when the cashier confirms an item add-on.
class PosCustomPriceResult {
  const PosCustomPriceResult({
    required this.extraPrice,
    required this.addonNote,
  });

  final int extraPrice;
  final String addonNote;
}

/// Bottom sheet allowing the cashier to add an optional custom charge on top of a fixed catalog price.
class PosCustomPriceSheet extends StatefulWidget {
  const PosCustomPriceSheet({
    super.key,
    required this.name,
    required this.basePrice,
    required this.unit,
    this.initialAddon = 0,
    this.initialNote = '',
    this.isEditing = false,
  });

  final String name;
  final int basePrice;
  final String unit;
  final int initialAddon;
  final String initialNote;
  final bool isEditing;

  @override
  State<PosCustomPriceSheet> createState() => _PosCustomPriceSheetState();
}

class _PosCustomPriceSheetState extends State<PosCustomPriceSheet> {
  final _formKey = GlobalKey<FormState>();
  late final TextEditingController _addonCtrl;
  late final TextEditingController _noteCtrl;

  @override
  void initState() {
    super.initState();
    _addonCtrl = TextEditingController(
      text: widget.initialAddon > 0 ? '${widget.initialAddon}' : '',
    );
    _noteCtrl = TextEditingController(text: widget.initialNote);
    _addonCtrl.addListener(() => setState(() {}));
    _noteCtrl.addListener(() => setState(() {}));
  }

  @override
  void dispose() {
    _addonCtrl.dispose();
    _noteCtrl.dispose();
    super.dispose();
  }

  static int? _parseOptionalAddon(String raw) {
    final trimmed = raw.trim();
    if (trimmed.isEmpty) return 0;
    final stripped = trimmed.replaceAll(RegExp(r'rp|\s|\.|,', caseSensitive: false), '');
    if (RegExp(r'^0+$').hasMatch(stripped)) return 0;
    return parseRupiahInput(trimmed);
  }

  void _submit() {
    if (!_formKey.currentState!.validate()) return;
    final extra = _parseOptionalAddon(_addonCtrl.text) ?? 0;
    Navigator.of(context).pop(
      PosCustomPriceResult(
        extraPrice: extra,
        addonNote: _noteCtrl.text.trim(),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    final extra = _parseOptionalAddon(_addonCtrl.text) ?? 0;
    final totalUnit = computeCatalogUnitPrice(widget.basePrice, extra);
    final previewName = formatCatalogLineName(widget.name, _noteCtrl.text);

    return Padding(
      padding: EdgeInsets.only(
        left: 16,
        right: 16,
        top: 16,
        bottom: MediaQuery.viewInsetsOf(context).bottom + 16,
      ),
      child: SingleChildScrollView(
        child: Form(
          key: _formKey,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  Icon(Icons.build_circle_outlined, color: t.accent, size: 22),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          widget.isEditing ? 'Ubah Biaya Tambahan' : 'Patokan + Biaya Tambahan',
                          style: Theme.of(context).textTheme.bodySmall,
                        ),
                        Text(
                          widget.name,
                          maxLines: 2,
                          overflow: TextOverflow.ellipsis,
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
              Container(
                padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
                decoration: BoxDecoration(
                  color: t.surface,
                  borderRadius: BorderRadius.circular(t.radiusMd),
                  border: Border.all(color: t.border),
                ),
                child: Row(
                  children: [
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            'Harga patokan (fixed)',
                            style: Theme.of(context).textTheme.bodySmall,
                          ),
                          Text(
                            'per ${widget.unit}',
                            style: Theme.of(context).textTheme.labelSmall,
                          ),
                        ],
                      ),
                    ),
                    Text(
                      formatRupiah(widget.basePrice),
                      style: Theme.of(context).textTheme.titleMedium?.copyWith(
                        fontWeight: FontWeight.w800,
                        fontFeatures: const [FontFeature.tabularFigures()],
                      ),
                    ),
                  ],
                ),
              ),
              const SizedBox(height: 10),
              TextFormField(
                controller: _addonCtrl,
                autofocus: true,
                keyboardType: TextInputType.number,
                decoration: const InputDecoration(
                  labelText: 'Biaya tambahan custom (Rp)',
                  hintText: '0 (kosongkan jika hanya harga patokan)',
                ),
                validator: (v) {
                  if (_parseOptionalAddon(v ?? '') == null) {
                    return 'Masukkan nominal biaya tambahan yang valid.';
                  }
                  return null;
                },
              ),
              const SizedBox(height: 10),
              TextFormField(
                controller: _noteCtrl,
                maxLength: 80,
                decoration: const InputDecoration(
                  labelText: 'Keterangan tambahan / sparepart (opsional)',
                  hintText: 'Contoh: Baterai ori / SSD',
                  counterText: '',
                ),
              ),
              const SizedBox(height: 12),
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
                    Row(
                      children: [
                        Text(
                          'Total per ${widget.unit}',
                          style: Theme.of(context).textTheme.bodyMedium?.copyWith(
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                        const Spacer(),
                        Text(
                          formatRupiah(totalUnit),
                          style: Theme.of(context).textTheme.titleLarge?.copyWith(
                            fontWeight: FontWeight.w800,
                            fontFeatures: const [FontFeature.tabularFigures()],
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: 4),
                    Text(
                      'Patokan ${formatRupiah(widget.basePrice)} + Tambahan ${formatRupiah(extra)}',
                      style: Theme.of(context).textTheme.bodySmall,
                    ),
                    if (_noteCtrl.text.trim().isNotEmpty) ...[
                      const SizedBox(height: 2),
                      Text(
                        'Di struk: $previewName',
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: Theme.of(context)
                            .textTheme
                            .bodySmall
                            ?.copyWith(fontWeight: FontWeight.w600),
                      ),
                    ],
                  ],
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
                      child: const Text('Batal'),
                    ),
                  ),
                  const SizedBox(width: 10),
                  Expanded(
                    flex: 2,
                    child: FilledButton(
                      onPressed: _submit,
                      style: FilledButton.styleFrom(
                        minimumSize: const Size.fromHeight(48),
                      ),
                      child: Text(
                        widget.isEditing ? 'Simpan perubahan' : 'Tambah ke keranjang',
                      ),
                    ),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}
