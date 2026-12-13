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
import { startMockApi, sales, state } from './mock-api.mjs';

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
  return evaluate(`document.body.innerText`);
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

  async function openFinance({ cashOnly = false } = {}) {
    sales.length = 0;
    state.cashOnly = cashOnly;
    await send('Page.navigate', { url: `http://127.0.0.1:${VITE_PORT}/login` }, sid);
    await sleep(1500);
    const origin = `http://127.0.0.1:${VITE_PORT}`;
    // Supabase keys the session by the hostname's first dotted part, so 127.0.0.1 becomes "127".
    await evaluate(`(() => {
      localStorage.setItem('sb-127-auth-token', JSON.stringify(${JSON.stringify(session)}));
      return location.origin;
    })()`);
    await send('Page.navigate', { url: `${origin}/finance` }, sid);
    try {
      await waitUntil(`document.body.innerText.includes('Kertas HVS A4')`, 'product tile', 20000);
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
        if (measured.tiles !== count + 3) throw new Error(`expected ${count + 3} tiles, got ${measured.tiles}`);
        if (measured.narrow.tiles !== 1) throw new Error(`a narrow search must leave one tile, got ${measured.narrow.tiles}`);
        if (measured.widen.tiles !== count) throw new Error(`"Uji" must match the ${count} made-up products, got ${measured.widen.tiles}`);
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
