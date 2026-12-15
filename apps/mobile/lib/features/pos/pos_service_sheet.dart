import 'package:flutter/material.dart';

import '../../core/theme/eucalyptus_theme.dart';
import '../../core/utils/formatters.dart';
import 'pos_catalog.dart';
import 'pos_jobs.dart';
import 'service_pricing.dart';

/// What the options sheet hands back: the job as picked, and whether it waits for a technician.
class PosServiceResult {
  const PosServiceResult({required this.job, this.forDiagnosis = false});

  final PosJob job;
  final bool forDiagnosis;
}

/// Bottom sheet where the cashier picks the options of a repair job and sees its price change live.
class PosServiceSheet extends StatefulWidget {
  const PosServiceSheet({
    super.key,
    required this.product,
    required this.parts,
    this.initial,
    this.basis = 'base',
    this.isEditing = false,
  });

  final PosProduct product;

  /// Products that can be fitted on the job.
  final List<PosProduct> parts;
  final PosJob? initial;
  final String basis;
  final bool isEditing;

  @override
  State<PosServiceSheet> createState() => _PosServiceSheetState();
}

class _PosServiceSheetState extends State<PosServiceSheet> {
  late List<String> _optionIds;
  late bool _ownPart;
  late final TextEditingController _noteCtrl;
  late List<PosServicePart> _parts;
  PosProduct? _partPick;

  ServiceDefinition get _def => widget.product.serviceDefinition;

  PosJob get _job => PosJob(
        serviceId: widget.product.id,
        optionIds: _optionIds,
        customerSuppliedPart: _ownPart,
        technicianNote: _noteCtrl.text,
        parts: _ownPart ? const [] : _parts,
      );

  List<PosProduct> get _partOptions =>
      widget.parts.where((p) => !p.isService && p.price > 0).toList();

  @override
  void initState() {
    super.initState();
    final initial = widget.initial;
    _optionIds = List.of(initial?.optionIds ?? defaultOptionIds(_def));
    _ownPart = initial?.customerSuppliedPart ?? false;
    _noteCtrl = TextEditingController(text: initial?.technicianNote ?? '');
    _parts = List.of(initial?.parts ?? const <PosServicePart>[]);
  }

  @override
  void dispose() {
    _noteCtrl.dispose();
    super.dispose();
  }

  void _tap(ModifierGroup group, String optionId) {
    setState(() {
      _optionIds = chooseOption(_def, _optionIds, group.id, optionId);
    });
  }

  void _addPart() {
    final product = _partPick;
    if (product == null) return;
    setState(() {
      final existing =
          _parts.where((p) => p.inventoryItemId == product.id).firstOrNull;
      if (existing != null) {
        existing.qty += 1;
      } else {
        _parts.add(PosServicePart(
          inventoryItemId: product.id,
          name: product.name,
          qty: 1,
          unitPrice: product.price,
        ));
      }
      _partPick = null;
    });
  }

  void _finish({bool forDiagnosis = false}) {
    final result = priceService(_def, _optionIds, basis: widget.basis);
    if (result.price == null || _noteCtrl.text.length > 500) return;
    Navigator.of(context)
        .pop(PosServiceResult(job: _job, forDiagnosis: forDiagnosis));
  }

