// Mock of the ERP API for the cashier check. Listens on localhost only; nothing leaves this machine.
import http from 'node:http';

const PRODUCT = {
  id: 'p1',
  sku: 'SKU-001',
  barcode: '8991001',
  name: 'Kertas HVS A4',
  unit: 'rim',
  sell_price: '52500',
  cost_price: '40000',
  min_stock: 2,
  total_stock: 14,
  stocks_by_warehouse: { 'wh-1': 14 },
  item_type: 'product',
  allow_custom_price: false,
};
const CATALOG = {
  warehouses: [{ id: 'wh-1', name: 'Gudang Utama', is_default: true }],
  default_warehouse_id: 'wh-1',
  accounts: [
    { id: 'cash-1', name: 'Kas Kecil', type: 'cash', balance: '250000', is_active: true },
    { id: 'bank-1', name: 'BCA Toko', type: 'bank', balance: '5400000', is_active: true },
  ],
  // "Tanpa Harga" is a product nobody has priced yet; "Habis" has nothing left in stock.
  products: [
    PRODUCT,
    { ...PRODUCT, id: 'p2', sku: 'SKU-002', barcode: '8991002', name: 'Tanpa Harga', sell_price: '0' },
    { ...PRODUCT, id: 'p3', sku: 'SKU-003', barcode: '8991003', name: 'Stok Habis', stocks_by_warehouse: { 'wh-1': 0 }, total_stock: 0 },
  ],
};
const ME = {
  employee: {
    id: 'emp-1',
    auth_user_id: 'auth-user-1',
    role_id: 'role-owner',
    employee_code: 'EMP-001',
    full_name: 'Kasir Uji',
    email: 'kasir@example.test',
    username: 'kasir',
    phone: null,
    base_salary: '0',
    is_active: true,
    avatar_object_key: null,
    avatar_url: null,
  },
  role: 'owner',
  role_name: 'Owner',
  permissions: ['finance:view', 'finance:create', 'finance:approve'],
  platform: 'web',
  kpis: { total_cash_balance: '0', low_stock_alerts: 0, pending_attendance_approvals: 0, draft_payroll_runs: 0 },
};

export const sales = [];
/** Work orders the page sent, each with the body it was created from. */
export const workOrders = [];
/** When true the shop has no bank or QRIS account, only cash.
 *  `productCount` above zero adds that many made-up products, to time a large catalog.
 *  `role` controls /api/me role ('owner' | 'finance').
 *  `extras` holds owner-managed catalog items added during a test.
 *  `repair` adds the repair services, whose price depends on the options picked for them;
 *  `repairBump` raises their base price by that much, as a catalog change would. */
export const state = { cashOnly: false, productCount: 0, role: 'owner', extras: [], repair: false, repairBump: 0, qrisMissing: false, qrisAutoPay: false };
/** QRIS payments the cashier opened, newest last. */
export const qrisPayments = [];

/** The shape of the server's dynamic QRIS: the amount sits in tag 54. */
function fakeDynamicQris(amount) {
  const value = String(amount);
  return `00020101021226630011ID.DANA.WWW54${String(value.length).padStart(2, '0')}${value}5802ID5918Ekalliptus Digital6304ABCD`;
}
let extraSeq = 0;
const requests = [];

export function resetCatalogExtras(seed = []) {
  extraSeq = 0;
  state.extras = seed.map((item) => ({ ...item }));
}

const generated = new Map();

