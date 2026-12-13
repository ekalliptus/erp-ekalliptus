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
/** When true the shop has no bank or QRIS account, only cash.
 *  `productCount` above zero adds that many made-up products, to time a large catalog.
 *  `role` controls /api/me role ('owner' | 'finance').
 *  `extras` holds owner-managed catalog items added during a test. */
export const state = { cashOnly: false, productCount: 0, role: 'owner', extras: [] };
let extraSeq = 0;
const requests = [];

export function resetCatalogExtras(seed = []) {
  extraSeq = 0;
  state.extras = seed.map((item) => ({ ...item }));
}

const generated = new Map();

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
      const products = state.productCount ? [...base, ...generatedProducts(state.productCount)] : base;
      return json(res, 200, { ...CATALOG, accounts, products });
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