  Widget _group(ModifierGroup group) {
    final t = EucalyptusTokens.of(context);
    final chips = [
      for (final option in group.options)
        Padding(
          padding: const EdgeInsets.only(right: 6, bottom: 6),
          child: ChoiceChip(
            key: ValueKey('option-${option.id}'),
            label: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Flexible(
                  child: Text(option.name,
                      maxLines: 2, overflow: TextOverflow.ellipsis),
                ),
                const SizedBox(width: 6),
                Text(
                  optionBadge(_def, option),
                  style: Theme.of(context).textTheme.labelSmall?.copyWith(
                      fontWeight: FontWeight.w700,
                      fontFeatures: const [FontFeature.tabularFigures()]),
                ),
              ],
            ),
            selected: _optionIds.contains(option.id),
            // 48 px tall, so one thumb lands on it.
            materialTapTargetSize: MaterialTapTargetSize.padded,
            onSelected: (_) => _tap(group, option.id),
          ),
        ),
    ];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            Expanded(
              child: Text(group.name,
                  style: Theme.of(context)
                      .textTheme
                      .bodyMedium
                      ?.copyWith(fontWeight: FontWeight.w600)),
            ),
            Text(
              group.required
                  ? (group.selection == 'single'
                      ? 'Wajib, pilih satu'
                      : 'Wajib')
                  : 'Opsional',
              style: Theme.of(context)
                  .textTheme
                  .labelSmall
                  ?.copyWith(color: t.textMuted),
            ),
          ],
        ),
        const SizedBox(height: 4),
        Wrap(children: chips),
      ],
    );
  }

  Widget _partRow(PosServicePart part) {
    final t = EucalyptusTokens.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 4),
      child: Row(
        children: [
          Expanded(
            child:
                Text(part.name, maxLines: 1, overflow: TextOverflow.ellipsis),
          ),
          IconButton(
            tooltip: 'Kurangi ${part.name}',
            onPressed: () => setState(() {
              part.qty -= 1;
              _parts.removeWhere((p) => p.qty <= 0);
            }),
            icon: const Icon(Icons.remove_circle_outline_rounded, size: 20),
          ),
          Text('${part.qty}',
              style: Theme.of(context)
                  .textTheme
                  .bodyMedium
                  ?.copyWith(fontWeight: FontWeight.w700)),
          IconButton(
            tooltip: 'Tambah ${part.name}',
            onPressed: () => setState(() => part.qty += 1),
            icon: const Icon(Icons.add_circle_outline_rounded, size: 20),
          ),
          SizedBox(
            width: 96,
            child: Text(
              formatRupiah(part.total),
              textAlign: TextAlign.right,
              style: Theme.of(context)
                  .textTheme
                  .bodySmall
                  ?.copyWith(color: t.textSecondary),
            ),
          ),
        ],
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = EucalyptusTokens.of(context);
    final def = _def;
    final known = {
      for (final g in def.modifierGroups)
        for (final o in g.options) o.id
    };
    final result = priceService(def, _optionIds.where(known.contains).toList(),
        basis: widget.basis);
    final labor = result.price?.unitPrice ?? 0;
    final partsTotal = _parts.fold<int>(0, (sum, part) => sum + part.total);
    final total = labor + (_ownPart ? 0 : partsTotal);
    final canConfirm = result.price != null && _noteCtrl.text.length <= 500;

    return Padding(
      padding: EdgeInsets.only(
        left: 16,
        right: 16,
        top: 16,
        bottom: MediaQuery.viewInsetsOf(context).bottom + 16,
      ),
      // The total and the buttons stay on screen: on a small phone the options alone fill it.
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Flexible(
            child: SingleChildScrollView(
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Row(
                    children: [
                      Icon(Icons.build_circle_outlined,
                          color: t.accent, size: 22),
                      const SizedBox(width: 8),
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              'Jasa dasar ${formatRupiah(widget.product.price)}',
                              style: Theme.of(context).textTheme.bodySmall,
                            ),
                            Text(
                              widget.product.name,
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
                  for (final group in def.modifierGroups) ...[
                    _group(group),
                    const SizedBox(height: 10),
                  ],
                  SwitchListTile(
                    key: const ValueKey('own-part'),
                    contentPadding: EdgeInsets.zero,
                    title: const Text('Sparepart dari customer'),
                    subtitle: Text(
                      _ownPart
                          ? 'Jasa ini dicatat tanpa sparepart dari toko.'
                          : 'Tambahkan sparepart toko yang dipasang.',
                    ),
                    value: _ownPart,
                    onChanged: (value) => setState(() => _ownPart = value),
                  ),
                  if (!_ownPart) ...[
                    for (final part in _parts) _partRow(part),
                    Row(
                      children: [
                        Expanded(
                          child: DropdownButtonFormField<PosProduct?>(
                            key: ValueKey(_partPick?.id),
                            initialValue: _partPick,
                            isExpanded: true,
                            decoration: const InputDecoration(
                              labelText: 'Sparepart',
                              border: OutlineInputBorder(),
                            ),
                            items: [
                              const DropdownMenuItem(
                                value: null,
                                child: Text('Pilih sparepart'),
                              ),
                              for (final p in _partOptions)
                                DropdownMenuItem(
                                  value: p,
                                  child: Text(
                                    '${p.name} (${formatRupiah(p.price)})',
                                    maxLines: 1,
                                    overflow: TextOverflow.ellipsis,
                                  ),
                                ),
                            ],
                            onChanged: (value) =>
                                setState(() => _partPick = value),
                          ),
                        ),
                        const SizedBox(width: 10),
                        IconButton(
                          tooltip: 'Tambah sparepart',
                          onPressed: _partPick == null ? null : _addPart,
                          icon: const Icon(Icons.add_rounded),
                        ),
                      ],
                    ),
                  ],
                  const SizedBox(height: 10),
                  TextFormField(
                    controller: _noteCtrl,
                    maxLength: 500,
                    minLines: 2,
                    maxLines: 3,
                    decoration: const InputDecoration(
                      labelText: 'Catatan teknisi (opsional)',
                      hintText: 'Contoh: tombol A, S, D mati',
                      border: OutlineInputBorder(),
                      counterText: '',
                    ),
                  ),
                ],
              ),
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
                for (final modifier
                    in result.price?.modifiers ?? const <PricedModifier>[])
                  if (modifier.priceDelta != 0)
                    Padding(
                      padding: const EdgeInsets.only(bottom: 2),
                      child: Row(
                        children: [
                          Expanded(
                            child: Text(
                              modifier.optionName,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: Theme.of(context).textTheme.bodySmall,
                            ),
                          ),
                          Text(
                            '${modifier.priceDelta < 0 ? '-' : '+'}${formatRupiah(modifier.priceDelta.abs())}',
                            style: Theme.of(context).textTheme.bodySmall,
                          ),
                        ],
                      ),
                    ),
                Row(
                  children: [
                    Expanded(
                      child: Text(
                        _ownPart || partsTotal == 0
                            ? 'Jasa'
                            : 'Jasa + sparepart',
                        style: Theme.of(context)
                            .textTheme
                            .bodyMedium
                            ?.copyWith(fontWeight: FontWeight.w600),
                      ),
                    ),
                    Text(
                      formatRupiah(total),
                      style: Theme.of(context).textTheme.titleLarge?.copyWith(
                        fontWeight: FontWeight.w800,
                        fontFeatures: const [FontFeature.tabularFigures()],
                      ),
                    ),
                  ],
                ),
                if (result.price != null)
                  Text(
                    'Estimasi pengerjaan ${formatDuration(result.price!.minutes, long: true)}',
                    style: Theme.of(context).textTheme.bodySmall,
                  ),
                if (result.error != null)
                  Text(
                    result.error!,
                    key: const ValueKey('service-error'),
                    style: Theme.of(context)
                        .textTheme
                        .bodySmall
                        ?.copyWith(color: t.danger),
                  ),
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
              if (!widget.isEditing && widget.product.diagnosisRequired) ...[
                const SizedBox(width: 10),
                Expanded(
                  child: OutlinedButton(
                    key: const ValueKey('diagnosis'),
                    onPressed:
                        canConfirm ? () => _finish(forDiagnosis: true) : null,
                    style: OutlinedButton.styleFrom(
                      minimumSize: const Size.fromHeight(48),
                    ),
                    child: const Text('Tunggu Diagnosa',
                        maxLines: 1, overflow: TextOverflow.ellipsis),
                  ),
                ),
              ],
            ],
          ),
          // The main action gets a row of its own: three buttons side by side do not fit a
          // 360dp phone.
          const SizedBox(height: 10),
          FilledButton(
            key: const ValueKey('service-add'),
            onPressed: canConfirm ? _finish : null,
            style: FilledButton.styleFrom(
              minimumSize: const Size.fromHeight(48),
            ),
            child: Text(
              widget.isEditing
                  ? 'Simpan'
                  : 'Tambah ke keranjang · ${formatRupiah(total)}',
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
            ),
          ),
        ],
      ),
    );
  }
}