// ---------- Repair services: a base price plus the options picked for the job ----------
const group = (code, name, selection, required, options) => ({
  id: code,
  code,
  name,
  scope: 'service',
  selection,
  required,
  max_select: null,
  options: options.map(([suffix, optionName, adjustment_type, amount, percent_bp = 0, extra_minutes = 0, difficulty_points = 0, is_default = false]) => ({
    id: `${code}.${suffix}`,
    code: suffix,
    name: optionName,
    adjustment_type,
    amount: String(amount),
    percent_bp,
    extra_minutes,
    difficulty_points,
    is_default,
  })),
});
const GROUPS = {
  device_tier: group('device_tier', 'Kelas Perangkat', 'single', true, [
    ['standard', 'Laptop Standar', 'fixed', 0, 0, 0, 0, true],
    ['ultrabook', 'Ultrabook / Tipis', 'percent', 0, 2000, 30, 1],
    ['macbook', 'MacBook', 'percent', 0, 5000, 45, 2],
  ]),
  sla: group('sla', 'Prioritas Pengerjaan', 'single', true, [
    ['regular', 'Reguler', 'fixed', 0, 0, 0, 0, true],
    ['express', 'Express / Ditunggu', 'fixed', 50000],
  ]),
  location: group('location', 'Lokasi Layanan', 'single', true, [
    ['workshop', 'Di Workshop / Toko', 'fixed', 0, 0, 0, 0, true],
    ['onsite', 'Panggilan / Onsite Dalam Kota', 'fixed', 100000],
  ]),
  keyboard_mount: group('keyboard_mount', 'Tipe Pemasangan Keyboard', 'single', true, [
    ['clip', 'Non-Tanam / Klip', 'fixed', 0, 0, 0, 0, true],
    ['screwed', 'Tanam Baut / Bongkar Mainboard', 'fixed', 100000, 0, 60, 2],
  ]),
  keyboard_extra: group('keyboard_extra', 'Tambahan Keyboard', 'multi', false, [
    ['backlight', 'Tambahan Backlight / RGB', 'fixed', 50000, 0, 20, 1],
  ]),
  battery_access: group('battery_access', 'Akses Baterai', 'single', true, [
    ['external', 'Eksternal Lepas-Pasang', 'fixed', -50000],
    ['internal', 'Internal Baut Standar', 'fixed', 0, 0, 0, 0, true],
  ]),
  board_damage: group('board_damage', 'Jenis Kerusakan Mainboard', 'single', true, [
    ['power_short', 'Short Ringan / IC Power', 'fixed', 0, 0, 0, 0, true],
    ['reball', 'Reball / Ganti Chipset & VGA', 'fixed', 400000, 0, 240, 5],
  ]),
};
const REPAIR_SERVICES = [
  { id: 'svc-kb', sku: 'SVC-GANTI-KEYBOARD', name: 'Ganti Keyboard', sell_price: 100000, base_minutes: 60, difficulty_points: 2, diagnosis_required: false, groups: ['keyboard_mount', 'keyboard_extra', 'device_tier', 'sla', 'location'] },
  { id: 'svc-bat', sku: 'SVC-GANTI-BATERAI', name: 'Ganti Baterai', sell_price: 50000, base_minutes: 30, difficulty_points: 1, diagnosis_required: false, groups: ['battery_access', 'device_tier', 'sla', 'location'] },
  { id: 'svc-dead', sku: 'SVC-MATI-TOTAL', name: 'Servis Mati Total / Motherboard', sell_price: 250000, base_minutes: 240, difficulty_points: 5, diagnosis_required: true, groups: ['board_damage', 'device_tier', 'sla', 'location'] },
];

/** The repair services as the catalog sends them. */
function repairProducts() {
  return REPAIR_SERVICES.map((service) => ({
    id: service.id,
    sku: service.sku,
    barcode: null,
    name: service.name,
    unit: 'jasa',
    cost_price: '0',
    sell_price: String(service.sell_price + state.repairBump),
    min_stock: 0,
    image_object_key: null,
    is_active: true,
    item_type: 'service',
    allow_custom_price: false,
    stocks_by_warehouse: {},
    total_stock: 0,
    base_minutes: service.base_minutes,
    difficulty_points: service.difficulty_points,
    diagnosis_required: service.diagnosis_required,
    service_category: { code: 'hardware', name: 'Perbaikan Hardware' },
    modifier_groups: service.groups.map((code) => GROUPS[code]),
  }));
}

const percentOf = (base, basisPoints) => Math.floor((base * basisPoints + 5000) / 10000);

