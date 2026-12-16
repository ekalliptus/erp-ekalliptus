import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { it } from 'node:test';
import type { PosCatalogProduct, WorkOrderRow } from './api.ts';
import {
  chooseOption,
  createRequestIdKeeper,
  formatDuration,
  intakeError,
  intakePayload,
  isWorkOrderCart,
  opensServiceDialog,
  optionBadge,
  optionUnavailable,
  parseRupiah,
  parseSignedRupiah,
  percentInputToBp,
  bpToPercentInput,
  priceConflict,
  priceLine,
  receiptModifierLines,
  repriceCart,
  cartFromWorkOrder,
  serviceCartLine,
  toServiceDefinition,
  workOrderBlocker,
  workOrderItems,
  workOrdersPath,
  type RegisterLine,
  type ServiceLine,
} from './serviceOrders.ts';

// The seed the backend loads, turned into catalog items the way GET /api/finance/pos/catalog sends
// them: money as strings, groups and options inline.
const seed = JSON.parse(
  readFileSync(new URL('../../../../packages/db/seeds/laptop-service-catalog.json', import.meta.url), 'utf8'),
) as {
  modifier_groups: Array<{ code: string; name: string; selection: 'single' | 'multi'; required: boolean; max_select: number | null; options: Array<Record<string, unknown> & { code: string; amount: number }> }>;
  services: Array<{ sku: string; name: string; base_price: number; base_minutes: number; difficulty_points: number; diagnosis_required: boolean; modifier_groups: string[] }>;
};

function catalogService(sku: string): PosCatalogProduct {
  const s = seed.services.find((x) => x.sku === sku)!;
  return {
    id: sku,
    sku,
    barcode: null,
    name: s.name,
    unit: 'jasa',
    cost_price: '0',
    sell_price: String(s.base_price),
    min_stock: 0,
    image_object_key: null,
    is_active: true,
    item_type: 'service',
    allow_custom_price: false,
    stocks_by_warehouse: {},
    total_stock: 0,
    base_minutes: s.base_minutes,
    difficulty_points: s.difficulty_points,
    diagnosis_required: s.diagnosis_required,
    service_category: null,
    modifier_groups: s.modifier_groups.map((code) => {
      const g = seed.modifier_groups.find((x) => x.code === code)!;
      return {
        id: g.code,
        code: g.code,
        name: g.name,
        scope: 'service',
        selection: g.selection,
        required: g.required,
        max_select: g.max_select,
        options: g.options.map((o) => ({
          ...(o as object),
          id: `${g.code}.${o.code}`,
          amount: String(o.amount),
        })) as never,
      };
    }),
  };
}

const keyboard = catalogService('SVC-GANTI-KEYBOARD');
const battery = catalogService('SVC-GANTI-BATERAI');
const mouse: PosCatalogProduct = {
  id: 'mouse',
  sku: 'MOUSE-01',
  barcode: null,
  name: 'Mouse Wireless',
  unit: 'pcs',
  cost_price: '60000',
  sell_price: '85000',
  min_stock: 1,
  image_object_key: null,
  is_active: true,
  item_type: 'product',
  allow_custom_price: false,
  stocks_by_warehouse: { w: 5 },
  total_stock: 5,
};
const keyboardPart: PosCatalogProduct = { ...mouse, id: 'kb-part', sku: 'KB-X441', name: 'Keyboard Asus X441', sell_price: '185000' };
const products = [keyboard, battery, mouse, keyboardPart];
const plain = (s: string) => s.replace(/\u00a0/g, ' ');

const kbDefaults = ['keyboard_mount.clip', 'device_tier.standard', 'sla.regular', 'location.workshop'];
const kbLine = (option_ids = kbDefaults, extra: Partial<ServiceLine> = {}): ServiceLine => ({
  service_id: keyboard.id,
  option_ids,
  customer_supplied_part: false,
  technician_note: '',
  parts: [],
  ...extra,
});

