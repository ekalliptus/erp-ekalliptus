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
import { startMockApi, resetCatalogExtras, sales, state, workOrders, qrisPayments } from './mock-api.mjs';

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
  return new Promise((resolve, reject) => {
    // A page stuck in a loop never answers: fail the step instead of hanging the whole run.
    const timer = setTimeout(() => {
      pending.delete(id);
      reject(new Error(`Chrome did not answer ${method} within 30s`));
    }, 30000);
    pending.set(id, {
      resolve: (value) => {
        clearTimeout(timer);
        resolve(value);
      },
      reject: (err) => {
        clearTimeout(timer);
        reject(err);
      },
    });
  });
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

/** Saves a PNG of the page to the folder in POS_SHOTS; does nothing when it is not set. */
async function shot(name) {
  const dir = process.env.POS_SHOTS;
  if (!dir) return;
  const { data } = await send('Page.captureScreenshot', { format: 'png' }, pageSession);
  const { mkdirSync, writeFileSync } = await import('node:fs');
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, `${name}.png`), Buffer.from(data, 'base64'));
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
    // What the page shows, so a failure can be read without rerunning anything.
    try {
      const dialog = await evaluate(`(document.querySelector('[role="dialog"]')?.innerText || '').replace(/\\s+/g, ' ').slice(0, 360)`);
      const url = await evaluate('location.pathname');
      const checked = await evaluate(`[...document.querySelectorAll('[role="dialog"] input:checked')].map((i) => i.value).join(',')`);
      const footer = await evaluate(`(document.querySelector('[data-pos-service-dialog] footer')?.textContent || '').replace(/\\s+/g, ' ').slice(-200)`);
      console.log(`      [diag] ${url} checked={${checked}} footer: ${footer} dialog: ${dialog}`);
    } catch {}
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

  async function openFinance({ cashOnly = false, role = 'owner', extras = [], theme = 'light', width = 1280, height = 860, repair = false, keepOrders = false } = {}) {
    sales.length = 0;
    if (!keepOrders) workOrders.length = 0;
    state.cashOnly = cashOnly;
    state.role = role;
    state.repair = repair;
    state.repairBump = 0;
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

  /** Opens another page of the same signed-in session. */
  async function openPath(path, ready) {
    await send('Page.navigate', { url: `http://127.0.0.1:${VITE_PORT}${path}` }, sid);
    await waitUntil(ready, `page ${path}`, 20000);
    await sleep(200);
  }

  /** Taps an option in the open service dialog, as the cashier would. */
  async function clickOption(id) {
    const ok = await evaluate(`(() => {
      const input = document.querySelector('[data-pos-service-dialog] [data-option="${id}"] input');
      if (!input) return false;
      input.click();
      return true;
    })()`);
    if (!ok) throw new Error('option not in the dialog: ' + id);
    await sleep(200);
  }

  async function payCash() {
    await evaluate(`[...document.querySelectorAll('section[aria-label="Keranjang"] button')].find((x) => x.textContent.trim() === 'Tunai').click()`);
    await waitUntil(`document.body.innerText.includes('Uang pas')`, 'cash dialog');
    await clickText('Uang pas');
    await clickText('Terima', { exact: false });
  }

  async function waitOrders(n, timeoutMs = 12000) {
    const start = Date.now();
    while (Date.now() - start < timeoutMs) {
      if (workOrders.length >= n) return;
      await sleep(120);
    }
    const txt = (await visibleText()).replace(/\s+/g, ' ');
    throw new Error(`no work order request #${n}; body=` + txt.slice(0, 320));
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
    // The customer scans a QR that already carries the total, so nobody types the amount.
    await waitUntil(`!!document.querySelector('[role="dialog"] canvas')`, 'dynamic QRIS drawn');
    const qr = await evaluate(`(() => {
      const box = document.querySelector('[role="dialog"] [data-qris]');
      const canvas = box && box.querySelector('canvas');
      const r = canvas ? canvas.getBoundingClientRect() : null;
      return { payload: box ? box.dataset.qris : null, width: r ? r.width : 0, merchant: box ? box.innerText : '' };
    })()`);
    if (!qr.payload || !qr.payload.includes('540552500')) throw new Error('QR must carry the exact total in tag 54, got ' + qr.payload);
    if (qr.width < 200) throw new Error('QR too small to scan from a counter: ' + qr.width + 'px');
    if (!requests.some((r) => r === 'POST /api/finance/pos/qris-payments')) throw new Error('dialog did not open a QRIS payment');
    const asked = await evaluate(`document.querySelector('[role="dialog"]').innerText`);
    if (asked.includes('kode unik') || !asked.includes('52.500')) throw new Error('the exact payment is not shown: ' + asked.replace(/\s+/g, ' ').slice(0, 300));
    // The phone did not report it here: the cashier saw the money and confirms by hand.
    await clickText('Konfirmasi QRIS', { exact: true });
    await waitSales(3);
    const sale = sales[2];
    if (sale.paid_amount !== 52500) throw new Error('wrong paid amount');
    if (sale.payment_method !== 'qris') throw new Error('method ' + sale.payment_method);
    if (sale.account_id !== 'bank-1') throw new Error('QRIS should go to the bank account, got ' + sale.account_id);
    if (sale.qris_payment_id !== qrisPayments.at(-1).id) throw new Error('sale not tied to its QRIS payment: ' + sale.qris_payment_id);
    await sleep(400);
    if ((await cartCount()) !== 0) throw new Error('cart not emptied after QRIS; cart=' + (await cartCount()));
  });

  await scenario('QRIS paid on the phone: the sale is booked without anyone pressing a button', async () => {
    state.qrisAutoPay = true;
    try {
      await openFinance();
      await clickText('Kertas HVS A4', { exact: false });
      const n = sales.length;
      await evaluate(`[...document.querySelectorAll('section[aria-label="Keranjang"] button')].find((x) => x.textContent.trim() === 'QRIS').click()`);
      await waitUntil(`document.querySelector('[role="dialog"]')?.innerText.includes('Menunggu pembayaran')`, 'waiting for the money');
      await waitSales(n + 1);
      const sale = sales[n];
      if (sale.qris_payment_id !== qrisPayments.at(-1).id) throw new Error('auto sale not tied to its payment: ' + JSON.stringify(sale));
      await sleep(500);
      if (sales.length !== n + 1) throw new Error('the paid payment was booked more than once: ' + (sales.length - n));
      if ((await cartCount()) !== 0) throw new Error('cart not emptied after the payment came in');
    } finally {
      state.qrisAutoPay = false;
    }
  });

  await scenario('QRIS: repeated amounts require a manual check', async () => {
    state.manualOnly = true;
    try {
      await openFinance();
      await clickText('Kertas HVS A4', { exact: false });
      await clickText('QRIS', { exact: true });
      await waitUntil(`document.querySelector('[role="dialog"]')?.innerText.includes('Periksa mutasi')`, 'manual check required');
      if (sales.length) throw new Error('ambiguous payment booked automatically');
      await clickText('Konfirmasi QRIS', { exact: true });
      await waitSales(1);
      if (sales[0].paid_amount !== 52500 || !sales[0].qris_payment_id) throw new Error('wrong manual payment');
    } finally { state.manualOnly = false; }
  });

  await scenario('QRIS on a phone and a desktop: the whole QR and the confirm button fit the screen', async () => {
    for (const [theme, width, height] of [['light', 360, 640], ['dark', 360, 640], ['dark', 1280, 860]]) {
      await openFinance({ theme, width, height });
      await clickText('Kertas HVS A4', { exact: false });
      if (width < 1024) {
        await waitUntil(`!!document.querySelector('button[data-pos-mobile-cart-bar]')`, 'mobile cart bar');
        await evaluate(`document.querySelector('button[data-pos-mobile-cart-bar]').click()`);
        await sleep(400);
      }
      await evaluate(`[...document.querySelectorAll('section[aria-label="Keranjang"] button')].find((x) => x.textContent.trim() === 'QRIS').click()`);
      await waitUntil(`!!document.querySelector('[role="dialog"] [data-qris] canvas')`, 'dynamic QRIS drawn on a phone');
      await sleep(300);
      const fit = await evaluate(`(() => {
        const canvas = document.querySelector('[role="dialog"] [data-qris] canvas').getBoundingClientRect();
        const confirm = [...document.querySelectorAll('[role="dialog"] button')].find((b) => b.textContent.trim() === 'Konfirmasi QRIS');
        const c = confirm ? confirm.getBoundingClientRect() : null;
        return { qr: [canvas.left, canvas.right, canvas.width], confirm: c ? [c.top, c.bottom] : null, vw: innerWidth, vh: innerHeight };
      })()`);
      if (fit.qr[0] < 0 || fit.qr[1] > fit.vw || fit.qr[2] < 200) throw new Error(theme + ': QR cut off or too small: ' + JSON.stringify(fit));
      if (!fit.confirm || fit.confirm[1] > fit.vh) throw new Error(theme + ': confirm button off screen: ' + JSON.stringify(fit));
      await shot(`qris-${width}-${theme}`);
      // Walking away from the payment gives its amount back.
      const open = qrisPayments.at(-1);
      await evaluate(`document.querySelector('[role="dialog"] button[aria-label="Tutup"]').click()`);
      await waitUntil(`!document.querySelector('[role="dialog"]')`, 'dialog closed');
      await sleep(300);
      if (open.status !== 'cancelled') throw new Error(theme + ': closing the dialog left the payment ' + open.status);
    }
  });

  await scenario('QRIS not set up yet: the dialog says so and the cashier can still confirm by hand', async () => {
    state.qrisMissing = true;
    try {
      await openFinance();
      await clickText('Kertas HVS A4', { exact: false });
      await evaluate(`[...document.querySelectorAll('section[aria-label="Keranjang"] button')].find((x) => x.textContent.trim() === 'QRIS').click()`);
      await waitUntil(`document.querySelector('[role="dialog"]')?.innerText.includes('QRIS toko belum diatur')`, 'missing QRIS notice');
      if (await evaluate(`!!document.querySelector('[role="dialog"] canvas')`)) throw new Error('a QR was drawn without a shop QRIS');
      const n = sales.length;
      await clickText('Konfirmasi QRIS', { exact: true });
      await waitSales(n + 1);
    } finally {
      state.qrisMissing = false;
    }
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

  // ---- Repair jobs: a base service plus the options picked for it, charged through a work order ----
  const inServiceDialog = () => waitUntil(`!!document.querySelector('[data-pos-service-dialog]')`, 'options dialog');
  const addLabel = () => evaluate(`document.querySelector('[data-pos-service-dialog] [data-action="add"]').textContent.trim()`);
  const fillIntake = async () => {
    await waitUntil(`!!document.querySelector('[data-pos-intake-dialog]')`, 'intake dialog');
    await typeInto('#pos-intake-name', 'Budi Santoso');
    await typeInto('#pos-intake-device', 'Asus VivoBook X441');
    await typeInto('#pos-intake-complaint', 'Beberapa tombol keyboard mati');
    await evaluate(`document.querySelector('[data-pos-intake-dialog] [data-action="intake-submit"]').click()`);
  };

  await scenario('repair job: the dialog prices live, the cart names the options, checkout goes through a work order', async () => {
    await openFinance({ repair: true });
    await clickText('Ganti Keyboard', { exact: false });
    await inServiceDialog();
    if (!(await addLabel()).includes('100.000')) throw new Error('the dialog must open on the base price: ' + (await addLabel()));
    await clickOption('keyboard_mount.screwed');
    await clickOption('device_tier.macbook');
    await waitUntil(`document.querySelector('[data-pos-service-dialog] [data-action="add"]').textContent.includes('250.000')`, 'live price 250.000');
    // 100.000 base + 100.000 for the screwed-in keyboard + 50% of the base for a MacBook.
    // Rupiah is printed with a no-break space after "Rp"; read it as an ordinary one.
    const shown = (await evaluate(`document.querySelector('[data-pos-service-dialog]').innerText`)).replace(/\u00a0/g, ' ');
    for (const expected of ['Tanam Baut / Bongkar Mainboard', '+Rp 100.000', 'MacBook', '+Rp 50.000', '2 jam 45 menit']) {
      if (!shown.includes(expected)) throw new Error(`dialog must show ${expected}: ` + shown.slice(0, 300));
    }
    await evaluate(`document.querySelector('[data-pos-service-dialog] [data-action="add"]').click()`);
    await waitUntil(`!!document.querySelector('[data-pos-cart-options]')`, 'cart summary');
    const summary = await evaluate(`document.querySelector('[data-pos-cart-options]').textContent`);
    if (!summary.includes('Tanam Baut / Bongkar Mainboard') || !summary.includes('MacBook')) throw new Error('cart must name the options: ' + summary);
    // A product in the same cart is sold with the job.
    await clickText('Kertas HVS A4', { exact: false });
    await evaluate(`[...document.querySelectorAll('section[aria-label="Keranjang"] button')].find((x) => x.textContent.trim() === 'Tunai').click()`);
    await fillIntake();
    await waitUntil(`document.body.innerText.includes('Uang pas')`, 'cash dialog');
    await clickText('Uang pas');
    await clickText('Terima', { exact: false });
    await waitOrders(1);
    const { body, order } = workOrders[0];
    const picked = body.lines[0].option_ids;
    if (body.status !== 'in_progress' || body.customer_name !== 'Budi Santoso' || body.device_label !== 'Asus VivoBook X441') throw new Error('intake not sent: ' + JSON.stringify(body));
    if (!picked.includes('keyboard_mount.screwed') || !picked.includes('device_tier.macbook')) throw new Error('options not sent: ' + JSON.stringify(picked));
    if (body.parts?.length !== 1 || body.parts[0].inventory_item_id !== 'p1' || body.parts[0].qty !== 1) throw new Error('loose product not sent as a part: ' + JSON.stringify(body.parts));
    if (body.checkout?.expected_total !== 302500 || body.checkout.payment_method !== 'cash') throw new Error('checkout mismatch: ' + JSON.stringify(body.checkout));
    if (typeof body.request_id !== 'string' || !body.request_id) throw new Error('submission without a request id');
    if (order.total_amount !== '302500' || order.status !== 'invoiced') throw new Error('order mismatch: ' + JSON.stringify(order));
    await sleep(500);
    if ((await cartCount()) !== 0) throw new Error('cart not emptied; cart=' + (await cartCount()));
    if (sales[0].paid_amount !== 302500) throw new Error('paid ' + sales[0].paid_amount);
  });

  await scenario('repair job: Tunggu Diagnosa takes the unit in and charges nothing', async () => {
    await clickText('Servis Mati Total', { exact: false });
    await inServiceDialog();
    await waitUntil(`!!document.querySelector('[data-pos-service-dialog] [data-action="diagnosis"]')`, 'diagnosis button');
    await evaluate(`document.querySelector('[data-pos-service-dialog] [data-action="diagnosis"]').click()`);
    await waitUntil(`document.body.innerText.includes('Perkiraan biaya')`, 'intake with an estimate');
    await typeInto('#pos-intake-name', 'Siti Rahma');
    await typeInto('#pos-intake-device', 'Lenovo IdeaPad 3');
    await typeInto('#pos-intake-complaint', 'Mati total, tidak mau nyala');
    await evaluate(`document.querySelector('[data-pos-intake-dialog] [data-action="intake-submit"]').click()`);
    await waitOrders(2);
    const { body, order } = workOrders[1];
    if (body.status !== 'pending_diagnosis' || body.checkout) throw new Error('a diagnosis order must not be paid: ' + JSON.stringify(body));
    if (order.status !== 'pending_diagnosis') throw new Error('order status ' + order.status);
    await waitUntil(`!document.querySelector('[data-pos-intake-dialog]')`, 'intake dialog closes');
    await waitUntil(`document.body.innerText.includes('Work order WO-UJI-0002 tersimpan')`, 'saved notice with the estimate');
    if ((await cartCount()) !== 0) throw new Error('a waiting job must not sit in the cart; cart=' + (await cartCount()));
  });

  await scenario('repair job: a total the catalog has outgrown is refused with 409, then priced again from the reloaded catalog', async () => {
    await clickText('Ganti Keyboard', { exact: false });
    await inServiceDialog();
    await evaluate(`document.querySelector('[data-pos-service-dialog] [data-action="add"]').click()`);
    await waitUntil(`!!document.querySelector('[data-pos-service-line]')`, 'cart line');
    state.repairBump = 50000;
    await evaluate(`[...document.querySelectorAll('section[aria-label="Keranjang"] button')].find((x) => x.textContent.trim() === 'Tunai').click()`);
    try {
      await fillIntake();
      await waitUntil(`document.body.innerText.includes('Uang pas')`, 'cash dialog');
    } catch (err) {
      const seen = await evaluate(`JSON.stringify({ subtotal: document.querySelector('[data-pos-cart-subtotal]')?.textContent, intakeTotal: document.querySelector('[data-pos-intake-dialog] footer')?.innerText.replace(/\\s+/g, ' '), alert: document.querySelector('[data-pos-intake-dialog] [role="alert"]')?.textContent, busy: document.querySelector('[data-pos-intake-dialog] [data-action="intake-submit"]')?.disabled })`);
      throw new Error(`${err.message} :: ${seen}`);
    }
    await clickText('Uang pas');
    await clickText('Terima', { exact: false });
    await waitUntil(`document.body.innerText.includes('Harga berubah sejak dihitung')`, 'price changed notice');
    await waitUntil(`(document.querySelector('[data-pos-cart-subtotal]')?.textContent || '').includes('150.000')`, 'cart priced again');
    if (workOrders.length !== 2) throw new Error('a refused total must not create an order');
    // The cashier takes the unit in again and pays what the catalog now gives.
    await evaluate(`[...document.querySelectorAll('section[aria-label="Keranjang"] button')].find((x) => x.textContent.trim() === 'Tunai').click()`);
    await fillIntake();
    await waitUntil(`document.body.innerText.includes('Uang pas')`, 'cash dialog');
    await clickText('Uang pas');
    await clickText('Terima', { exact: false });
    await waitOrders(3);
    if (workOrders[2].body.checkout.expected_total !== 150000) throw new Error('second attempt sent ' + workOrders[2].body.checkout.expected_total);
  });

  await scenario('repair job: a job that comes to nothing is closed without a payment', async () => {
    await openFinance({ repair: true, keepOrders: true });
    await clickText('Ganti Baterai', { exact: false });
    await inServiceDialog();
    await clickOption('battery_access.external');
    await waitUntil(`document.querySelector('[data-pos-service-dialog] [data-action="add"]').textContent.includes('0')`, 'free job');
    await evaluate(`document.querySelector('[data-pos-service-dialog] [data-action="add"]').click()`);
    await waitUntil(`!!document.querySelector('[data-pos-service-line]')`, 'cart line');
    await evaluate(`[...document.querySelectorAll('section[aria-label="Keranjang"] button')].find((x) => x.textContent.trim() === 'Tunai').click()`);
    await fillIntake();
    await waitOrders(4);
    const { body, order } = workOrders[3];
    if (body.checkout) throw new Error('a free job must not carry a payment');
    if (order.total_amount !== '0' || order.status !== 'invoiced') throw new Error('free order mismatch: ' + JSON.stringify(order));
  });

  await scenario('work orders: an order waiting for diagnosis is billed once its options match what was found', async () => {
    state.repairBump = 0;
    await openPath('/work-orders', `document.body.innerText.includes('Servis & Work Order') && document.body.innerText.includes('WO-UJI-0002')`);
    await clickText('WO-UJI-0002', { exact: false });
    const detail = 'section[aria-label="Detail work order"]';
    await waitUntil(`(document.querySelector('${detail}')?.innerText || '').includes('Menunggu diagnosa')`, 'order detail');
    await clickText('Mulai dikerjakan');
    await waitUntil(`(document.querySelector('${detail}')?.innerText || '').includes('Dikerjakan')`, 'order started');
    await clickText('Tagih', { exact: true });
    const billing = 'section[aria-label="Tagih work order"]';
    await waitUntil(`!!document.querySelector('${billing}')`, 'billing panel');
    await evaluate(`[...document.querySelectorAll('${billing} button')].find((x) => (x.getAttribute('aria-label') || '').startsWith('Ubah opsi')).click()`);
    await inServiceDialog();
    await clickOption('board_damage.reball');
    await evaluate(`document.querySelector('[data-pos-service-dialog] [data-action="add"]').click()`);
    await waitUntil(`(document.querySelector('${billing}')?.innerText || '').includes('650.000')`, 'billing total with the reball');
    await evaluate(`document.querySelector('${billing} [data-pay="cash"]').click()`);
    await waitUntil(`document.body.innerText.includes('Uang pas')`, 'cash dialog');
    await clickText('Uang pas');
    await clickText('Terima', { exact: false });
    await waitUntil(`(document.querySelector('${detail}')?.innerText || '').includes('Ditagih')`, 'order marked as billed');
    if (workOrders[1].order.status !== 'invoiced' || workOrders[1].order.total_amount !== '650000') throw new Error('order after billing: ' + JSON.stringify(workOrders[1].order.status) + ' ' + workOrders[1].order.total_amount);
    const last = sales[sales.length - 1];
    if (last.paid_amount !== 650000) throw new Error('paid ' + last.paid_amount);
  });

  await scenario('owner: a changed option price is saved for jobs to come', async () => {
    // An option id holds a dot, so it is read by attribute rather than as a CSS id.
    const priceInput = '[id="option-value-keyboard_mount.screwed"]';
    await clickText('Opsi Jasa', { exact: true });
    await waitUntil(`!!document.querySelector('${priceInput}')`, 'options editor');
    if ((await evaluate(`document.querySelector('${priceInput}').value`)) !== '100000') throw new Error('editor must show the stored price');
    await typeInto(priceInput, '120000');
    await evaluate(`document.querySelector('${priceInput}').closest('form').requestSubmit()`);
    await sleep(1500);
    const after = {
      requests: requests.filter((r) => r.includes('modifier')).slice(-6),
      value: await evaluate(`document.querySelector('${priceInput}').value`),
      alert: await evaluate(`document.querySelector('li [role="alert"]')?.textContent || ''`),
      button: await evaluate(`(() => { const b = document.querySelector('${priceInput}').closest('form').querySelector('button[type="submit"]'); return { disabled: b.disabled, text: b.textContent.trim() }; })()`),
    };
    try {
      await waitUntil(`document.body.innerText.includes('Opsi tersimpan')`, 'saved notice', 6000);
    } catch (err) {
      throw new Error(`${err.message} :: ${JSON.stringify(after)}`);
    }
    await waitUntil(`(document.querySelector('${priceInput}').value) === '120000'`, 'editor shows the new price');
    state.repair = true;
    const price = (await (await fetch(`http://127.0.0.1:${API_PORT}/api/finance/pos/catalog`)).json()).products.find((p) => p.id === 'svc-kb');
    const screwed = price.modifier_groups.find((g) => g.code === 'keyboard_mount').options.find((o) => o.code === 'screwed');
    if (screwed.amount !== '120000') throw new Error('the catalog still says ' + screwed.amount);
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