/** Prices a job the way the shop does: fixed options in rupiah, percent options of the base price. */
function priceJob(service, optionIds) {
  const base = Number(service.sell_price);
  let fixed = 0;
  let percent = 0;
  const modifiers = [];
  for (const modifierGroup of service.modifier_groups) {
    const picked = modifierGroup.options.filter((option) => optionIds.includes(option.id));
    if (modifierGroup.required && picked.length === 0) return { error: `Pilih ${modifierGroup.name}.` };
    for (const option of picked) {
      const delta = option.adjustment_type === 'fixed' ? Number(option.amount) : percentOf(base, option.percent_bp);
      if (option.adjustment_type === 'fixed') fixed += delta;
      else percent += delta;
      modifiers.push({ modifier_option_id: option.id, group_name: modifierGroup.name, option_name: option.name, adjustment_type: option.adjustment_type, amount: option.amount, percent_bp: option.percent_bp, price_delta: String(delta), extra_minutes: option.extra_minutes, difficulty_points: option.difficulty_points });
    }
  }
  return { unit_price: Math.max(0, base + fixed + percent), modifiers };
}

/** The lines of a work order from what the page sent, or why they cannot be priced. */
function buildOrderItems(body, products) {
  const items = [];
  for (const line of body.lines ?? []) {
    const service = products.find((p) => p.id === line.service_id);
    if (!service?.modifier_groups) return { error: `Layanan ${line.service_id} tidak ditemukan.` };
    const priced = priceJob(service, line.option_ids ?? []);
    if (priced.error) return priced;
    items.push({
      id: `li-${items.length + 1}`,
      line_kind: 'service_labor',
      inventory_item_id: service.id,
      labor_item_id: null,
      sku: service.sku,
      item_name: service.name,
      qty: 1,
      base_price: service.sell_price,
      unit_price: String(priced.unit_price),
      line_total: String(priced.unit_price),
      customer_supplied_part: Boolean(line.customer_supplied_part),
      minutes: service.base_minutes + priced.modifiers.reduce((sum, m) => sum + m.extra_minutes, 0),
      difficulty_points: service.difficulty_points + priced.modifiers.reduce((sum, m) => sum + m.difficulty_points, 0),
      technician_note: line.technician_note ?? null,
      modifiers: priced.modifiers,
    });
    for (const part of line.parts ?? []) items.push(partItem(part, items, products, `li-${items.length}`));
  }
  for (const part of body.parts ?? []) items.push(partItem(part, items, products, null));
  return { items };
}

function partItem(part, items, products, laborItemId) {
  const product = products.find((p) => p.id === part.inventory_item_id);
  const unitPrice = Number(product?.sell_price ?? 0);
  return {
    id: `li-${items.length + 1}`,
    line_kind: 'sparepart',
    inventory_item_id: part.inventory_item_id,
    labor_item_id: laborItemId,
    sku: product?.sku ?? null,
    item_name: product?.name ?? part.inventory_item_id,
    qty: part.qty,
    base_price: String(unitPrice),
    unit_price: String(unitPrice),
    line_total: String(unitPrice * part.qty),
    customer_supplied_part: false,
    minutes: 0,
    difficulty_points: 0,
    technician_note: null,
    modifiers: [],
  };
}

const now = () => new Date().toISOString();

function newWorkOrder(body, products) {
  const built = buildOrderItems(body, products);
  if (built.error) return built;
  const total = built.items.reduce((sum, item) => sum + Number(item.line_total), 0);
  return {
    order: {
      id: `wo-${workOrders.length + 1}`,
      wo_number: `WO-UJI-${String(workOrders.length + 1).padStart(4, '0')}`,
      status: body.checkout || body.status !== 'pending_diagnosis' ? 'invoiced' : 'pending_diagnosis',
      customer_name: body.customer_name,
      customer_phone: body.customer_phone ?? null,
      device_label: body.device_label,
      device_serial: body.device_serial ?? null,
      complaint: body.complaint,
      received_with: body.received_with ?? null,
      technician_id: null,
      technician_name: null,
      created_by_name: 'Kasir Uji',
      estimate_min: String(total),
      estimate_max: String(total),
      total_amount: String(total),
      total_minutes: built.items.reduce((sum, item) => sum + item.minutes, 0),
      difficulty_points: built.items.reduce((sum, item) => sum + item.difficulty_points, 0),
      sale_id: body.checkout ? `sale-${sales.length}` : null,
      sale_number: body.checkout ? `POS-UJI-${sales.length}` : null,
      cancel_reason: null,
      created_at: now(),
      updated_at: now(),
      invoiced_at: body.checkout ? 'invoiced' : null,
      items: built.items,
    },
    total,
  };
}