it('reads rupiah strings exactly and refuses anything that is not a whole number', () => {
  assert.equal(parseRupiah('100000'), 100000);
  assert.equal(parseRupiah('-50000'), -50000);
  assert.equal(parseRupiah(' 0 '), 0);
  assert.equal(parseRupiah(85000), 85000);
  for (const bad of ['12.5', '1e5', '', 'Rp 1.000', '9007199254740993', 'abc']) {
    assert.throws(() => parseRupiah(bad), /rupiah/i, bad);
  }
});

it('sends priced services to the options dialog and leaves custom-priced ones on the old path', () => {
  assert.equal(opensServiceDialog(keyboard), true);
  assert.equal(opensServiceDialog(mouse), false);
  // A service from before 1.3.8 with the custom add-on keeps its own dialog...
  assert.equal(opensServiceDialog({ ...keyboard, modifier_groups: undefined, allow_custom_price: true }), false);
  assert.equal(opensServiceDialog({ ...keyboard, modifier_groups: [], allow_custom_price: true }), false);
  // ...but options always win, and a plain service has nothing else to open.
  assert.equal(opensServiceDialog({ ...keyboard, allow_custom_price: true }), true);
  assert.equal(opensServiceDialog({ ...keyboard, modifier_groups: undefined }), true);
});

it('turns a catalog service into the engine definition with numbers, and tolerates an old catalog', () => {
  const def = toServiceDefinition(keyboard);
  assert.equal(def.base_price, 100000);
  assert.equal(def.base_minutes, 60);
  assert.equal(def.modifier_groups[0]!.options[1]!.amount, 100000);
  assert.equal(def.modifier_groups[0]!.options[1]!.adjustment_type, 'fixed');
  const old = toServiceDefinition({ ...keyboard, modifier_groups: undefined, base_minutes: undefined, difficulty_points: undefined });
  assert.deepEqual([old.base_price, old.base_minutes, old.difficulty_points, old.modifier_groups.length], [100000, 0, 0, 0]);
});

it('labels each option with what it does to the price', () => {
  const def = toServiceDefinition(keyboard);
  const opt = (id: string) => def.modifier_groups.flatMap((g) => g.options).find((o) => o.id === id)!;
  assert.equal(plain(optionBadge(def, opt('keyboard_mount.screwed'))), '+Rp 100.000');
  assert.equal(plain(optionBadge(def, opt('keyboard_extra.backlight'))), '+Rp 50.000');
  assert.equal(plain(optionBadge(def, opt('device_tier.ultrabook'))), '+20% · Rp 20.000');
  assert.equal(plain(optionBadge(def, opt('device_tier.standard'))), 'Gratis');
  const bat = toServiceDefinition(battery);
  const external = bat.modifier_groups[0]!.options.find((o) => o.id === 'battery_access.external')!;
  assert.equal(plain(optionBadge(bat, external)), 'Gratis');
  // The seed has no discount left, but the Owner can still set one.
  assert.equal(plain(optionBadge(bat, { ...external, amount: -50000 })), '-Rp 50.000');
  // Half a percent of the base is rounded the way the engine rounds it.
  assert.equal(plain(optionBadge({ ...def, base_price: 75000 }, { ...opt('device_tier.ultrabook'), percent_bp: 1250 })), '+12,5% · Rp 9.375');
});

it('formats a duration short for the dialog and long for the receipt', () => {
  assert.equal(formatDuration(185, 'short'), '3 j 5 m');
  assert.equal(formatDuration(185, 'long'), '3 jam 5 menit');
  assert.equal(formatDuration(60, 'short'), '1 j');
  assert.equal(formatDuration(45, 'long'), '45 menit');
  assert.equal(formatDuration(0, 'short'), '0 m');
});

