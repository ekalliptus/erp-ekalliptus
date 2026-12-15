import {
  priceService,
  type ModifierOption,
  type PercentBasis,
  type ServiceDefinition,
  type ServicePrice,
} from '@ekalliptus/contracts/service-pricing';
import { accountFor, type PosAccount, type PosCartItem, type PosPaymentMethod } from '@ekalliptus/contracts/pos';
import type { PosCatalogProduct, WorkOrderLineInput, WorkOrderRow } from './api.ts';
import { formatRupiah } from './format.ts';

/** A line of a job the cashier picks the options of, as the dialog and the cart keep it. */
export interface ServiceLine {
  service_id: string;
  option_ids: string[];
  customer_supplied_part: boolean;
  technician_note: string;
  parts: Array<{ inventory_item_id: string; name: string; qty: number; unit_price: number }>;
}

/** What a cart line carries once it is a priced job. */
export interface ServiceCartState extends ServiceLine {
  /** The labor alone, from the base price and the options. */
  labor_price: number;
  /** The names of the options that changed the price, or an empty string. */
  summary: string;
  /** Why the job cannot be priced yet, or null. */
  error: string | null;
  price: ServicePrice | null;
}

/** A line of the cashier's cart. */
export type RegisterLine = PosCartItem & { service?: ServiceCartState };

/** Reads a whole number of rupiah. Money comes from the API as a string, and must be exact. */
export function parseRupiah(raw: string | number): number {
  const text = String(raw).trim();
  const value = Number(text);
  if (!/^-?\d+$/.test(text) || !Number.isSafeInteger(value)) {
    throw new Error(`Nilai rupiah tidak bulat: "${raw}"`);
  }
  return value;
}

/** Whether tapping this catalog item opens the options dialog. */
export function opensServiceDialog(p: PosCatalogProduct): boolean {
  if ((p.modifier_groups ?? []).length > 0) return true;
  // A service from before options existed: only the custom add-on keeps its own dialog.
  return p.item_type === 'service' && !p.allow_custom_price;
}

/** The catalog item as the pricing engine reads it, with numbers instead of money strings. */
export function toServiceDefinition(p: PosCatalogProduct): ServiceDefinition {
  return {
    id: p.id,
    name: p.name,
    base_price: parseRupiah(p.sell_price),
    base_minutes: p.base_minutes ?? 0,
    difficulty_points: p.difficulty_points ?? 0,
    modifier_groups: (p.modifier_groups ?? []).map((group) => ({
      ...group,
      options: group.options.map((option) => ({
        ...option,
        amount: parseRupiah(option.amount),
        extra_minutes: option.extra_minutes ?? 0,
        difficulty_points: option.difficulty_points ?? 0,
      })),
    })),
  };
}

/** `20` for 2000 basis points, written the way an Indonesian types it. */
export function bpToPercentInput(basisPoints: number): string {
  const whole = Math.trunc(basisPoints / 100);
  const cents = basisPoints % 100;
  return cents === 0 ? String(whole) : `${whole},${String(cents).padStart(2, '0').replace(/0$/, '')}`;
}

/** What the Owner typed for a percent, in basis points; null when it is not 0,01 to 1000. */
export function percentInputToBp(text: string): number | null {
  const match = /^(\d+)[,.](\d{1,2})$|^(\d+)$/.exec(text.trim());
  if (!match) return null;
  // "12,5" is twelve and a half percent: 1250 basis points.
  const basisPoints = match[3] !== undefined ? Number(match[3]) * 100 : Number(match[1]) * 100 + Math.round(Number(match[2]) * (100 / 10 ** match[2]!.length));
  return basisPoints >= 1 && basisPoints <= 100_000 ? basisPoints : null;
}

/** A rupiah amount that may take some off, typed as "-50.000"; null for anything else. */
export function parseSignedRupiah(text: string): number | null {
  const match = /^(-?)(\d+(?:[.\s]\d{3})*)$/.exec(text.trim());
  return match ? Number(match[1] + match[2]!.replace(/[.\s]/g, '')) : null;
}

/** Half up, away from zero, the way the engine rounds a percentage. */
function percentOf(amount: number, basisPoints: number): number {
  const scaled = amount * basisPoints;
  return Math.sign(scaled) * Math.floor((Math.abs(scaled) + 5000) / 10000);
}

/** What an option does to the price, short enough for a chip: "+Rp 50.000", "+20% · Rp 20.000". */
export function optionBadge(def: ServiceDefinition, option: ModifierOption): string {
  const delta = option.adjustment_type === 'fixed' ? option.amount : percentOf(Math.max(0, def.base_price), option.percent_bp);
  const rupiah = formatRupiah(Math.abs(delta));
  if (delta === 0) return 'Gratis';
  if (option.adjustment_type === 'percent') return `+${bpToPercentInput(option.percent_bp)}% · ${rupiah}`;
  return delta < 0 ? `-${rupiah}` : `+${rupiah}`;
}

