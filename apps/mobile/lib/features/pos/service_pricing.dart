/// The price of a repair job: its base labor price plus the options the cashier picks for it
/// (device class, how hard the job is, priority, where it is done). Spare parts are separate
/// lines and never priced here. Every amount is a whole number of rupiah.
///
/// A copy of `priceService` in `packages/contracts/src/service-pricing.ts`; the Rust API prices
/// the same way. The three must stay alike, and their tests hold the same cases.
library;

/// `single` picks one option, `multi` any number up to the group's limit.
typedef ModifierSelection = String;

/// `fixed` adds rupiah, `percent` adds a share of the base price.
typedef ModifierAdjustmentType = String;

class ModifierOption {
  const ModifierOption({
    required this.id,
    required this.name,
    required this.adjustmentType,
    this.amount = 0,
    this.percentBp = 0,
    this.extraMinutes = 0,
    this.difficultyPoints = 0,
    this.isDefault = false,
  });

  /// Rupiah a fixed option adds, or takes off when negative.
  final int amount;

  final ModifierAdjustmentType adjustmentType;

  /// A percent option's share in basis points: 2000 is 20%.
  final int percentBp;

  final int difficultyPoints;
  final int extraMinutes;
  final String id;
  final bool isDefault;
  final String name;

  factory ModifierOption.fromJson(Map<String, dynamic> json) => ModifierOption(
        id: json['id'] as String,
        name: json['name'] as String,
        adjustmentType: json['adjustment_type'] as String,
        amount: _rupiah(json['amount']),
        percentBp: (json['percent_bp'] as num?)?.toInt() ?? 0,
        extraMinutes: (json['extra_minutes'] as num?)?.toInt() ?? 0,
        difficultyPoints: (json['difficulty_points'] as num?)?.toInt() ?? 0,
        isDefault: json['is_default'] == true,
      );
}

class ModifierGroup {
  const ModifierGroup({
    required this.id,
    required this.name,
    required this.selection,
    required this.required,
    required this.maxSelect,
    required this.options,
  });

  /// The most options a multi-choice group allows, or `null` for no limit.
  final int? maxSelect;

  final String name;
  final String id;
  final List<ModifierOption> options;
  final bool required;
  final ModifierSelection selection;

  factory ModifierGroup.fromJson(Map<String, dynamic> json) => ModifierGroup(
        id: json['id'] as String,
        name: json['name'] as String,
        selection: json['selection'] as String,
        required: json['required'] == true,
        maxSelect: (json['max_select'] as num?)?.toInt(),
        options: [
          for (final option
              in (json['options'] as List).cast<Map<String, dynamic>>())
            ModifierOption.fromJson(option),
        ],
      );
}

/// A service as the catalog sends it: only its active options, groups in screen order.
class ServiceDefinition {
  const ServiceDefinition({
    required this.id,
    required this.name,
    required this.basePrice,
    required this.baseMinutes,
    required this.difficultyPoints,
    required this.modifierGroups,
  });

  final int baseMinutes;
  final int basePrice;
  final int difficultyPoints;
  final String id;
  final List<ModifierGroup> modifierGroups;
  final String name;

  ServiceDefinition copyWith({int? basePrice}) => ServiceDefinition(
        id: id,
        name: name,
        basePrice: basePrice ?? this.basePrice,
        baseMinutes: baseMinutes,
        difficultyPoints: difficultyPoints,
        modifierGroups: modifierGroups,
      );
}

/// One chosen option, in the shape it is kept on the order so later price changes leave it alone.
class PricedModifier {
  const PricedModifier({
    required this.groupId,
    required this.groupName,
    required this.optionId,
    required this.optionName,
    required this.adjustmentType,
    required this.amount,
    required this.percentBp,
    required this.priceDelta,
    required this.extraMinutes,
    required this.difficultyPoints,
  });

  final ModifierAdjustmentType adjustmentType;
  final int amount;
  final int difficultyPoints;
  final int extraMinutes;
  final String groupId;
  final String groupName;
  final String optionId;
  final String optionName;
  final int percentBp;

  /// Rupiah this option adds to the job, negative when it takes some off.
  final int priceDelta;
}

class ServicePrice {
  const ServicePrice({
    required this.basePrice,
    required this.fixedTotal,
    required this.percentTotal,
    required this.unitPrice,
    required this.minutes,
    required this.difficultyPoints,
    required this.modifiers,
  });

  final int basePrice;
  final int difficultyPoints;
  final int fixedTotal;
  final List<PricedModifier> modifiers;
  final int minutes;
  final int percentTotal;

  /// Never below zero: a discount can make the labor free, not owe the customer money.
  final int unitPrice;
}

class ServicePriceResult {
  const ServicePriceResult.ok(ServicePrice this.price) : error = null;

  const ServicePriceResult.refused(String this.error) : price = null;

  final String? error;
  final ServicePrice? price;

  bool get ok => price != null;
}

/// The options a job starts with when the cashier taps its card.
List<String> defaultOptionIds(ServiceDefinition service) => [
      for (final group in service.modifierGroups)
        for (final option in group.options)
          if (option.isDefault) option.id,
    ];