it('swaps within a single group, toggles a multi group, and stops at max_select', () => {
  const def = toServiceDefinition(keyboard);
  let ids = chooseOption(def, kbDefaults, 'keyboard_mount', 'keyboard_mount.screwed');
  assert.deepEqual(new Set(ids), new Set(['keyboard_mount.screwed', 'device_tier.standard', 'sla.regular', 'location.workshop']));
  ids = chooseOption(def, ids, 'keyboard_extra', 'keyboard_extra.backlight');
  assert.ok(ids.includes('keyboard_extra.backlight'));
  ids = chooseOption(def, ids, 'keyboard_extra', 'keyboard_extra.backlight');
  assert.ok(!ids.includes('keyboard_extra.backlight'));

  const capped = { ...def.modifier_groups[1]!, max_select: 1, options: [...def.modifier_groups[1]!.options, { ...def.modifier_groups[1]!.options[0]!, id: 'keyboard_extra.cover' }] };
  const capDef = { ...def, modifier_groups: [def.modifier_groups[0]!, capped] };
  const one = chooseOption(capDef, ['keyboard_extra.backlight'], 'keyboard_extra', 'keyboard_extra.cover');
  assert.deepEqual(one, ['keyboard_extra.backlight'], 'a full multi group refuses another option');
  assert.equal(optionUnavailable(capped, ['keyboard_extra.backlight'], 'keyboard_extra.cover'), true);
  assert.equal(optionUnavailable(capped, ['keyboard_extra.backlight'], 'keyboard_extra.backlight'), false);
  assert.equal(optionUnavailable(def.modifier_groups[0]!, kbDefaults, 'keyboard_mount.riveted'), false);
});

it('prices a job line with the engine and adds its parts, or returns the engine error', () => {
  const def = toServiceDefinition(keyboard);
  const ok = priceLine(def, kbLine(['keyboard_mount.screwed', 'keyboard_extra.backlight', 'device_tier.macbook', 'sla.regular', 'location.workshop'], {
    parts: [{ inventory_item_id: 'kb-part', name: 'Keyboard Asus X441', qty: 1, unit_price: 185000 }],
  }));
  assert.ok(ok.ok);
  assert.equal(ok.laborPrice, 300000);
  assert.equal(ok.partsTotal, 185000);
  assert.equal(ok.total, 485000);
  assert.equal(ok.price.minutes, 185);
  assert.equal(ok.summary, 'Tanam Baut / Bongkar Mainboard, Tambahan Backlight / RGB, MacBook');

  const missing = priceLine(def, kbLine(['device_tier.standard', 'sla.regular', 'location.workshop']));
  assert.equal(missing.ok, false);
  assert.equal(!missing.ok && missing.error, 'Pilih Tipe Pemasangan Keyboard.');
});

it('builds a cart line for a job, flags one that cannot be priced, and forgets options the catalog dropped', () => {
  const line = serviceCartLine(keyboard, kbLine([...kbDefaults, 'gone.option']), 'base', 'k1');
  assert.equal(line.unit_price, 100000);
  assert.equal(line.qty, 1);
  assert.equal(line.service?.labor_price, 100000);
  assert.equal(line.service?.summary, '');
  assert.equal(line.service?.error, null);
  assert.ok(!line.service?.option_ids.includes('gone.option'));

  const bad = serviceCartLine(keyboard, kbLine(['sla.regular']), 'base', 'k2');
  assert.equal(bad.unit_price, 0);
  assert.equal(bad.service?.error, 'Pilih Tipe Pemasangan Keyboard.');
});

const productLine = (p: PosCatalogProduct, qty = 1, extra: Partial<RegisterLine> = {}): RegisterLine => ({
  key: `inv-${p.id}`,
  inventory_item_id: p.id,
  sku: p.sku,
  item_name: p.name,
  unit: p.unit,
  unit_price: Number(p.sell_price),
  qty,
  max_stock: 5,
  item_type: 'product',
  ...extra,
});