/** How long a job takes: "3 j 5 m" in the dialog, "3 jam 5 menit" on the receipt. */
export function formatDuration(minutes: number, style: 'short' | 'long'): string {
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  const hour = style === 'short' ? 'j' : 'jam';
  const minute = style === 'short' ? 'm' : 'menit';
  if (hours === 0) return `${rest} ${minute}`;
  return rest === 0 ? `${hours} ${hour}` : `${hours} ${hour} ${rest} ${minute}`;
}

function groupOf(def: ServiceDefinition, key: string) {
  // The catalog also sends each group's stable code; the engine only needs its id.
  return def.modifier_groups.find((group) => (group as { code?: string }).code === key || group.id === key);
}

/** The selection after an option is tapped: a single group swaps, a multi group toggles. */
export function chooseOption(def: ServiceDefinition, selected: string[], groupKey: string, optionId: string): string[] {
  const group = groupOf(def, groupKey);
  if (!group) return selected;
  const own = new Set(group.options.map((option) => option.id));
  const kept = selected.filter((id) => !own.has(id));
  if (group.selection === 'single') return [...kept, optionId];
  if (selected.includes(optionId)) return kept;
  if (optionUnavailable(group, selected, optionId)) return selected;
  return [...kept, optionId];
}

/** Whether an option is switched off because its group is already full. */
export function optionUnavailable(
  group: { selection: string; max_select: number | null; options: Array<{ id: string }> },
  selected: string[],
  optionId: string,
): boolean {
  if (selected.includes(optionId) || group.selection === 'single') return false;
  const own = group.options.filter((option) => selected.includes(option.id)).length;
  return group.max_select !== null && own >= group.max_select;
}

/** The job on its own, or the reason its options cannot be priced. */
export function priceLine(def: ServiceDefinition, line: ServiceLine, basis: PercentBasis = 'base') {
  const known = new Set(def.modifier_groups.flatMap((group) => group.options.map((option) => option.id)));
  const option_ids = line.option_ids.filter((id) => known.has(id));
  const result = priceService(def, option_ids, basis);
  if (!result.ok) return { ok: false as const, error: result.error };
  const partsTotal = line.parts.reduce((sum, part) => sum + part.qty * part.unit_price, 0);
  return {
    ok: true as const,
    laborPrice: result.price.unitPrice,
    partsTotal,
    total: result.price.unitPrice + partsTotal,
    price: result.price,
    summary: result.price.modifiers.filter((modifier) => modifier.price_delta !== 0).map((modifier) => modifier.option_name).join(', '),
  };
}

const summaryOf = (price: ServicePrice) =>
  price.modifiers.filter((modifier) => modifier.price_delta !== 0).map((modifier) => modifier.option_name).join(', ');

/** Puts a job on the cart. A job that cannot be priced is kept with its reason, so the cashier sees it. */
export function serviceCartLine(p: PosCatalogProduct, line: ServiceLine, basis: PercentBasis, key: string): RegisterLine {
  const def = toServiceDefinition(p);
  const known = new Set(def.modifier_groups.flatMap((group) => group.options.map((option) => option.id)));
  const option_ids = line.option_ids.filter((id) => known.has(id));
  const result = priceService(def, option_ids, basis);
  const parts = line.parts.map((part) => ({ ...part }));
  const service: ServiceCartState = result.ok
    ? { ...line, option_ids, parts, labor_price: result.price.unitPrice, summary: summaryOf(result.price), error: null, price: result.price }
    : { ...line, option_ids, parts, labor_price: 0, summary: '', error: result.error, price: null };
  return {
    key,
    inventory_item_id: p.id,
    sku: p.sku,
    item_name: p.name,
    unit: p.unit,
    unit_price: service.labor_price + parts.reduce((sum, part) => sum + part.qty * part.unit_price, 0),
    qty: 1,
    max_stock: null,
    item_type: 'service',
    base_name: p.name,
    base_price: def.base_price,
    allow_custom_price: false,
    service,
  };
}

/** Why this payment method cannot be used right now, or null. */
export function methodBlocked(method: PosPaymentMethod, accounts: readonly PosAccount[]): string | null {
  if (accountFor(method, accounts) === null) {
    const kind = method === 'cash' ? 'kas' : method === 'transfer' ? 'bank' : method === 'ewallet' ? 'e-wallet' : 'QRIS atau bank';
    return `Belum ada akun ${kind} yang aktif. Tambahkan di modul Keuangan.`;
  }
  return null;
}

