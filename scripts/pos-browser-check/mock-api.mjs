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
 *  `productCount` above zero adds that many made-up products, to time a large catalog. */
export const state = { cashOnly: false, productCount: 0 };
const requests = [];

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

export function startMockApi(port) {
  const server = http.createServer((req, res) => {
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
    if (url.pathname === '/api/me') return json(res, 200, ME);
    if (url.pathname === '/api/finance/pos/catalog') {
      const accounts = state.cashOnly ? CATALOG.accounts.filter((a) => a.type === 'cash') : CATALOG.accounts;
      const products = state.productCount ? [...CATALOG.products, ...generatedProducts(state.productCount)] : CATALOG.products;
      return json(res, 200, { ...CATALOG, accounts, products });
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
