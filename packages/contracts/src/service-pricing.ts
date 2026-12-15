/**
 * The price of a repair job: its base labor price plus the options the cashier picks for it
 * (device class, how hard the job is, priority, where it is done). Spare parts are separate lines
 * and never priced here. Every amount is a whole number of rupiah.
 *
 * The web cashier uses this for the live preview; the Rust API recomputes the same price from the
 * option ids it is sent, so the two must stay alike.
 */

export type ModifierSelection = 'single' | 'multi';
export type ModifierAdjustmentType = 'fixed' | 'percent';

/**
 * What a percentage option is a percentage of. `base` (the default) keeps each option's rupiah
 * independent of the others, so the receipt adds up line by line; `base_and_fixed` also scales the
 * fixed extras, which charges more for the same work (an onsite fee 50% higher on a MacBook).
 */
export type PercentBasis = 'base' | 'base_and_fixed';

export interface ModifierOption {
  id: string;
  name: string;
  adjustment_type: ModifierAdjustmentType;
  /** Rupiah a fixed option adds, or takes off when negative. */
  amount: number;
  /** A percent option's share in basis points: 2000 is 20%. */
  percent_bp: number;
  extra_minutes: number;
  difficulty_points: number;
  is_default: boolean;
}

export interface ModifierGroup {
  id: string;
  name: string;
  selection: ModifierSelection;
  required: boolean;
  /** The most options a multi-choice group allows, or `null` for no limit. */
  max_select: number | null;
  options: ModifierOption[];
}

/** A service as the catalog sends it: only its active options, groups in screen order. */
export interface ServiceDefinition {
  id: string;
  name: string;
  base_price: number;
  base_minutes: number;
  difficulty_points: number;
  modifier_groups: ModifierGroup[];
}

/** One chosen option, in the shape it is kept on the order so later price changes leave it alone. */
export interface PricedModifier {
  group_id: string;
  group_name: string;
  option_id: string;
  option_name: string;
  adjustment_type: ModifierAdjustmentType;
  amount: number;
  percent_bp: number;
  /** Rupiah this option adds to the job, negative when it takes some off. */
  price_delta: number;
  extra_minutes: number;
  difficulty_points: number;
}

export interface ServicePrice {
  basePrice: number;
  fixedTotal: number;
  percentTotal: number;
  /** Never below zero: a discount can make the labor free, not owe the customer money. */
  unitPrice: number;
  minutes: number;
  difficultyPoints: number;
  /** In screen order (group, then option), whatever order the cashier tapped them in. */
  modifiers: PricedModifier[];
}

export type ServicePriceResult = { ok: true; price: ServicePrice } | { ok: false; error: string };

export function priceService(
  service: ServiceDefinition,
  optionIds: readonly string[],
  basis: PercentBasis = 'base',
): ServicePriceResult {
  const chosen = new Set(optionIds);
  if (chosen.size !== optionIds.length) return refused('Opsi dipilih lebih dari sekali.');
  const known = new Set(service.modifier_groups.flatMap((group) => group.options.map((o) => o.id)));
  if (optionIds.some((id) => !known.has(id))) return refused('Opsi tidak dikenal untuk layanan ini.');

  const picked: { group: ModifierGroup; option: ModifierOption }[] = [];
  for (const group of service.modifier_groups) {
    const options = group.options.filter((o) => chosen.has(o.id));
    if (group.required && options.length === 0) return refused(`Pilih ${group.name}.`);
    if (group.selection === 'single' && options.length > 1) {
      return refused(`Pilih satu saja untuk ${group.name}.`);
    }
    if (group.max_select !== null && options.length > group.max_select) {
      return refused(`Maksimal ${group.max_select} pilihan untuk ${group.name}.`);
    }
    for (const option of options) picked.push({ group, option });
  }

  const fixedTotal = picked.reduce(
    (sum, { option }) => sum + (option.adjustment_type === 'fixed' ? option.amount : 0),
    0,
  );
  const percentOfWhat = Math.max(0, basis === 'base' ? service.base_price : service.base_price + fixedTotal);
  const modifiers: PricedModifier[] = picked.map(({ group, option }) => ({
    group_id: group.id,
    group_name: group.name,
    option_id: option.id,
    option_name: option.name,
    adjustment_type: option.adjustment_type,
    amount: option.amount,
    percent_bp: option.percent_bp,
    price_delta:
      option.adjustment_type === 'fixed' ? option.amount : percentOf(percentOfWhat, option.percent_bp),
    extra_minutes: option.extra_minutes,
    difficulty_points: option.difficulty_points,
  }));
  const percentTotal = modifiers.reduce(
    (sum, m) => sum + (m.adjustment_type === 'percent' ? m.price_delta : 0),
    0,
  );

  return {
    ok: true,
    price: {
      basePrice: service.base_price,
      fixedTotal,
      percentTotal,
      unitPrice: Math.max(0, service.base_price + fixedTotal + percentTotal),
      minutes: service.base_minutes + modifiers.reduce((sum, m) => sum + m.extra_minutes, 0),
      difficultyPoints: service.difficulty_points + modifiers.reduce((sum, m) => sum + m.difficulty_points, 0),
      modifiers,
    },
  };
}

/** The options a job starts with when the cashier taps its card. */
export function defaultOptionIds(service: ServiceDefinition): string[] {
  return service.modifier_groups.flatMap((group) => group.options.filter((o) => o.is_default).map((o) => o.id));
}

/**
 * The cheapest and dearest price any valid choice of options gives: the estimate quoted for a job
 * that waits for diagnosis.
 */
export function servicePriceRange(
  service: ServiceDefinition,
  basis: PercentBasis = 'base',
): { min: number; max: number } {
  // ponytail: tries every valid combination, which stays in the hundreds for a laptop job; price
  // each group on its own if a service ever gets dozens of options.
  const combinations = service.modifier_groups.reduce<string[][]>(
    (sofar, group) => sofar.flatMap((ids) => groupChoices(group).map((choice) => [...ids, ...choice])),
    [[]],
  );
  const prices = combinations.flatMap((ids) => {
    const result = priceService(service, ids, basis);
    return result.ok ? [result.price.unitPrice] : [];
  });
  return { min: Math.min(...prices), max: Math.max(...prices) };
}

/** Every selection a group accepts on its own. */
function groupChoices(group: ModifierGroup): string[][] {
  const ids = group.options.map((o) => o.id);
  const limit = group.selection === 'single' ? 1 : (group.max_select ?? ids.length);
  const subsets = ids.reduce<string[][]>((sofar, id) => [...sofar, ...sofar.map((s) => [...s, id])], [[]]);
  return subsets.filter((s) => s.length <= limit && (s.length > 0 || !group.required));
}

/** Half up, away from zero, in whole-number arithmetic so 0.5 rupiah never depends on floats. */
function percentOf(amount: number, basisPoints: number): number {
  const scaled = amount * basisPoints;
  return Math.sign(scaled) * Math.floor((Math.abs(scaled) + 5000) / 10000);
}

function refused(error: string): ServicePriceResult {
  return { ok: false, error };
}
