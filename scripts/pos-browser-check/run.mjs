// Drives the real FinancePage in headless Chrome against the mock API, using only the DevTools
// protocol over a WebSocket (no browser-automation package). Prints PASS/FAIL per scenario.
//
// Touches nothing outside this machine: the API is a mock on 127.0.0.1 and every request to the
// Supabase URL is blocked. Run from anywhere:  node scripts/pos-browser-check/run.mjs
// Add `--measure 500,2000` to also time the search on catalogs that large.
import { spawn } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { startMockApi, resetCatalogExtras, sales, state } from './mock-api.mjs';

// <repo>/scripts/pos-browser-check -> the repo root, whatever it is called and wherever it lives.
const REPO = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');
const WEB_DIR = join(REPO, 'apps', 'web');
const VITE_BIN = join(REPO, 'node_modules', 'vite', 'bin', 'vite.js');

const API_PORT = 4871;
const VITE_PORT = 4872;
const CHROME = process.env.CHROME_PATH ?? 'C:/Program Files/Google/Chrome/Application/chrome.exe';
const results = [];
let ws;
let msgId = 0;
const pending = new Map();
const consoleErrors = [];

function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

async function waitForPort(port, label, tries = 90) {
  for (let i = 0; i < tries; i++) {
    try {
      const res = await fetch(`http://127.0.0.1:${port}/`, { method: 'HEAD' }).catch(() => null);
      if (res) return;
    } catch {}
    await sleep(250);
  }
  throw new Error(`${label} did not start on port ${port}`);
}

function send(method, params = {}, sessionId) {
  const id = ++msgId;
  const payload = { id, method, params };
  if (sessionId) payload.sessionId = sessionId;
  ws.send(JSON.stringify(payload));
  return new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
}

let pageSession;
async function evaluate(expression) {
  const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }, pageSession);
  if (r.exceptionDetails) throw new Error('page error: ' + (r.exceptionDetails.exception?.description ?? 'unknown'));
  return r.result.value;
}

async function waitUntil(expression, label, timeoutMs = 15000) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    if (await evaluate(expression)) return true;
    await sleep(120);
  }
  throw new Error(`timed out waiting for: ${label}`);
}

/** Clicks the first on-screen element whose text or aria-label matches. */
async function clickText(text, { exact = true, nth = 0 } = {}) {
  const ok = await evaluate(`(() => {
    const want = ${JSON.stringify(text)};
    const exact = ${exact};
    const nodes = [...document.querySelectorAll('button, a, [role="button"], input, select')];
    const hits = nodes.filter((n) => {
      const label = (n.getAttribute('aria-label') || '') + ' ' + (n.textContent || '').trim();
      if (exact) return label.trim() === want || (n.getAttribute('aria-label') || '') === want;
      return label.includes(want);
    });
    const el = hits[${nth}];
    if (!el) return false;
    el.scrollIntoView({ block: 'center' });
    el.click();
    return true;
  })()`);
  if (!ok) throw new Error(`no clickable element with text "${text}"`);
  await sleep(250);
}

async function visibleText() {
  return evaluate(`(document.body && document.body.innerText) || ''`);
}

async function scenario(name, fn) {
  try {
    await fn();
    results.push({ name, ok: true });
    console.log(`PASS  ${name}`);
  } catch (err) {
    results.push({ name, ok: false, error: String(err.message ?? err) });
    console.log(`FAIL  ${name}\n      ${String(err.message ?? err).split('\n')[0]}`);
  }
}

const { server, requests } = await startMockApi(API_PORT);

const profileDir = mkdtempSync(join(tmpdir(), 'pos-chrome-'));
const chrome = spawn(
  CHROME,
  [
    '--headless=new',
    '--remote-debugging-port=9333',
    `--user-data-dir=${profileDir}`,
    '--no-first-run',
    '--no-default-browser-check',
    '--window-size=1280,860',
    '--disable-extensions',
    '--no-proxy-server',
    'about:blank',
  ],
  { stdio: 'ignore' },
);

// Started through node directly so the process can be ended by pid; a `cmd /c` wrapper would
// leave the real server running.
const vite = spawn(
  process.execPath,
  [VITE_BIN, '--port', String(VITE_PORT), '--strictPort', '--host', '127.0.0.1'],
  {
    cwd: WEB_DIR,
    stdio: 'ignore',
    env: {
      ...process.env,
      VITE_API_BASE_URL: `http://127.0.0.1:${API_PORT}`,
      VITE_SUPABASE_URL: 'http://127.0.0.1:4873',
      VITE_SUPABASE_ANON_KEY: 'local-test-anon-key',
    },
  },
);

function killTree(proc) {
  if (!proc?.pid) return;
  try {
    if (process.platform === 'win32') {
      spawn('taskkill', ['/PID', String(proc.pid), '/T', '/F'], { stdio: 'ignore' });
    } else {
      proc.kill('SIGTERM');
    }
  } catch {}
}