/** Whether the cart holds a job, which has to be charged through a work order. */
export function isWorkOrderCart(cart: RegisterLine[]): boolean {
  return cart.some((line) => line.service);
}

/** Why the cart cannot become a work order, or null. */
export function workOrderBlocker(cart: RegisterLine[]): string | null {
  const jobs = cart.filter((line) => line.service);
  if (jobs.length > 20) return 'Satu work order menampung paling banyak 20 jasa.';
  for (const line of cart) {
    const name = line.base_name ?? line.item_name;
    if (line.service?.error) return line.service.error;
    if (line.service) continue;
    if (line.inventory_item_id === null) return `Item manual (${name}) tidak bisa ikut work order. Bayar terpisah.`;
    if (line.item_type === 'service') return `Jasa ${name} belum dipilih opsi kesulitannya. Hapus dari keranjang, lalu pilih lagi.`;
    if (line.custom_addon) return `${name} memakai harga tambahan. Bayar terpisah.`;
  }
  return null;
}

/** The cart as the work order API takes it: the jobs, and the products sold with them. */
export function workOrderItems(cart: RegisterLine[]): {
  lines: WorkOrderLineInput[];
  parts: Array<{ inventory_item_id: string; qty: number }>;
} {
  const lines: WorkOrderLineInput[] = [];
  const parts: Array<{ inventory_item_id: string; qty: number }> = [];
  for (const line of cart) {
    if (line.service) {
      lines.push({
        service_id: line.service.service_id,
        option_ids: line.service.option_ids,
        customer_supplied_part: line.service.customer_supplied_part,
        technician_note: line.service.technician_note.trim() || null,
        parts: line.service.parts.map((part) => ({ inventory_item_id: part.inventory_item_id, qty: part.qty })),
      });
    } else if (line.inventory_item_id) {
      parts.push({ inventory_item_id: line.inventory_item_id, qty: line.qty });
    }
  }
  return { lines, parts };
}

/** Prices the cart again from a catalog that was just reloaded. */
export function repriceCart(cart: RegisterLine[], products: PosCatalogProduct[], basis: PercentBasis = 'base'): RegisterLine[] {
  return cart.map((line) => {
    const product = line.inventory_item_id ? products.find((p) => p.id === line.inventory_item_id) : undefined;
    if (line.service) {
      if (!product) {
        return {
          ...line,
          service: { ...line.service, labor_price: 0, summary: '', error: `Jasa ${line.item_name} tidak lagi tersedia di katalog.`, price: null },
          unit_price: 0,
        };
      }
      const parts = line.service.parts.map((part) => {
        const fresh = products.find((p) => p.id === part.inventory_item_id);
        return fresh ? { ...part, name: fresh.name, unit_price: parseRupiah(fresh.sell_price) } : part;
      });
      return serviceCartLine(product, { ...line.service, parts }, basis, line.key);
    }
    if (product && !line.custom_addon) return { ...line, unit_price: parseRupiah(product.sell_price) };
    return line;
  });
}

/** A work order as the cart that can bill it, so the cashier can adjust the options first. */
export function cartFromWorkOrder(
  order: WorkOrderRow,
  products: PosCatalogProduct[],
  basis: PercentBasis = 'base',
): { cart: RegisterLine[]; error: string | null } {
  const cart: RegisterLine[] = [];
  for (const item of order.items) {
    if (item.line_kind === 'service_labor') {
      const product = item.inventory_item_id ? products.find((p) => p.id === item.inventory_item_id) : undefined;
      if (!product) return { cart: [], error: `Jasa ${item.item_name} tidak lagi tersedia di katalog.` };
      const parts: ServiceLine['parts'] = [];
      for (const fitted of order.items) {
        if (fitted.labor_item_id !== item.id) continue;
        const part = fitted.inventory_item_id ? products.find((p) => p.id === fitted.inventory_item_id) : undefined;
        if (!part) return { cart: [], error: `Sparepart ${fitted.item_name} tidak lagi tersedia di katalog.` };
        parts.push({ inventory_item_id: part.id, name: part.name, qty: fitted.qty, unit_price: parseRupiah(part.sell_price) });
      }
      cart.push(
        serviceCartLine(
          product,
          {
            service_id: product.id,
            option_ids: item.modifiers.flatMap((modifier) => (modifier.modifier_option_id ? [modifier.modifier_option_id] : [])),
            customer_supplied_part: item.customer_supplied_part,
            technician_note: item.technician_note ?? '',
            parts,
          },
          basis,
          `job-${item.id}`,
        ),
      );
    } else if (item.labor_item_id === null && item.inventory_item_id) {
      const product = products.find((p) => p.id === item.inventory_item_id);
      if (!product) return { cart: [], error: `Produk ${item.item_name} tidak lagi tersedia di katalog.` };
      cart.push({
        key: `part-${item.id}`,
        inventory_item_id: product.id,
        sku: product.sku,
        item_name: product.name,
        unit: product.unit,
        unit_price: parseRupiah(product.sell_price),
        qty: item.qty,
        max_stock: null,
        item_type: product.item_type,
        base_name: product.name,
        base_price: parseRupiah(product.sell_price),
        allow_custom_price: false,
      });
    }
  }
  return { cart, error: null };
}