/// The price of a job from its base price and the options picked for it, or why the picks are not
/// allowed. A percentage is taken of the base price alone, and the labor never drops below zero.
ServicePriceResult priceService(
  ServiceDefinition service,
  List<String> optionIds, {
  String basis = 'base',
}) {
  final unique = optionIds.toSet();
  if (unique.length != optionIds.length) {
    return const ServicePriceResult.refused('Opsi dipilih lebih dari sekali.');
  }
  final known = {
    for (final group in service.modifierGroups)
      for (final option in group.options) option.id,
  };
  if (optionIds.any((id) => !known.contains(id))) {
    return const ServicePriceResult.refused(
        'Opsi tidak dikenal untuk layanan ini.');
  }

  final picked = <(ModifierGroup, ModifierOption)>[];
  for (final group in service.modifierGroups) {
    final options =
        group.options.where((option) => unique.contains(option.id)).toList();
    if (group.required && options.isEmpty) {
      return ServicePriceResult.refused('Pilih ${group.name}.');
    }
    if (group.selection == 'single' && options.length > 1) {
      return ServicePriceResult.refused('Pilih satu saja untuk ${group.name}.');
    }
    final max = group.maxSelect;
    if (max != null && options.length > max) {
      return ServicePriceResult.refused(
          'Maksimal $max pilihan untuk ${group.name}.');
    }
    picked.addAll(options.map((option) => (group, option)));
  }

  // A discount that already made the job free leaves nothing for a percentage to act on.
  final base = _atLeastZero(service.basePrice);
  final percentOfWhat = _atLeastZero(
    basis == 'base_and_fixed'
        ? base + picked.fold<int>(0, (sum, pick) => sum + _fixedOf(pick.$2))
        : base,
  );
  final modifiers = [
    for (final (group, option) in picked)
      PricedModifier(
        groupId: group.id,
        groupName: group.name,
        optionId: option.id,
        optionName: option.name,
        adjustmentType: option.adjustmentType,
        amount: option.amount,
        percentBp: option.percentBp,
        priceDelta: option.adjustmentType == 'fixed'
            ? option.amount
            : _percentOf(percentOfWhat, option.percentBp),
        extraMinutes: option.extraMinutes,
        difficultyPoints: option.difficultyPoints,
      ),
  ];
  final fixedTotal = modifiers
      .where((m) => m.adjustmentType == 'fixed')
      .fold<int>(0, (sum, m) => sum + m.priceDelta);
  final percentTotal = modifiers
      .where((m) => m.adjustmentType == 'percent')
      .fold<int>(0, (sum, m) => sum + m.priceDelta);

  return ServicePriceResult.ok(ServicePrice(
    basePrice: service.basePrice,
    fixedTotal: fixedTotal,
    percentTotal: percentTotal,
    unitPrice: _atLeastZero(service.basePrice + fixedTotal + percentTotal),
    minutes: service.baseMinutes +
        modifiers.fold<int>(0, (sum, m) => sum + m.extraMinutes),
    difficultyPoints: service.difficultyPoints +
        modifiers.fold<int>(0, (sum, m) => sum + m.difficultyPoints),
    modifiers: modifiers,
  ));
}

/// The lowest and highest price any valid choice of options gives: the estimate quoted for a job
/// that waits for diagnosis.
///
/// ponytail: tries every valid combination, which stays in the hundreds for a laptop job; price
/// each group on its own if a service ever gets dozens of options.
({int min, int max}) servicePriceRange(ServiceDefinition service,
    {String basis = 'base'}) {
  var combinations = <List<String>>[[]];
  for (final group in service.modifierGroups) {
    combinations = [
      for (final ids in combinations)
        for (final choice in _groupChoices(group)) [...ids, ...choice],
    ];
  }
  final prices = <int>[];
  for (final ids in combinations) {
    final result = priceService(service, ids, basis: basis);
    if (result.price != null) prices.add(result.price!.unitPrice);
  }
  return (
    min: prices.reduce((a, b) => a < b ? a : b),
    max: prices.reduce((a, b) => a > b ? a : b),
  );
}

/// Every selection a group accepts on its own.
List<List<String>> _groupChoices(ModifierGroup group) {
  final ids = group.options.map((option) => option.id).toList();
  final limit =
      group.selection == 'single' ? 1 : (group.maxSelect ?? ids.length);
  final subsets = <List<String>>[[]];
  for (final id in ids) {
    // The new subsets grow out of a copy: adding to a list while it is being read fails.
    subsets.addAll([
      for (final subset in List.of(subsets)) [...subset, id],
    ]);
  }
  return subsets
      .where((s) => s.length <= limit && (s.isNotEmpty || !group.required))
      .toList();
}

int _fixedOf(ModifierOption option) =>
    option.adjustmentType == 'fixed' ? option.amount : 0;

int _atLeastZero(int amount) => amount < 0 ? 0 : amount;

/// Half up, away from zero, in whole-number arithmetic so half a rupiah never depends on floats.
int _percentOf(int amount, int basisPoints) {
  final scaled = amount * basisPoints;
  return scaled.sign * ((scaled.abs() + 5000) ~/ 10000);
}

/// Money arrives from the API as a string and must be exact.
int _rupiah(Object? value) =>
    value is num ? value.toInt() : int.parse(value as String);