it('splits a cart into work-order lines and loose parts, and says what cannot go on an order', () => {
  const job = serviceCartLine(keyboard, kbLine(['keyboard_mount.screwed', 'device_tier.standard', 'sla.regular', 'location.workshop'], {
    technician_note: '  Tombol A mati  ',
    parts: [{ inventory_item_id: 'kb-part', name: 'Keyboard Asus X441', qty: 1, unit_price: 185000 }],
  }), 'base', 'k1');
  const cart = [job, productLine(mouse, 2)];
  assert.equal(isWorkOrderCart(cart), true);
  assert.equal(isWorkOrderCart([productLine(mouse)]), false);
  assert.equal(workOrderBlocker(cart), null);
  assert.deepEqual(workOrderItems(cart), {
    lines: [{
      service_id: keyboard.id,
      option_ids: ['keyboard_mount.screwed', 'device_tier.standard', 'sla.regular', 'location.workshop'],
      customer_supplied_part: false,
      technician_note: 'Tombol A mati',
      parts: [{ inventory_item_id: 'kb-part', qty: 1 }],
    }],
    parts: [{ inventory_item_id: 'mouse', qty: 2 }],
  });

  const manual: RegisterLine = { key: 'm', inventory_item_id: null, sku: null, item_name: 'Ongkir', unit: 'pcs', unit_price: 10000, qty: 1, max_stock: null };
  assert.match(workOrderBlocker([job, manual]) ?? '', /Ongkir/);
  assert.match(workOrderBlocker([job, productLine(mouse, 1, { custom_addon: 5000 })]) ?? '', /Mouse Wireless/);
  assert.match(workOrderBlocker([job, productLine(keyboard, 1, { item_type: 'service', custom_addon: 0 })]) ?? '', /Ganti Keyboard/);
  const broken = serviceCartLine(keyboard, kbLine(['sla.regular']), 'base', 'k2');
  assert.match(workOrderBlocker([broken]) ?? '', /Pilih Tipe Pemasangan Keyboard/);
  assert.match(workOrderBlocker(Array.from({ length: 21 }, (_, i) => ({ ...job, key: `k${i}` }))) ?? '', /20/);
});

it('reprices a cart from a fresh catalog: jobs, their parts, and loose products', () => {
  const job = serviceCartLine(keyboard, kbLine(kbDefaults, { parts: [{ inventory_item_id: 'kb-part', name: 'Keyboard Asus X441', qty: 1, unit_price: 185000 }] }), 'base', 'k1');
  const manual: RegisterLine = { key: 'm', inventory_item_id: null, sku: null, item_name: 'Ongkir', unit: 'pcs', unit_price: 10000, qty: 1, max_stock: null };
  const fresh = [
    { ...keyboard, sell_price: '120000' },
    battery,
    { ...mouse, sell_price: '90000' },
    { ...keyboardPart, sell_price: '190000' },
  ];
  const [j, m, x] = repriceCart([job, productLine(mouse), manual], fresh, 'base');
  assert.equal(j!.unit_price, 120000 + 190000);
  assert.equal(j!.service?.labor_price, 120000);
  assert.equal(j!.service?.parts[0]!.unit_price, 190000);
  assert.equal(m!.unit_price, 90000);
  assert.equal(x!.unit_price, 10000);

  const [gone] = repriceCart([job], [battery], 'base');
  assert.match(gone!.service?.error ?? '', /tidak lagi tersedia/);
});