try {
  await waitForPort(VITE_PORT, 'vite');
  await waitForPort(9333, 'chrome', 40);

  const targets = await (await fetch('http://127.0.0.1:9333/json')).json();
  const target = targets.find((t) => t.type === 'page');
  ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((res, rej) => {
    ws.onopen = res;
    ws.onerror = rej;
  });
  ws.onmessage = (ev) => {
    const m = JSON.parse(ev.data);
    if (m.id && pending.has(m.id)) {
      const p = pending.get(m.id);
      pending.delete(m.id);
      m.error ? p.reject(new Error(m.error.message)) : p.resolve(m.result);
    } else if (m.method === 'Runtime.exceptionThrown') {
      consoleErrors.push(m.params.exceptionDetails.exception?.description ?? 'exception');
    }
  };

  const { targetId } = await send('Target.createTarget', { url: 'about:blank' });
  const { sessionId: sid } = await send('Target.attachToTarget', { targetId, flatten: true });
  pageSession = sid;
  await send('Page.enable', {}, sid);
  await send('Runtime.enable', {}, sid);
  await send('Network.enable', {}, sid);

  // Every request leaves through here: API and Vite are allowed, Supabase never is.
  const blocked = [];
  await send(
    'Fetch.enable',
    {
      patterns: [{ urlPattern: '*' }],
    },
    sid,
  );
  ws.addEventListener('message', (ev) => {
    const m = JSON.parse(ev.data);
    if (m.method === 'Fetch.requestPaused' && m.sessionId === sid) {
      const url = m.params.request.url;
      if (url.startsWith('http://127.0.0.1:4873')) {
        blocked.push(url);
        send('Fetch.failRequest', { requestId: m.params.requestId, errorReason: 'ConnectionRefused' }, sid).catch(() => {});
      } else {
        send('Fetch.continueRequest', { requestId: m.params.requestId }, sid).catch(() => {});
      }
    }
  });

  const expiresAt = Math.floor(Date.now() / 1000) + 3600;
  const session = {
    access_token: 'fake.access.token',
    refresh_token: 'fake-refresh',
    expires_at: expiresAt,
    expires_in: 3600,
    token_type: 'bearer',
    user: { id: 'auth-user-1', aud: 'authenticated', email: 'kasir@example.test', app_metadata: {}, user_metadata: {} },
  };

  async function openFinance({ cashOnly = false, role = 'owner', extras = [], theme = 'light', width = 1280, height = 860 } = {}) {
    sales.length = 0;
    state.cashOnly = cashOnly;
    state.role = role;
    resetCatalogExtras(extras);
    await send(
      'Emulation.setDeviceMetricsOverride',
      { width, height, deviceScaleFactor: 1, mobile: width < 640 },
      sid,
    );
    await send('Page.navigate', { url: `http://127.0.0.1:${VITE_PORT}/login` }, sid);
    await waitUntil(`Boolean(document.body)`, 'login page', 15000);
    const origin = `http://127.0.0.1:${VITE_PORT}`;
    // Supabase keys the session by the hostname's first dotted part, so 127.0.0.1 becomes "127".
    await evaluate(`(() => {
      localStorage.setItem('sb-127-auth-token', JSON.stringify(${JSON.stringify(session)}));
      localStorage.setItem('ep-theme', ${JSON.stringify(theme)});
      return location.origin;
    })()`);
    await send('Page.navigate', { url: `${origin}/finance` }, sid);
    try {
      await waitUntil(`Boolean(document.body) && document.body.innerText.includes('Kertas HVS A4')`, 'product tile', 20000);
      await evaluate(`document.documentElement.classList.toggle('dark', ${JSON.stringify(theme === 'dark')})`);
      await sleep(150);
    } catch (err) {
      const text = await visibleText();
      console.log(`\n[diag] url=${await evaluate('location.href')}`);
      console.log(`[diag] body: ${text.replace(/\s+/g, ' ').slice(0, 300)}`);
      console.log(`[diag] api requests so far: ${requests.slice(-8).join(' | ')}`);
      throw err;
    }
  }

  /** Types into an input by id the way a user would, so Vue's v-model sees it. */
  async function typeInto(selector, value) {
    const ok = await evaluate(`(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      if (!el) return false;
      el.focus();
      el.value = ${JSON.stringify(value)};
      el.dispatchEvent(new Event('input', { bubbles: true }));
      el.dispatchEvent(new Event('change', { bubbles: true }));
      return true;
    })()`);
    if (!ok) throw new Error('input not found: ' + selector);
    await sleep(150);
  }

  async function cartCount() {
    return evaluate(`(() => {
      const h = [...document.querySelectorAll('h2')].find((x) => x.textContent.includes('Keranjang'));
      if (!h) return -1;
      return Number(((h.querySelector('span') || {}).textContent || '0').trim());
    })()`);
  }

  /** Waits for the mock API to have recorded `n` sales; the list lives in this process, not the page. */
  async function waitSales(n, timeoutMs = 12000) {
    const start = Date.now();
    while (Date.now() - start < timeoutMs) {
      if (sales.length >= n) return;
      await sleep(120);
    }
    const txt = (await visibleText()).replace(/\s+/g, ' ');
    throw new Error(`no sale request #${n}; body=` + txt.slice(0, 320));
  }

  const inCart = async (name) => waitUntil(`(() => {
    const section = document.querySelector('section[aria-label="Keranjang"]');
    return !!section && section.innerText.includes(${JSON.stringify(name)});
  })()`, `${name} in cart`);

  await scenario('cash: tile, Uang pas, sale recorded to the cash account, cart emptied', async () => {
    await openFinance();
    await clickText('Kertas HVS A4', { exact: false });
    if ((await cartCount()) !== 1) throw new Error('tile tap did not add the product; cart=' + (await cartCount()));
    await clickText('Tunai', { exact: false });
    await waitUntil(`document.body.innerText.includes('Uang pas')`, 'payment dialog');
    // Nothing typed: confirming is not possible yet.
    const before = await evaluate(`(() => {
      const b = [...document.querySelectorAll('button')].find((x) => x.textContent.trim().startsWith('Terima'));
      return b ? { disabled: b.disabled, text: b.textContent.trim() } : null;
    })()`);
    if (!before || !before.disabled) throw new Error('confirm enabled before an amount was chosen: ' + JSON.stringify(before));
    await clickText('Uang pas');
    await clickText('Terima', { exact: false });
    await waitSales(1);
    const sale = sales[0];
    if (sale.payment_method !== 'cash') throw new Error('method ' + sale.payment_method);
    if (sale.account_id !== 'cash-1') throw new Error('account ' + sale.account_id);
    if (sale.paid_amount !== 52500) throw new Error('paid ' + sale.paid_amount);
    if (sale.items?.length !== 1 || sale.items[0].inventory_item_id !== 'p1') throw new Error('items ' + JSON.stringify(sale.items));
    if (sale.warehouse_id !== 'wh-1') throw new Error('warehouse ' + sale.warehouse_id);
    await waitUntil(`(async () => (await 0) === 0)()`.replace('(async () => (await 0) === 0)()', 'true'), '', 10);
    await sleep(500);
    if ((await cartCount()) !== 0) throw new Error('cart not emptied; cart=' + (await cartCount()));
  });

  await scenario('manual item: added from the page button and sent with the sale', async () => {
    await clickText('Item manual', { exact: true });
    await waitUntil(`!!document.querySelector('#pos-manual-name')`, 'manual drawer');
    await typeInto('#pos-manual-name', 'Jasa Pasang');
    await typeInto('#pos-manual-price', '25000');
    await clickText('Tambahkan ke Keranjang');
    await inCart('Jasa Pasang');
    if (sales.length !== 1) throw new Error('adding a manual item must not record a sale');
    // The page's own button for a typed item goes through the same cart.
    await clickText('Tunai', { exact: false });
    await waitUntil(`document.body.innerText.includes('Uang pas')`, 'payment dialog');
    await clickText('Uang pas');
    await clickText('Terima', { exact: false });
    await waitSales(2);
    const sale = sales[1];
    if (sale.items?.length !== 1 || sale.items[0].inventory_item_id) throw new Error('manual item sent as stock: ' + JSON.stringify(sale.items));
    if (sale.items[0].item_name !== 'Jasa Pasang' || sale.items[0].unit_price !== 25000) throw new Error('manual item ' + JSON.stringify(sale.items[0]));
    if (sale.paid_amount !== 25000) throw new Error('paid ' + sale.paid_amount);
  });

  await scenario('scanner: a scanned barcode adds its product through the page', async () => {
    const before = await cartCount();
    await clickText('Scan barcode', { exact: true });
    await waitUntil(`!!document.querySelector('input[placeholder="Ketik / scan barcode atau SKU..."]')`, 'scan field');
    await typeInto('input[placeholder="Ketik / scan barcode atau SKU..."]', '8991001');
    await evaluate(`document.querySelector('input[placeholder="Ketik / scan barcode atau SKU..."]').form.requestSubmit()`);
    await inCart('Kertas HVS A4');
    if ((await cartCount()) !== before + 1) throw new Error(`scan did not add one unit; cart ${before} -> ${await cartCount()}`);
    if (sales.length !== 2) throw new Error('a scan must not record a sale by itself');
  });

  await scenario('QRIS: settled for exactly the total into the bank account', async () => {
    // The scan from the previous scenario is still in the cart: one sheet of paper.
    const state = await evaluate(`(() => {
      const b = [...document.querySelectorAll('button')].find((x) => x.textContent.trim() === 'QRIS');
      const section = document.querySelector('section[aria-label="Keranjang"]');
      return { found: !!b, disabled: b ? b.disabled : null, cart: section ? section.innerText.replace(/\s+/g, ' ').slice(0, 160) : null };
    })()`);
    if (!state.found || state.disabled) throw new Error('QRIS button unavailable: ' + JSON.stringify(state));
    await evaluate(`[...document.querySelectorAll('section[aria-label="Keranjang"] button')].find((x) => x.textContent.trim() === 'QRIS').click()`);
    await waitUntil(`!!document.querySelector('[role="dialog"]')`, 'QRIS dialog');
    // A non-cash sale charges exactly the total; the dialog states the amount to collect.
    const shown = await evaluate(`document.querySelector('[role="dialog"]').innerText`);
    if (!shown.includes('52.500')) throw new Error('QRIS must charge the exact total, dialog says: ' + shown.replace(/\s+/g, ' ').slice(0, 200));
    await clickText('Konfirmasi QRIS', { exact: true });
    await waitSales(3);
    const sale = sales[2];
    if (sale.payment_method !== 'qris') throw new Error('method ' + sale.payment_method);
    if (sale.account_id !== 'bank-1') throw new Error('QRIS should go to the bank account, got ' + sale.account_id);
    if (sale.paid_amount !== 52500) throw new Error('paid ' + sale.paid_amount);
    await sleep(400);
    if ((await cartCount()) !== 0) throw new Error('cart not emptied after QRIS; cart=' + (await cartCount()));
  });

  await scenario('a shop with only a cash account: QRIS is refused with the reason, cash still works', async () => {
    await openFinance({ cashOnly: true });
    const n = sales.length;
    await clickText('Kertas HVS A4', { exact: false });
    if ((await cartCount()) !== 1) throw new Error('tile tap did not add the product');

    await evaluate(`[...document.querySelectorAll('section[aria-label="Keranjang"] button')].find((x) => x.textContent.trim() === 'QRIS').click()`);
    await sleep(700);
    if (await evaluate(`!!document.querySelector('[role="dialog"]')`)) throw new Error('QRIS dialog opened although there is no account for it');
    const shown = await visibleText();
    if (!shown.includes('Belum ada akun QRIS atau bank')) throw new Error('the cashier is not told why; body=' + shown.replace(/\s+/g, ' ').slice(0, 200));
    if (sales.length !== n) throw new Error('a QRIS sale was sent without an account for it');

    // Cash is unaffected.
    await evaluate(`[...document.querySelectorAll('section[aria-label="Keranjang"] button')].find((x) => x.textContent.trim() === 'Tunai').click()`);
    await waitUntil(`document.body.innerText.includes('Uang pas')`, 'cash dialog');
    await clickText('Uang pas');
    await clickText('Terima', { exact: false });
    await waitSales(n + 1);
    const sale = sales[n];
    if (sale.payment_method !== 'cash' || sale.account_id !== 'cash-1') throw new Error('cash sale went wrong: ' + JSON.stringify({ m: sale.payment_method, a: sale.account_id }));
    // The refusal of the earlier attempt must not hang over the receipt of the sale that worked.
    await sleep(400);
    const after = await visibleText();
    if (after.includes('Belum ada akun QRIS atau bank')) throw new Error('the old refusal is still shown above the receipt');
  });

  await scenario('scanning a product that has no price yet says so, and adds nothing', async () => {
    await openFinance();
    // A sold-out tile cannot be tapped at all.
    const soldOut = await evaluate(`(() => { const b = [...document.querySelectorAll('button')].find((x) => x.textContent.includes('Stok Habis')); return b ? b.disabled : null; })()`);
    if (soldOut !== true) throw new Error('a sold-out product should not be tappable, disabled=' + soldOut);

    await clickText('Scan barcode', { exact: true });
    await waitUntil(`!!document.querySelector('input[placeholder="Ketik / scan barcode atau SKU..."]')`, 'scan field');
    await typeInto('input[placeholder="Ketik / scan barcode atau SKU..."]', '8991002');
    await evaluate(`document.querySelector('input[placeholder="Ketik / scan barcode atau SKU..."]').form.requestSubmit()`);
    await sleep(700);
    const shown = await visibleText();
    // The reason is the missing price, not the stock.
    if (!shown.includes('Harga jual Tanpa Harga belum diatur')) throw new Error('wrong or missing reason: ' + shown.replace(/\s+/g, ' ').slice(0, 260));
    if ((await cartCount()) !== 0) throw new Error('an unpriced product was added to the cart');
    if (sales.length !== 0) throw new Error('a sale was sent');
  });

  const layoutMatrix = [
    { name: 'desktop-1280-light', width: 1280, height: 860, theme: 'light' },
    { name: 'laptop-1024-dark', width: 1024, height: 768, theme: 'dark' },
    { name: 'tablet-768-light', width: 768, height: 1024, theme: 'light' },
    { name: 'mobile-390-light', width: 390, height: 844, theme: 'light' },
    { name: 'mobile-360-dark', width: 360, height: 640, theme: 'dark' },
  ];

  state.productCount = 6;
  for (const vp of layoutMatrix) {
    await scenario(`layout ${vp.name}: desktop-normal / mobile-compact POS without overlap or clipping`, async () => {
      await openFinance({ width: vp.width, height: vp.height, theme: vp.theme });
      // Add twice so the tile shows a cart count badge alongside stock bar and price.
      await clickText('Kertas HVS A4', { exact: false });
      await clickText('Kertas HVS A4', { exact: false });

      if (vp.width >= 1024) {
        await inCart('Kertas HVS A4');
      } else {
        await waitUntil(
          `(() => {
            const bar = document.querySelector('button[data-pos-mobile-cart-bar]');
            return !!bar && bar.innerText.includes('2 item di keranjang');
          })()`,
          'compact mobile cart bar',
        );
      }

      const preCheck = await evaluate(`(() => {
        const problems = [];
        const isDesktop = ${vp.width} >= 1024;
        const isPhone = ${vp.width} < 640;
        const intersects = (a, b) => !(a.right <= b.left + 0.5 || a.left >= b.right - 0.5 || a.bottom <= b.top + 0.5 || a.top >= b.bottom - 0.5);

        if (document.documentElement.scrollWidth > window.innerWidth + 1) {
          problems.push('page horizontal overflow: ' + document.documentElement.scrollWidth + ' > ' + window.innerWidth);
        }
        const isDark = document.documentElement.classList.contains('dark');
        if (isDark !== ${JSON.stringify(vp.theme === 'dark')}) {
          problems.push('unexpected dark mode state: ' + isDark);
        }
        if (document.body.innerText.includes('Penjualan mengurangi stok dan masuk ke akun kas.')) {
          problems.push('duplicated POS subtitle still present');
        }

        const grid = document.querySelector('section[aria-label="Produk"] div.grid.content-start');
        const gridRect = grid ? grid.getBoundingClientRect() : null;
        const tiles = grid ? [...grid.querySelectorAll(':scope > button')] : [];
        if (tiles.length === 0) problems.push('no product tiles found');

        for (const tile of tiles) {
          const allSpans = [...tile.querySelectorAll('span')];
          const nameEl = tile.querySelector('[data-pos-tile-name]') || allSpans[0];
          const stockEl = tile.querySelector('[data-pos-tile-stock]') || allSpans.find((s) => {
            const t = (s.textContent || '').trim();
            return t === 'Habis' || t.startsWith('Stok ');
          });
          const qtyEl = tile.querySelector('[data-pos-tile-qty]') || allSpans.find((s) => {
            const t = (s.textContent || '').trim();
            return /^\\d+$/.test(t) && s !== nameEl && s !== stockEl;
          });
          const isService = tile.getAttribute('data-pos-item-type') === 'service';
          if (!isService && !tile.querySelector('[data-pos-stock-bar]')) {
            problems.push('tile stock indicator bar missing: ' + (nameEl ? nameEl.textContent.trim() : 'tile'));
          }
          if (nameEl && stockEl) {
            const nr = nameEl.getBoundingClientRect();
            const sr = stockEl.getBoundingClientRect();
            if (intersects(nr, sr)) problems.push('tile name overlaps stock: ' + nameEl.textContent.trim());
            if (qtyEl) {
              const qr = qtyEl.getBoundingClientRect();
              if (intersects(qr, sr)) problems.push('tile qty badge overlaps stock: ' + nameEl.textContent.trim());
              if (intersects(qr, nr)) problems.push('tile qty badge overlaps name: ' + nameEl.textContent.trim());
              if (gridRect && (qr.top < gridRect.top - 1 || qr.right > gridRect.right + 1)) {
                problems.push('tile qty badge clipped by scroll box: ' + nameEl.textContent.trim());
              }
            }
          }
        }

        const prodSection = document.querySelector('section[aria-label="Produk"]');
        const cart = document.querySelector('section[aria-label="Keranjang"]');
        const bar = document.querySelector('button[data-pos-mobile-cart-bar]');
        const scanBtn = [...document.querySelectorAll('button')].find((b) => (b.getAttribute('aria-label') || b.textContent || '').trim().includes('Scan barcode'));
        const manualBtn = [...document.querySelectorAll('button')].find((b) => (b.getAttribute('aria-label') || b.textContent || '').trim().includes('Item manual'));
        const searchInput = document.querySelector('input[aria-label="Cari produk atau scan barcode"]');

        if (isDesktop) {
          if (bar && bar.offsetParent !== null) problems.push('mobile cart bar visible on desktop');
          if (!cart || !prodSection) {
            problems.push('missing product or cart section on desktop');
          } else {
            const pr = prodSection.getBoundingClientRect();
            const cr = cart.getBoundingClientRect();
            if (cr.width <= 0 || cr.left < pr.right - 2) {
              problems.push('cart not positioned beside products on desktop');
            }
          }
          if (!scanBtn || scanBtn.getBoundingClientRect().width < 90 || !manualBtn || manualBtn.getBoundingClientRect().width < 90) {
            problems.push('desktop action buttons must keep full text labels');
          }
        } else {
          if (!bar || bar.offsetParent === null) {
            problems.push('compact mobile cart bar missing on < 1024px');
          } else {
            const br = bar.getBoundingClientRect();
            if (!bar.innerText.includes('105.000')) problems.push('mobile cart bar missing formatted total');
            const nav = document.querySelector('nav[aria-label="Navigasi cepat mobile"]');
            if (nav && getComputedStyle(nav).display !== 'none') {
              const nr = nav.getBoundingClientRect();
              if (br.bottom > nr.top - 1) {
                problems.push('mobile cart bar overlaps bottom nav: bar.bottom=' + Math.round(br.bottom) + ' nav.top=' + Math.round(nr.top));
              }
            }
            if (${vp.height} <= 660 && tiles.length >= 2) {
              const row1Visible = tiles.slice(0, 2).every((t) => t.getBoundingClientRect().bottom <= br.top + 4);
              if (!row1Visible) problems.push('first product tile row covered by compact mobile bar on 360x640');
            }
          }
          if (isPhone && searchInput && scanBtn && manualBtn) {
            const ir = searchInput.getBoundingClientRect();
            const sr = scanBtn.getBoundingClientRect();
            const mr = manualBtn.getBoundingClientRect();
            if (Math.abs(sr.top - ir.top) >= 8 || Math.abs(mr.top - ir.top) >= 8) {
              problems.push('phone search and action buttons not on the same compact row');
            }
            if (sr.height < 44 || sr.width < 44 || mr.height < 44 || mr.width < 44) {
              problems.push('phone compact action button below 44px tap target');
            }
          }
          if (cart && getComputedStyle(cart).display !== 'none') {
            problems.push('cart sheet should start collapsed on mobile/tablet');
          }
        }
        return problems;
      })()`);
      if (preCheck.length > 0) {
        throw new Error(preCheck.join('; '));
      }

      if (vp.width < 1024) {
        await evaluate(`document.querySelector('button[data-pos-mobile-cart-bar]').click()`);
        await inCart('Kertas HVS A4');
      }

      const cartCheck = await evaluate(`(() => {
        const problems = [];
        const intersects = (a, b) => !(a.right <= b.left + 0.5 || a.left >= b.right - 0.5 || a.bottom <= b.top + 0.5 || a.top >= b.bottom - 0.5);
        const cart = document.querySelector('section[aria-label="Keranjang"]');
        if (!cart || getComputedStyle(cart).display === 'none') {
          return ['cart panel not visible'];
        }
        const cr = cart.getBoundingClientRect();
        if (cart.scrollWidth > cart.clientWidth + 1) {
          problems.push('cart horizontal overflow: ' + cart.scrollWidth + ' > ' + cart.clientWidth);
        }
        if (${vp.width} < 1024 && cr.bottom > window.innerHeight + 1) {
          problems.push('mobile cart sheet exceeds viewport bottom: ' + Math.round(cr.bottom));
        }
        const rows = [...cart.querySelectorAll('ul > li')];
        if (rows.length === 0) problems.push('cart row missing');
        for (const row of rows) {
          if (row.scrollWidth > row.clientWidth + 1) {
            problems.push('cart row horizontal overflow: ' + row.scrollWidth + ' > ' + row.clientWidth);
          }
          const nameEl = row.querySelector('[data-pos-cart-name]') || row.querySelector('p');
          const unitEl = row.querySelector('[data-pos-cart-unit]') || row.querySelectorAll('p')[1];
          const minusBtn = row.querySelector('button[aria-label^="Kurangi "]');
          const trashBtn = row.querySelector('button[aria-label^="Hapus "]');
          if (nameEl && nameEl.getBoundingClientRect().width < 120) {
            problems.push('cart name too narrow: ' + Math.round(nameEl.getBoundingClientRect().width) + 'px');
          }
          if (unitEl && minusBtn && intersects(unitEl.getBoundingClientRect(), minusBtn.getBoundingClientRect())) {
            problems.push('cart unit price overlaps minus button');
          }
          if (trashBtn && trashBtn.getBoundingClientRect().right > cr.right + 1) {
            problems.push('cart trash button overflows card border');
          }
        }
        const payBtns = [...cart.querySelectorAll('button')].filter((b) => ['Tunai', 'QRIS', 'Transfer', 'E-Wallet'].includes(b.textContent.trim()));
        if (payBtns.length !== 4) problems.push('missing payment buttons inside cart');
        for (const pb of payBtns) {
          if (pb.getBoundingClientRect().bottom > cr.bottom + 1) {
            problems.push('payment button clipped outside cart card: ' + pb.textContent.trim());
          }
          if (${vp.width} >= 1024 && pb.getBoundingClientRect().bottom > window.innerHeight + 1) {
            problems.push('payment button below fold at y=0: ' + pb.textContent.trim());
          }
        }
        return problems;
      })()`);
      if (cartCheck.length > 0) {
        throw new Error(cartCheck.join('; '));
      }

      await evaluate(`[...document.querySelectorAll('section[aria-label="Keranjang"] button')].find((b) => b.textContent.trim() === 'Tunai').click()`);
      await waitUntil(`!!document.querySelector('[role="dialog"]') && document.body.innerText.includes('Uang pas')`, 'cash dialog');

      const dlgCheck = await evaluate(`(() => {
        const problems = [];
        const dlg = document.querySelector('[role="dialog"]');
        const card = dlg?.firstElementChild;
        if (!card) return ['dialog card missing'];
        const cardRect = card.getBoundingClientRect();
        const scrollBody = [...card.children].find((el) => getComputedStyle(el).overflowY === 'auto') || card.children[1];
        const scrollRect = scrollBody ? scrollBody.getBoundingClientRect() : cardRect;

        const changeEl = [...card.querySelectorAll('span, p')].find((el) => (el.textContent || '').trim() === 'Kembalian');
        if (!changeEl) {
          problems.push('Kembalian label missing');
        } else {
          const chRect = changeEl.getBoundingClientRect();
          const inScroll = scrollBody && scrollBody.contains(changeEl);
          const maxBottom = inScroll ? scrollRect.bottom + 1 : cardRect.bottom + 1;
          if (chRect.top < cardRect.top - 1 || chRect.bottom > maxBottom) {
            problems.push('Kembalian hidden below fold without scrolling');
          }
        }

        const key1 = [...card.querySelectorAll('button')].find((b) => b.textContent.trim() === '1');
        const key9 = [...card.querySelectorAll('button')].find((b) => b.textContent.trim() === '9');
        const key0 = card.querySelector('button[aria-label="0"]');
        const backBtn = card.querySelector('button[aria-label="Hapus satu angka"]');
        if (!key1 || !key9 || !key0 || !backBtn) {
          problems.push('keypad buttons missing');
        } else {
          if (key1.getBoundingClientRect().bottom > scrollRect.bottom + 1) {
            problems.push('keypad row 1 clipped at bottom of dialog scroll area');
          }
          if (key9.getBoundingClientRect().bottom > scrollRect.bottom + 1) {
            problems.push('keypad row 3 clipped at bottom of dialog scroll area');
          }
          if (${vp.height} >= 760) {
            if (key0.getBoundingClientRect().bottom > scrollRect.bottom + 1 || backBtn.getBoundingClientRect().bottom > scrollRect.bottom + 1) {
              problems.push('keypad bottom row clipped on desktop/tablet dialog');
            }
          }
        }
        return problems;
      })()`);
      if (dlgCheck.length > 0) {
        throw new Error(dlgCheck.join('; '));
      }

      await clickText('Tutup');
      if (vp.width < 1024) {
        await clickText('Tutup keranjang', { exact: true });
        await waitUntil(
          `(() => {
            const cart = document.querySelector('section[aria-label="Keranjang"]');
            return !cart || getComputedStyle(cart).display === 'none';
          })()`,
          'cart sheet closed',
        );
      }
    });
  }
  state.productCount = 0;

  // Restore desktop viewport for feature checks & any optional --measure benchmark after the layout matrix.
  await send(
    'Emulation.setDeviceMetricsOverride',
    { width: 1280, height: 860, deviceScaleFactor: 1, mobile: false },
    sid,
  );

  await scenario('large catalog tile cap (3B): shows 60 tiles, expands via Tampilkan lainnya, search narrows and resets cap', async () => {
    state.productCount = 500;
    try {
      await openFinance();
      const tileCount = () => evaluate(`document.querySelectorAll('section[aria-label="Produk"] div.grid.content-start > button').length`);
      const initial = await tileCount();
      if (initial !== 60) throw new Error(`expected 60 initial tiles, got ${initial}`);
      const moreText = await evaluate(`(document.querySelector('[data-pos-load-more]')?.innerText || '').trim()`);
      if (!moreText.includes('Tampilkan lainnya') || !moreText.includes('443 tersisa')) {
        throw new Error(`unexpected load-more button text: "${moreText}"`);
      }
      await evaluate(`document.querySelector('[data-pos-load-more]').click()`);
      await waitUntil(`document.querySelectorAll('section[aria-label="Produk"] div.grid.content-start > button').length === 120`, 'expanded to 120 tiles');

      await typeInto('input[aria-label="Cari produk atau scan barcode"]', 'GEN-00042');
      await waitUntil(`document.querySelectorAll('section[aria-label="Produk"] div.grid.content-start > button').length === 1`, 'narrowed to 1 tile');
      if (await evaluate(`!!document.querySelector('[data-pos-load-more]')`)) {
        throw new Error('load-more button must hide when fewer than cap results match');
      }

      await typeInto('input[aria-label="Cari produk atau scan barcode"]', '');
      await waitUntil(`document.querySelectorAll('section[aria-label="Produk"] div.grid.content-start > button').length === 60`, 'reset back to 60 tiles on clear');
    } finally {
      state.productCount = 0;
    }
  });

  await scenario('owner CRUD & service custom price: create Jasa Service HP, edit fixed base, sell with battery add-on, delete', async () => {
    await openFinance({ role: 'owner' });
    await clickText('Kelola Katalog', { exact: false });
    await waitUntil(`!!document.querySelector('[data-pos-catalog-modal]')`, 'owner catalog slide-over');
    await clickText('Tambah Produk / Jasa', { exact: false });
    await clickText('Jasa / Layanan', { exact: false });
    await typeInto('#pos-manage-name', 'Jasa Service HP');
    await typeInto('#pos-manage-sell-price', '75000');
    const customChecked = await evaluate(`Boolean(document.querySelector('#pos-manage-custom-price')?.checked)`);
    if (!customChecked) throw new Error('service item should default allow_custom_price to true');
    await clickText('Simpan Item', { exact: false });
    await waitUntil(`(document.querySelector('[data-pos-catalog-modal]')?.innerText || '').includes('Jasa Service HP')`, 'created service listed');

    await evaluate(`(() => {
      const btn = [...document.querySelectorAll('[data-pos-catalog-modal] button[data-pos-edit-item]')].find((b) => b.getAttribute('aria-label')?.includes('Jasa Service HP'));
      if (btn) btn.click();
    })()`);
    await waitUntil(`!!document.querySelector('#pos-manage-sell-price')`, 'edit form');
    await typeInto('#pos-manage-sell-price', '80000');
    await clickText('Simpan Perubahan', { exact: false });
    await waitUntil(`(document.querySelector('[data-pos-catalog-modal]')?.innerText || '').includes('80.000')`, 'updated price visible');

    await evaluate(`document.querySelector('[data-pos-catalog-modal] button[aria-label="Tutup panel"]')?.click()`);
    await waitUntil(`!document.querySelector('[data-pos-catalog-modal]')`, 'catalog modal closed');

    await waitUntil(`(() => {
      const t = [...document.querySelectorAll('section[aria-label="Produk"] div.grid.content-start > button')].find((b) => b.innerText.includes('Jasa Service HP'));
      return !!t && !t.disabled && t.innerText.includes('80.000');
    })()`, 'service tile enabled with updated price');

    await clickText('Jasa Service HP', { exact: false });
    await waitUntil(`!!document.querySelector('[data-pos-custom-price-dialog]')`, 'custom price dialog');
    await typeInto('#pos-addon-amount', '150000');
    await typeInto('#pos-addon-note', 'Baterai ori');
    const dlgText = await evaluate(`document.querySelector('[data-pos-custom-price-dialog]').innerText`);
    if (!dlgText.includes('230.000')) throw new Error('live custom total missing 230.000: ' + dlgText);
    await clickText('Tambah ke Keranjang', { exact: true });
    await inCart('Jasa Service HP (+ Baterai ori)');

    await evaluate(`[...document.querySelectorAll('section[aria-label="Keranjang"] button')].find((x) => x.textContent.trim() === 'Tunai').click()`);
    await waitUntil(`document.body.innerText.includes('Uang pas')`, 'cash dialog');
    await clickText('Uang pas');
    await clickText('Terima', { exact: false });
    await waitSales(1);
    const sale = sales[0];
    if (sale.paid_amount !== 230000 || sale.items?.[0]?.unit_price !== 230000 || sale.items?.[0]?.item_name !== 'Jasa Service HP (+ Baterai ori)') {
      throw new Error('service custom price sale mismatch: ' + JSON.stringify(sale));
    }

    await sleep(400);
    await clickText('Kelola Katalog', { exact: false });
    await waitUntil(`!!document.querySelector('[data-pos-catalog-modal]')`, 'owner catalog slide-over reopen');
    await evaluate(`(() => {
      const btn = [...document.querySelectorAll('[data-pos-catalog-modal] button[data-pos-delete-item]')].find((b) => b.getAttribute('aria-label')?.includes('Jasa Service HP'));
      if (btn) btn.click();
    })()`);
    await waitUntil(`(document.querySelector('[data-pos-catalog-modal]')?.innerText || '').includes('Konfirmasi Hapus')`, 'delete confirmation');
    await clickText('Konfirmasi Hapus', { exact: true });
    await waitUntil(`!(document.querySelector('[data-pos-catalog-modal]')?.innerText || '').includes('Jasa Service HP')`, 'service removed after delete');
    await evaluate(`document.querySelector('[data-pos-catalog-modal] button[aria-label="Tutup panel"]')?.click()`);
  });

  await scenario('non-owner cannot see Kelola Katalog, but can sell service with patokan + custom add-on', async () => {
    await openFinance({
      role: 'finance',
      extras: [
        {
          id: 'svc-1',
          sku: 'SVC-001',
          barcode: null,
          name: 'Jasa Service Laptop',
          unit: 'jasa',
          cost_price: '0',
          sell_price: '120000',
          min_stock: 0,
          image_object_key: null,
          is_active: true,
          item_type: 'service',
          allow_custom_price: true,
          stocks_by_warehouse: {},
          total_stock: 0,
        },
      ],
    });
    const hasManageBtn = await evaluate(`[...document.querySelectorAll('button')].some((b) => (b.getAttribute('aria-label') || b.textContent || '').includes('Kelola Katalog'))`);
    if (hasManageBtn) throw new Error('Kelola Katalog button must not render for non-owner role');

    await clickText('Jasa Service Laptop', { exact: false });
    await waitUntil(`!!document.querySelector('[data-pos-custom-price-dialog]')`, 'service custom price dialog for cashier');
    await typeInto('#pos-addon-amount', '300000');
    await typeInto('#pos-addon-note', 'Ganti SSD');
    await clickText('Tambah ke Keranjang', { exact: true });
    await inCart('Jasa Service Laptop (+ Ganti SSD)');

    await evaluate(`[...document.querySelectorAll('section[aria-label="Keranjang"] button')].find((x) => x.textContent.trim() === 'Tunai').click()`);
    await waitUntil(`document.body.innerText.includes('Uang pas')`, 'cash dialog');
    await clickText('Uang pas');
    await clickText('Terima', { exact: false });
    await waitSales(1);
    const sale = sales[0];
    if (sale.paid_amount !== 420000 || sale.items?.[0]?.unit_price !== 420000 || sale.items?.[0]?.item_name !== 'Jasa Service Laptop (+ Ganti SSD)') {
      throw new Error('non-owner service sale mismatch: ' + JSON.stringify(sale));
    }
  });

  // Sizes of catalog to time the search on, when asked:
  //   node scripts/pos-browser-check/run.mjs --measure 500,2000,5000
  const measureFlag = process.argv.find((a) => a.startsWith('--measure'));
  if (measureFlag) {
    const raw = measureFlag.slice('--measure'.length).replace(/^=/, '') ||
      process.argv[process.argv.indexOf(measureFlag) + 1];
    for (const count of raw.split(',').map(Number).filter(Boolean)) {
      await scenario(`catalog of ${count} products`, async () => {
        state.productCount = count;
        await openFinance();
        const measured = await evaluate(`(async () => {
          const input = document.querySelector('input[aria-label="Cari produk atau scan barcode"]');
          const tiles = () => document.querySelectorAll('section[aria-label="Produk"] div.grid.content-start > button').length;
          // From the keystroke to the frame that shows the result for it.
          const type = async (value) => {
            const before = performance.now();
            input.value = value;
            input.dispatchEvent(new Event('input', { bubbles: true }));
            await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
            return { ms: Math.round(performance.now() - before), tiles: tiles() };
          };
          return {
            tiles: tiles(),
            nodes: document.querySelectorAll('*').length,
            narrow: await type('GEN-00042'),
            widen: await type('Uji'),
            clear: await type(''),
          };
        })()`);
        console.log(
          `MEASURE ${count} products: ${measured.tiles} tiles, ${measured.nodes} nodes; ` +
            `typing "GEN-00042" -> ${measured.narrow.ms} ms (${measured.narrow.tiles} tiles), ` +
            `"Uji" -> ${measured.widen.ms} ms (${measured.widen.tiles} tiles), ` +
            `clearing -> ${measured.clear.ms} ms (${measured.clear.tiles} tiles)`,
        );
        const expectedCap = Math.min(60, count + 3);
        const expectedWiden = Math.min(60, count);
        if (measured.tiles !== expectedCap) throw new Error(`expected ${expectedCap} capped tiles, got ${measured.tiles}`);
        if (measured.narrow.tiles !== 1) throw new Error(`a narrow search must leave one tile, got ${measured.narrow.tiles}`);
        if (measured.widen.tiles !== expectedWiden) throw new Error(`"Uji" must cap at ${expectedWiden} tiles, got ${measured.widen.tiles}`);
        if (measured.clear.tiles !== expectedCap) throw new Error(`clearing search must reset to ${expectedCap} tiles, got ${measured.clear.tiles}`);
      });
      state.productCount = 0;
    }
  }

  const failed = results.filter((r) => !r.ok).length;
  console.log(`\n${results.length - failed}/${results.length} scenarios passed`);
  console.log(`supabase requests blocked: ${blocked.length}, console exceptions: ${consoleErrors.length}`);
  if (consoleErrors.length) console.log(consoleErrors.slice(0, 5).join('\n').slice(0, 1500));
  process.exitCode = failed ? 1 : 0;
} finally {
  try {
    ws?.close();
  } catch {}
  killTree(chrome);
  killTree(vite);
  server.close();
  await sleep(400);
  try {
    rmSync(profileDir, { recursive: true, force: true });
  } catch {}
}