/** `count` made-up products whose names share little, so that a search has to look at them all. */
function generatedProducts(count) {
  if (!generated.has(count)) {
    const kinds = ['Kertas', 'Tinta', 'Pulpen', 'Banner', 'Kabel', 'Amplop'];
    generated.set(
      count,
      Array.from({ length: count }, (_, i) => ({
        ...PRODUCT,
        id: `gen-${i}`,
        sku: `GEN-${String(i).padStart(5, '0')}`,
        barcode: `88${String(i).padStart(6, '0')}`,
        name: `${kinds[i % kinds.length]} Uji ${String(i).padStart(5, '0')}`,
        sell_price: String(1000 + i),
      })),
    );
  }
  return generated.get(count);
}

function json(res, status, body) {
  res.writeHead(status, { 'content-type': 'application/json', 'access-control-allow-origin': '*' });
  res.end(JSON.stringify(body));
}

function readJson(req) {
  return new Promise((resolve) => {
    let raw = '';
    req.on('data', (c) => (raw += c));
    req.on('end', () => resolve(raw ? JSON.parse(raw) : {}));
  });
}

export function startMockApi(port) {
  const server = http.createServer(async (req, res) => {
    const url = new URL(req.url, 'http://localhost');
    if (req.method === 'OPTIONS') {
      res.writeHead(204, {
        'access-control-allow-origin': '*',
        'access-control-allow-headers': '*',
        'access-control-allow-methods': '*',
      });
      return res.end();
    }
    requests.push(`${req.method} ${url.pathname}`);
    if (url.pathname === '/api/me') {
      return json(res, 200, {
        ...ME,
        role: state.role,
        role_name: state.role === 'owner' ? 'Owner' : 'Finance',
      });
    }
    if (url.pathname === '/api/finance/pos/catalog') {
      const accounts = state.cashOnly ? CATALOG.accounts.filter((a) => a.type === 'cash') : CATALOG.accounts;
      const base = [...CATALOG.products, ...state.extras];
      const repaired = state.repair ? repairProducts() : [];
      const products = state.productCount ? [...base, ...generatedProducts(state.productCount)] : [...base, ...repaired];
      return json(res, 200, { ...CATALOG, accounts, products, percent_basis: 'base' });
    }
    if (url.pathname === '/api/finance/pos/qris-payments' && req.method === 'POST') {
      if (state.qrisMissing) return json(res, 503, { error: 'QRIS toko belum diatur. Hubungi Owner.' });
      const body = await readJson(req);
      const amount = Number(body.amount);
      if (!Number.isInteger(amount) || amount < 1000) return json(res, 400, { error: { formErrors: [], fieldErrors: { amount: ['Expected a whole rupiah from 1000'] } } });
      const payment = { id: `qp-${qrisPayments.length + 1}`, amount, auto_match: !state.manualOnly, gross_amount: amount, status: 'pending', confirmed_via: null, sale_id: null, polls: 0 };
      qrisPayments.push(payment);
      const { polls, ...shown } = payment;
      return json(res, 201, { ...shown, qris: fakeDynamicQris(payment.gross_amount), merchant_name: 'Ekalliptus Digital', expires_in_seconds: 1800 });
    }
    const qrisRoute = url.pathname.match(/^\/api\/finance\/pos\/qris-payments\/(qp-\d+)(\/cancel)?$/);
    if (qrisRoute) {
      const payment = qrisPayments.find((p) => p.id === qrisRoute[1]);
      if (!payment) return json(res, 404, { error: 'Pembayaran QRIS tidak ditemukan.' });
      if (qrisRoute[2] && req.method === 'POST') {
        if (payment.status === 'paid') return json(res, 409, { error: 'Uang untuk pembayaran ini sudah masuk; selesaikan penjualannya.' });
        payment.status = 'cancelled';
      } else if (req.method === 'GET' && payment.status === 'pending' && state.qrisAutoPay) {
        // The phone reports the money on the second look, as if the customer took a moment.
        payment.polls += 1;
        if (payment.polls >= 2) Object.assign(payment, { status: 'paid', confirmed_via: 'relay' });
      }
      const { polls, ...shown } = payment;
      return json(res, 200, shown);
    }
    if (url.pathname === '/api/finance/pos/qris' && req.method === 'GET') {
      if (state.qrisMissing) return json(res, 503, { error: 'QRIS toko belum diatur. Hubungi Owner.' });
      const amount = Number(url.searchParams.get('amount'));
      if (!Number.isInteger(amount) || amount < 1) return json(res, 400, { error: { formErrors: [], fieldErrors: { amount: ['Expected a whole rupiah from 1'] } } });
      return json(res, 200, { qris: fakeDynamicQris(amount), amount, merchant_name: 'Ekalliptus Digital', merchant_city: 'Kota Tegal' });
    }
    if (url.pathname === '/api/finance/pos/modifier-groups' && req.method === 'GET') {
      if (state.role !== 'owner') return json(res, 403, { error: 'Hanya role Owner yang dapat mengelola opsi jasa.' });
      return json(res, 200, { groups: Object.values(GROUPS) });
    }
    if (url.pathname.startsWith('/api/finance/pos/modifier-options/') && req.method === 'PATCH') {
      if (state.role !== 'owner') return json(res, 403, { error: 'Hanya role Owner yang dapat mengelola opsi jasa.' });
      const optionId = url.pathname.split('/').pop();
      const option = Object.values(GROUPS).flatMap((g) => g.options).find((o) => o.id === optionId);
      if (!option) return json(res, 404, { error: 'Opsi tidak ditemukan.' });
      const body = await readJson(req);
      if (body.amount !== undefined) option.amount = String(body.amount);
      if (body.percent_bp !== undefined) option.percent_bp = body.percent_bp;
      if (body.name !== undefined) option.name = body.name;
      return json(res, 200, { option });
    }
    if (url.pathname === '/api/finance/pos/work-orders' && req.method === 'POST') {
      const body = await readJson(req);
      const products = [...CATALOG.products, ...state.extras, ...(state.repair ? repairProducts() : [])];
      const created = newWorkOrder(body, products);
      if (created.error) return json(res, 400, { error: created.error });
      if (body.checkout && body.checkout.expected_total !== created.total) {
        return json(res, 409, { error: 'Harga berubah sejak dihitung. Muat ulang katalog.', expected_total: body.checkout.expected_total, actual_total: created.total });
      }
      const again = workOrders.find((entry) => entry.body.request_id && entry.body.request_id === body.request_id);
      if (again) return json(res, 200, { work_order: again.order, sale: again.sale, low_stock_alerts: [] });
      sales.push({ payment_method: body.checkout?.payment_method, account_id: body.checkout?.account_id, paid_amount: body.checkout?.paid_amount, items: created.order.items });
      const entry = {
        body,
        order: created.order,
        sale: body.checkout
          ? {
              id: created.order.sale_id,
              sale_number: created.order.sale_number,
              created_at: now(),
              cashier_name: 'Kasir Uji',
              customer_name: body.customer_name,
              payment_method: body.checkout.payment_method,
              account_name: 'Kas Kecil',
              subtotal: String(created.total),
              discount_type: 'none',
              discount_value: 0,
              discount_amount: '0',
              tax_percent: 0,
              tax_amount: '0',
              total_amount: String(created.total),
              paid_amount: String(body.checkout.paid_amount),
              change_amount: String(Math.max(0, body.checkout.paid_amount - created.total)),
              status: 'completed',
              items: created.order.items,
            }
          : null,
      };
      workOrders.push(entry);
      return json(res, 201, { work_order: entry.order, sale: entry.sale, low_stock_alerts: [] });
    }
    if (url.pathname === '/api/finance/pos/work-orders' && req.method === 'GET') {
      const status = url.searchParams.get('status');
      const open = ['pending_diagnosis', 'in_progress', 'ready'];
      const list = workOrders
        .map((entry) => entry.order)
        .filter((order) => !status || (status === 'open' ? open.includes(order.status) : order.status === status))
        .reverse();
      return json(res, 200, { work_orders: list, has_more: false });
    }
    const workOrderRoute = url.pathname.match(/^\/api\/finance\/pos\/work-orders\/(wo-\d+)(?:\/(invoice|status))?$/);
    if (workOrderRoute && req.method === 'GET') {
      const entry = workOrders.find((item) => item.order.id === workOrderRoute[1]);
      return entry ? json(res, 200, { work_order: entry.order }) : json(res, 404, { error: 'Work order tidak ditemukan.' });
    }
    if (workOrderRoute?.[2] === 'invoice' && req.method === 'POST') {
      const entry = workOrders.find((item) => item.order.id === workOrderRoute[1]);
      if (!entry) return json(res, 404, { error: 'Work order tidak ditemukan.' });
      if (!['pending_diagnosis', 'in_progress', 'ready'].includes(entry.order.status)) {
        return json(res, 409, { error: 'Work order ini sudah ditutup.' });
      }
      const body = await readJson(req);
      const products = [...CATALOG.products, ...state.extras, ...(state.repair ? repairProducts() : [])];
      const built = buildOrderItems({ lines: body.lines ?? [], parts: body.parts ?? [] }, products);
      if (built.error) return json(res, 400, { error: built.error });
      const total = built.items.reduce((sum, item) => sum + Number(item.line_total), 0);
      if (total > 0 && !body.checkout) return json(res, 400, { error: 'Total lebih dari Rp 0 harus dibayar.' });
      if (body.checkout && body.checkout.expected_total !== total) {
        return json(res, 409, { error: 'Harga berubah sejak dihitung. Muat ulang katalog.', expected_total: body.checkout.expected_total, actual_total: total });
      }
      Object.assign(entry.order, { items: built.items, total_amount: String(total), estimate_min: String(total), estimate_max: String(total), status: 'invoiced', updated_at: now(), invoiced_at: now() });
      if (body.checkout) sales.push({ payment_method: body.checkout.payment_method, account_id: body.checkout.account_id, paid_amount: body.checkout.paid_amount });
      return json(res, 200, { work_order: entry.order, sale: null, low_stock_alerts: [] });
    }
    if (workOrderRoute?.[2] === 'status' && req.method === 'POST') {
      const entry = workOrders.find((item) => item.order.id === workOrderRoute[1]);
      if (!entry) return json(res, 404, { error: 'Work order tidak ditemukan.' });
      if (!['pending_diagnosis', 'in_progress', 'ready'].includes(entry.order.status)) {
        return json(res, 409, { error: 'Work order ini sudah ditutup.' });
      }
      const body = await readJson(req);
      Object.assign(entry.order, { status: body.status, cancel_reason: body.cancel_reason ?? null, updated_at: now() });
      return json(res, 200, { work_order: entry.order });
    }
    if (url.pathname === '/api/finance/pos/catalog/items' && req.method === 'POST') {
      if (state.role !== 'owner') {
        return json(res, 403, { error: 'Hanya role Owner yang dapat mengelola katalog produk dan jasa POS.' });
      }
      const body = await readJson(req);
      extraSeq += 1;
      const itemType = body.item_type === 'service' ? 'service' : 'product';
      const qty = itemType === 'service' ? 0 : Number(body.initial_stock ?? 0);
      const item = {
        id: `extra-${extraSeq}`,
        sku: body.sku?.trim() || `${itemType === 'service' ? 'SVC' : 'PRD'}-${String(extraSeq).padStart(4, '0')}`,
        barcode: body.barcode?.trim() || null,
        name: String(body.name ?? ''),
        unit: body.unit?.trim() || (itemType === 'service' ? 'jasa' : 'pcs'),
        cost_price: String(body.cost_price ?? 0),
        sell_price: String(body.sell_price ?? 0),
        min_stock: itemType === 'service' ? 0 : Number(body.min_stock ?? 0),
        image_object_key: null,
        is_active: true,
        item_type: itemType,
        allow_custom_price: body.allow_custom_price ?? itemType === 'service',
        stocks_by_warehouse: itemType === 'service' ? {} : { 'wh-1': qty },
        total_stock: qty,
      };
      state.extras.unshift(item);
      return json(res, 201, { item, stocks_by_warehouse: item.stocks_by_warehouse, total_stock: qty });
    }
    if (url.pathname.startsWith('/api/finance/pos/catalog/items/') && req.method === 'PATCH') {
      if (state.role !== 'owner') {
        return json(res, 403, { error: 'Hanya role Owner yang dapat mengelola katalog produk dan jasa POS.' });
      }
      const itemId = url.pathname.split('/').pop();
      const idx = state.extras.findIndex((p) => p.id === itemId);
      if (idx === -1) return json(res, 404, { error: 'Item katalog tidak ditemukan.' });
      const body = await readJson(req);
      const cur = state.extras[idx];
      const nextType = body.item_type ?? cur.item_type;
      const nextQty = nextType === 'service' ? 0 : (body.stock_qty !== undefined ? Number(body.stock_qty) : cur.total_stock);
      const updated = {
        ...cur,
        ...(body.name !== undefined ? { name: String(body.name) } : {}),
        ...(body.item_type !== undefined ? { item_type: nextType } : {}),
        ...(body.unit !== undefined ? { unit: String(body.unit) } : {}),
        ...(body.sell_price !== undefined ? { sell_price: String(body.sell_price) } : {}),
        ...(body.cost_price !== undefined ? { cost_price: String(body.cost_price) } : {}),
        ...(body.allow_custom_price !== undefined ? { allow_custom_price: Boolean(body.allow_custom_price) } : {}),
        ...(body.min_stock !== undefined ? { min_stock: Number(body.min_stock) } : {}),
        stocks_by_warehouse: nextType === 'service' ? {} : { 'wh-1': nextQty },
        total_stock: nextQty,
      };
      state.extras[idx] = updated;
      return json(res, 200, { item: updated, stocks_by_warehouse: updated.stocks_by_warehouse, total_stock: nextQty });
    }
    if (url.pathname.startsWith('/api/finance/pos/catalog/items/') && req.method === 'DELETE') {
      if (state.role !== 'owner') {
        return json(res, 403, { error: 'Hanya role Owner yang dapat mengelola katalog produk dan jasa POS.' });
      }
      const itemId = url.pathname.split('/').pop();
      const idx = state.extras.findIndex((p) => p.id === itemId);
      if (idx === -1) return json(res, 404, { error: 'Item katalog tidak ditemukan.' });
      state.extras.splice(idx, 1);
      return json(res, 200, { deleted: true, mode: 'hard', id: itemId });
    }
    if (url.pathname === '/api/finance/pos/sales' && req.method === 'GET') {
      return json(res, 200, { sales: [], report: { today_revenue: '0', today_count: 0, today_avg_ticket: '0', void_count: 0, by_payment_method: {}, top_products: [], accounts: [] } });
    }
    if (url.pathname === '/api/finance/pos/sales' && req.method === 'POST') {
      let raw = '';
      req.on('data', (c) => (raw += c));
      return req.on('end', () => {
        const body = JSON.parse(raw);
        sales.push(body);
        json(res, 201, {
          sale: {
            id: `sale-${sales.length}`,
            sale_number: `POS-00${sales.length}`,
            created_at: new Date().toISOString(),
            cashier_name: 'Kasir Uji',
            payment_method: body.payment_method,
            status: 'completed',
            subtotal: '0',
            discount_amount: '0',
            tax_percent: 0,
            tax_amount: '0',
            total_amount: '0',
            paid_amount: String(body.paid_amount),
            change_amount: '0',
            items: body.items,
          },
          txid: `tx-${sales.length}`,
          low_stock_alerts: [],
        });
      });
    }
    // Anything else the shell asks for: an empty, successful answer.
    if (url.pathname.startsWith('/api/')) return json(res, 200, {});
    json(res, 404, { message: 'not mocked' });
  });
  return new Promise((resolve) => server.listen(port, '127.0.0.1', () => resolve({ server, requests })));
}