const order: WorkOrderRow = {
  id: 'wo1', wo_number: 'WO-261215-7F3A', status: 'pending_diagnosis',
  customer_name: 'Budi Santoso', customer_phone: '081234567890', device_label: 'Asus VivoBook X441', device_serial: 'K8N0CV123',
  complaint: 'Beberapa tombol keyboard mati', received_with: 'Charger', technician_id: null, technician_name: null, created_by_name: 'Kasir Uji',
  estimate_min: '100000', estimate_max: '575000', total_amount: '0', total_minutes: 60, difficulty_points: 2,
  sale_id: null, sale_number: null, cancel_reason: null,
  created_at: '2026-12-15T03:12:45.123Z', updated_at: '2026-12-15T03:12:45.123Z', invoiced_at: null,
  items: [
    {
      id: 'i1', line_kind: 'service_labor', inventory_item_id: keyboard.id, labor_item_id: null, sku: keyboard.sku, item_name: 'Ganti Keyboard', qty: 1,
      base_price: '100000', unit_price: '200000', line_total: '200000', customer_supplied_part: false, minutes: 120, difficulty_points: 4, technician_note: 'Cek konektor',
      modifiers: [
        { modifier_option_id: 'keyboard_mount.screwed', group_name: 'Tipe Pemasangan Keyboard', option_name: 'Tanam Baut / Bongkar Mainboard', adjustment_type: 'fixed', amount: '100000', percent_bp: 0, price_delta: '100000', extra_minutes: 60, difficulty_points: 2 },
        { modifier_option_id: null, group_name: 'Kelas Perangkat', option_name: 'Opsi lama', adjustment_type: 'fixed', amount: '0', percent_bp: 0, price_delta: '0', extra_minutes: 0, difficulty_points: 0 },
        { modifier_option_id: 'sla.regular', group_name: 'Prioritas Pengerjaan', option_name: 'Reguler', adjustment_type: 'fixed', amount: '0', percent_bp: 0, price_delta: '0', extra_minutes: 0, difficulty_points: 0 },
        { modifier_option_id: 'location.workshop', group_name: 'Lokasi Layanan', option_name: 'Di Workshop / Toko', adjustment_type: 'fixed', amount: '0', percent_bp: 0, price_delta: '0', extra_minutes: 0, difficulty_points: 0 },
      ],
    },
    { id: 'i2', line_kind: 'sparepart', inventory_item_id: 'kb-part', labor_item_id: 'i1', sku: 'KB-X441', item_name: 'Keyboard Asus X441', qty: 1, base_price: '185000', unit_price: '185000', line_total: '185000', customer_supplied_part: false, minutes: 0, difficulty_points: 0, technician_note: null, modifiers: [] },
    { id: 'i3', line_kind: 'sparepart', inventory_item_id: 'mouse', labor_item_id: null, sku: 'MOUSE-01', item_name: 'Mouse Wireless', qty: 2, base_price: '85000', unit_price: '85000', line_total: '170000', customer_supplied_part: false, minutes: 0, difficulty_points: 0, technician_note: null, modifiers: [] },
  ],
};

it('rebuilds the cart of a work order for billing, with the choices the technician left', () => {
  const { cart, error } = cartFromWorkOrder(order, products, 'base');
  assert.equal(error, null);
  assert.equal(cart.length, 2);
  const [job, loose] = cart;
  // The option that has since been deleted is dropped; the required group it was in is now empty.
  assert.deepEqual(job!.service?.option_ids, ['keyboard_mount.screwed', 'sla.regular', 'location.workshop']);
  assert.equal(job!.service?.error, 'Pilih Kelas Perangkat.');
  assert.equal(job!.service?.technician_note, 'Cek konektor');
  assert.deepEqual(job!.service?.parts, [{ inventory_item_id: 'kb-part', name: 'Keyboard Asus X441', qty: 1, unit_price: 185000 }]);
  assert.equal(loose!.inventory_item_id, 'mouse');
  assert.equal(loose!.qty, 2);
  assert.equal(loose!.unit_price, 85000);

  assert.match(cartFromWorkOrder(order, [battery, mouse, keyboardPart], 'base').error ?? '', /Ganti Keyboard/);
  assert.match(cartFromWorkOrder(order, [keyboard, keyboardPart], 'base').error ?? '', /Mouse Wireless/);
});

it('recognises the 409 that says the price changed, and nothing else', () => {
  assert.deepEqual(priceConflict({ error: 'Harga berubah', expected_total: 285000, actual_total: '300000' }), { expected: 285000, actual: 300000 });
  assert.equal(priceConflict({ error: 'Status order tidak mengizinkan' }), null);
  assert.equal(priceConflict(null), null);
  assert.equal(priceConflict('409'), null);
});