/** The two totals in the 409 that says the catalog changed under the cashier, or null. */
export function priceConflict(details: unknown): { expected: number; actual: number } | null {
  if (!details || typeof details !== 'object') return null;
  const body = details as { error?: unknown; expected_total?: unknown; actual_total?: unknown };
  if (typeof body.error !== 'string' || body.expected_total === undefined || body.actual_total === undefined) return null;
  const read = (value: unknown) => {
    try {
      return parseRupiah(value as string | number);
    } catch {
      return null;
    }
  };
  const expected = read(body.expected_total);
  const actual = read(body.actual_total);
  return expected === null || actual === null ? null : { expected, actual };
}

export interface IntakeForm {
  customer_name: string;
  customer_phone: string;
  device_label: string;
  device_serial: string;
  complaint: string;
  received_with: string;
}

/** What is wrong with the intake form, in words for the cashier; null when it can be sent. */
export function intakeError(form: IntakeForm): string | null {
  const length = (text: string, min: number, max: number) => {
    const count = text.trim().length;
    return count >= min && count <= max;
  };
  if (!length(form.customer_name, 2, 120)) return 'Nama pelanggan harus 2 sampai 120 karakter.';
  if (!length(form.customer_phone, 0, 32)) return 'Nomor telepon paling panjang 32 karakter.';
  if (!length(form.device_label, 2, 120)) return 'Perangkat harus dinamai, 2 sampai 120 karakter.';
  if (!length(form.device_serial, 0, 80)) return 'Nomor seri paling panjang 80 karakter.';
  if (!length(form.complaint, 3, 1000)) return 'Keluhan harus 3 sampai 1000 karakter.';
  if (!length(form.received_with, 0, 300)) return 'Kelengkapan yang dibawa paling panjang 300 karakter.';
  return null;
}

/** The intake form as the API takes it: trimmed, and empty optional fields as null. */
export function intakePayload(form: IntakeForm) {
  const optional = (text: string) => text.trim() || null;
  return {
    customer_name: form.customer_name.trim(),
    customer_phone: optional(form.customer_phone),
    device_label: form.device_label.trim(),
    device_serial: optional(form.device_serial),
    complaint: form.complaint.trim(),
    received_with: optional(form.received_with),
  };
}

/** What the receipt prints under a sale line: the base and each option that changed the price. */
export function receiptModifierLines(item: { unit_price: string; modifiers?: Array<{ option_name: string; adjustment_type: string; percent_bp: number; price_delta: string }> }) {
  const changed = (item.modifiers ?? []).filter((modifier) => parseRupiah(modifier.price_delta) !== 0);
  if (changed.length === 0) return [];
  const deltas = (item.modifiers ?? []).reduce((sum, modifier) => sum + parseRupiah(modifier.price_delta), 0);
  const lines = [{ label: 'Jasa dasar', amount: formatRupiah(parseRupiah(item.unit_price) - deltas) }];
  for (const modifier of changed) {
    const delta = parseRupiah(modifier.price_delta);
    const share = modifier.adjustment_type === 'percent' ? ` (+${bpToPercentInput(modifier.percent_bp)}% jasa dasar)` : '';
    lines.push({ label: `${modifier.option_name}${share}`, amount: `${delta < 0 ? '-' : '+'}${formatRupiah(Math.abs(delta))}` });
  }
  return lines;
}

/** One request id per submission, so a retried submission is not booked twice. */
export function createRequestIdKeeper(newId: () => string) {
  let key: string | null = null;
  let id = '';
  return {
    idFor(submission: string): string {
      if (key !== submission) {
        key = submission;
        id = newId();
      }
      return id;
    },
    reset(): void {
      key = null;
    },
  };
}

/** The list of work orders of one status, newest first, thirty at a time. */
export function workOrdersPath(status: string, offset = 0): string {
  const query = new URLSearchParams();
  if (status) query.set('status', status);
  query.set('limit', '30');
  query.set('offset', String(offset));
  return `/api/finance/pos/work-orders?${query.toString()}`;
}