it('checks the intake form with the API limits and sends empty optional fields as null', () => {
  const intake = { customer_name: ' Budi ', customer_phone: '', device_label: 'Asus X441', device_serial: ' ', complaint: 'Mati', received_with: '' };
  assert.equal(intakeError(intake), null);
  assert.deepEqual(intakePayload(intake), { customer_name: 'Budi', customer_phone: null, device_label: 'Asus X441', device_serial: null, complaint: 'Mati', received_with: null });
  assert.match(intakeError({ ...intake, customer_name: 'B' }) ?? '', /Nama pelanggan/);
  assert.match(intakeError({ ...intake, device_label: ' ' }) ?? '', /Perangkat/);
  assert.match(intakeError({ ...intake, complaint: 'ok' }) ?? '', /Keluhan/);
  assert.match(intakeError({ ...intake, customer_phone: '0'.repeat(33) }) ?? '', /telepon/);
  assert.match(intakeError({ ...intake, device_serial: 'x'.repeat(81) }) ?? '', /seri/);
  assert.match(intakeError({ ...intake, received_with: 'x'.repeat(301) }) ?? '', /Kelengkapan/);
});

it('prints only the options that changed the price under a sale line, from its base', () => {
  const item = {
    unit_price: '300000',
    modifiers: [
      { option_name: 'Tanam Baut / Bongkar Mainboard', adjustment_type: 'fixed' as const, percent_bp: 0, price_delta: '100000' },
      { option_name: 'Tambahan Backlight / RGB', adjustment_type: 'fixed' as const, percent_bp: 0, price_delta: '50000' },
      { option_name: 'Reguler', adjustment_type: 'fixed' as const, percent_bp: 0, price_delta: '0' },
      { option_name: 'MacBook', adjustment_type: 'percent' as const, percent_bp: 5000, price_delta: '50000' },
    ],
  };
  assert.deepEqual(receiptModifierLines(item).map((l) => [l.label, plain(l.amount)]), [
    ['Jasa dasar', 'Rp 100.000'],
    ['Tanam Baut / Bongkar Mainboard', '+Rp 100.000'],
    ['Tambahan Backlight / RGB', '+Rp 50.000'],
    ['MacBook (+50% jasa dasar)', '+Rp 50.000'],
  ]);
  assert.deepEqual(receiptModifierLines({ unit_price: '52500', modifiers: [] }), []);
  assert.deepEqual(receiptModifierLines({ unit_price: '50000' }), []);
  assert.deepEqual(receiptModifierLines({ unit_price: '50000', modifiers: [{ ...item.modifiers[2]! }] }), []);
});

it('reads the owner percent and rupiah inputs into what PATCH expects', () => {
  assert.equal(percentInputToBp('20'), 2000);
  assert.equal(percentInputToBp('12,5'), 1250);
  assert.equal(percentInputToBp('0.01'), 1);
  assert.equal(percentInputToBp('1000'), 100000);
  for (const bad of ['0', '1000,01', '-5', '12,345', 'abc', '']) assert.equal(percentInputToBp(bad), null, bad);
  assert.equal(bpToPercentInput(2000), '20');
  assert.equal(bpToPercentInput(1250), '12,5');
  assert.equal(bpToPercentInput(1), '0,01');
  assert.equal(parseSignedRupiah('-50.000'), -50000);
  assert.equal(parseSignedRupiah('120000'), 120000);
  assert.equal(parseSignedRupiah('12,5x'), null);
  assert.equal(parseSignedRupiah(''), null);
});

it('keeps one request id per submission until it succeeds or changes', () => {
  let n = 0;
  const keeper = createRequestIdKeeper(() => `id-${++n}`);
  assert.equal(keeper.idFor('a'), 'id-1');
  assert.equal(keeper.idFor('a'), 'id-1', 'a retry of the same submission reuses its id');
  assert.equal(keeper.idFor('b'), 'id-2', 'a different submission gets a new id');
  keeper.reset();
  assert.equal(keeper.idFor('b'), 'id-3', 'after success the next one is new');
});

it('asks for work orders by status, newest page first', () => {
  assert.equal(workOrdersPath('open', 0), '/api/finance/pos/work-orders?status=open&limit=30&offset=0');
  assert.equal(workOrdersPath('', 30), '/api/finance/pos/work-orders?limit=30&offset=30');
});
