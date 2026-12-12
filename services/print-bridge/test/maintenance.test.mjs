import assert from 'node:assert/strict';
import { createHash, X509Certificate } from 'node:crypto';
import fs from 'node:fs';
import { it } from 'node:test';
import { PrintBridgeApiClient } from '../src/api-client.mjs';
import { MAINTENANCE_REPORTS, createMaintenanceClient, fingerprintOf } from '../src/printer/maintenance.mjs';

const FINGERPRINT = 'aa'.repeat(32);

it('importing the bridge for tests does not look for deployment env files', async (t) => {
  const lookups = [];
  const exists = fs.existsSync;
  t.mock.method(fs, 'existsSync', (file) => {
    if (/(?:^|[/\\])\.env(?:\.local)?$/.test(String(file))) {
      lookups.push('deployment env lookup');
      return false; // Never access the real files, including on the RED run.
    }
    return exists(file);
  });
  await import('../src/index.mjs');
  assert.deepEqual(lookups, []);
});

it('posts a maintenance result to its own agent endpoint, not the WA or job ACK', async (t) => {
  const client = new PrintBridgeApiClient({ baseUrl: 'https://erp.invalid', agentToken: 'test-only' });
  const calls = [];
  t.mock.method(globalThis, 'fetch', async (url, init) => {
    calls.push([url, init.method, init.headers.get('X-Print-Agent-Token'), JSON.parse(init.body), init.redirect]);
    return new Response(null, { status: 204 });
  });
  const result = { status: 'needs_scan', message: 'Pindai halaman penyelarasan.' };
  assert.equal(typeof client.submitMaintenanceResult, 'function');
  await client.submitMaintenanceResult('claim-7', result);
  assert.deepEqual(calls, [
    ['https://erp.invalid/api/print-agent/maintenance/claim-7/result', 'POST', 'test-only', result, 'error'],
  ]);
});

/** A fake printer. GETs of the print job answer from `printGet`, the PATCH from `printPatch`. */
function fakePrinter({ reports, printGet, printPatch } = {}) {
  const requests = [];
  const listed = Object.values(MAINTENANCE_REPORTS).map((reportId) => ({ reportId, version: '1.0.0' }));
  const gets = [...(printGet || defaultPrintGets())];
  const patches = [...(printPatch || [[204, '']])];
  const transport = async (path, method, body) => {
    requests.push({ path, method, body: body === null ? null : JSON.stringify(body) });
    if (path === '/cdm/report/v1/reports') {
      return [200, reports === undefined ? { version: '1.0.0', reports: listed } : reports];
    }
    const queue = method === 'PATCH' ? patches : gets;
    const [status, payload] = queue.length > 1 ? queue.shift() : queue[0];
    return [status, payload];
  };
  const client = createMaintenanceClient({ host: '192.168.0.7', fingerprint: FINGERPRINT, pollIntervalMs: 0, transport });
  return { client, requests, transport };
}

/** A client like `source`'s that gives up after `maxPolls` polls. */
function clientWithPollLimit(source, maxPolls) {
  return createMaintenanceClient({
    host: '192.168.0.7',
    fingerprint: FINGERPRINT,
    pollIntervalMs: 0,
    maxPolls,
    transport: source.transport,
  });
}


/** GET /print answers: idle before the command, then processing, then the result. */
function defaultPrintGets(reportId = 'cleaningPage') {
  return [
    [200, { version: '1.0.0', state: 'idle' }],
    [200, { version: '1.0.0', reportId, state: 'processing' }],
    [
      200,
      {
        version: '1.0.0',
        reportId,
        state: 'idle',
        lastResult: 'success',
        lastResultTimestamp: '2026-12-11T12:23:36Z',
      },
    ],
  ];
}

it('lists what the printer advertises and runs one action, confirming it from the job state', async () => {
  const { client, requests } = fakePrinter();
  assert.deepEqual(await client.supportedActions(), Object.keys(MAINTENANCE_REPORTS));

  assert.deepEqual(await client.run('clean_1'), { status: 'succeeded' });

  const sent = requests.filter((r) => r.method === 'PATCH');
  assert.equal(sent.length, 1, 'the physical command is sent exactly once');
  assert.deepEqual(JSON.parse(sent[0].body), {
    state: 'processing',
    reportId: 'cleaningPage',
    version: '1.0.0',
  });
});

it('refuses an action the printer did not advertise, before touching the printer', async () => {
  const { client, requests } = fakePrinter({ reports: { version: '1.0.0', reports: [] } });
  await assert.rejects(() => client.run('clean_1'), /tidak mendukung/i);
  assert.equal(requests.filter((r) => r.method !== 'GET').length, 0);
});

it('does not start when the printer is already busy', async () => {
  const { client } = fakePrinter({
    printGet: [[200, { version: '1.0.0', state: 'processing' }]],
  });
  await assert.rejects(() => client.run('clean_1'), /sedang sibuk/i);
});

it('reports an alignment page as needing a scan instead of finished', async () => {
  const { client } = fakePrinter({ printGet: defaultPrintGets('alignmentPage') });
  assert.deepEqual(await client.run('align'), { status: 'needs_scan' });
});

it('reports an unknown outcome when the printer stops answering for the job it was given', async () => {
  // The first poll sees the job; every later one sees an idle printer with no result for it.
  const source = fakePrinter({
    printGet: [
      [200, { version: '1.0.0', state: 'idle' }],
      [200, { version: '1.0.0', reportId: 'cleaningPage', state: 'processing' }],
      [200, { version: '1.0.0', state: 'idle' }],
    ],
  });
  const limited = clientWithPollLimit(source, 4);
  assert.deepEqual(await limited.run('clean_1'), { status: 'unknown' });
});

it('maps each action to the report id the printer publishes', () => {
  assert.deepEqual(MAINTENANCE_REPORTS, {
    clean_1: 'cleaningPage',
    clean_2: 'cleaningPageLevel2',
    clean_3: 'cleaningPageLevel3',
    verify_page: 'cleaningVerificationPage',
    quality_report: 'printQualityTestReport',
    align: 'alignmentPage',
    status_report: 'configurationReport',
    paper_feed_clean: 'paperFeedCleaningPage',
    smear_clean: 'ribSmearCleaningPage',
  });
});

it('computes the fingerprint from the certificate bytes exactly as pinned', () => {
  const der = Buffer.from('3082010a0282010100', 'hex');
  const pem = `-----BEGIN CERTIFICATE-----
${der.toString('base64')}
-----END CERTIFICATE-----
`;
  const expected = createHash('sha256').update(der).digest('hex');
  assert.equal(fingerprintOf(der), expected);
  assert.equal(fingerprintOf(pem), expected, 'a PEM certificate gives the same fingerprint as its DER bytes');
  assert.equal(X509Certificate ? '' : 'unused', '');
});

it('reports readiness and the actions the printer supports, without touching it when dry-run', async () => {
  const { describeMaintenance } = await import('../src/printer/maintenance.mjs');
  const printer = fakePrinter();

  const ready = await describeMaintenance({ client: printer.client, dryRun: false, stateText: 'idle' });
  assert.deepEqual(ready, { maintenance_ready: true, maintenance_actions: Object.keys(MAINTENANCE_REPORTS) });

  // Dry-run, a busy printer and an offline one are all "not ready", and none of them lists actions.
  assert.deepEqual(await describeMaintenance({ client: printer.client, dryRun: true, stateText: 'idle' }), {
    maintenance_ready: false,
    maintenance_actions: [],
  });
  assert.deepEqual(await describeMaintenance({ client: printer.client, dryRun: false, stateText: 'processing' }), {
    maintenance_ready: false,
    maintenance_actions: [],
  });
  assert.deepEqual(await describeMaintenance({ client: printer.client, dryRun: false, stateText: null }), {
    maintenance_ready: false,
    maintenance_actions: [],
  });
});

it('runs the command the ERP handed over and reports how it went', async () => {
  const { runMaintenanceCommand } = await import('../src/printer/maintenance.mjs');
  const printer = fakePrinter();
  const reported = [];
  const api = {
    submitMaintenanceResult: async (id, result) => {
      reported.push([id, result]);
    },
  };

  const ok = await runMaintenanceCommand({ api, client: printer.client }, { id: 'run-1', action: 'clean_1' });
  assert.equal(ok, true);
  assert.deepEqual(reported, [['run-1', { status: 'succeeded' }]]);

  // A refusal before anything is sent is a plain failure, with the printer's reason attached.
  reported.length = 0;
  const missing = fakePrinter({ reports: { version: '1.0.0', reports: [] } });
  const refused = await runMaintenanceCommand({ api, client: missing.client }, { id: 'run-2', action: 'clean_1' });
  assert.equal(refused, true);
  assert.equal(reported[0][1].status, 'failed');
  assert.match(reported[0][1].message, /tidak mendukung/);

  // An unknown action is refused without contacting the printer at all.
  reported.length = 0;
  const idle = fakePrinter();
  await runMaintenanceCommand({ api, client: idle.client }, { id: 'run-3', action: 'explode' });
  assert.deepEqual(reported[0][1], { status: 'failed', message: 'Perawatan tidak dikenal: explode' });
  assert.equal(idle.requests.length, 0);
});


/** A stand-in printer on HTTPS with a self-signed certificate; records what it is asked. */
async function standInPrinter(t) {
  const { createHash, X509Certificate } = await import('node:crypto');
  const fs = await import('node:fs');
  const https = await import('node:https');
  const dir = process.env.MAINT_TEST_CERT_DIR;
  if (!dir || !fs.existsSync(`${dir}/cert.pem`)) {
    return null;
  }
  const certPem = fs.readFileSync(`${dir}/cert.pem`);
  const seen = [];
  const server = https.createServer({ key: fs.readFileSync(`${dir}/key.pem`), cert: certPem }, (req, res) => {
    let body = '';
    req.on('data', (chunk) => { body += chunk; });
    req.on('end', () => {
      seen.push({ method: req.method, path: req.url, headers: req.headers, body });
      res.writeHead(204);
      res.end();
    });
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  t.after(() => new Promise((resolve) => server.close(resolve)));
  const fingerprint = createHash('sha256').update(new X509Certificate(certPem).raw).digest('hex');
  return { port: server.address().port, fingerprint, seen };
}

it('the real transport reaches a self-signed printer only when its fingerprint is pinned', async (t) => {
  const printer = await standInPrinter(t);
  if (!printer) { t.skip('set MAINT_TEST_CERT_DIR to a folder with cert.pem and key.pem'); return; }
  const { pinnedTransport } = await import('../src/printer/maintenance.mjs');
  const body = { state: 'processing', reportId: 'configurationReport', version: '1.0.0' };

  const wrong = pinnedTransport({ host: '127.0.0.1', port: printer.port, fingerprint: '00'.repeat(32), timeoutMs: 4_000 });
  await assert.rejects(() => wrong('/cdm/report/v1/print', 'PATCH', body), /sidik jari/i);
  assert.deepEqual(printer.seen, [], 'nothing is sent to a printer that is not the pinned one');

  const right = pinnedTransport({ host: '127.0.0.1', port: printer.port, fingerprint: printer.fingerprint, timeoutMs: 4_000 });
  const [status] = await right('/cdm/report/v1/print', 'PATCH', body);
  assert.equal(status, 204);
  assert.equal(printer.seen.length, 1);
  assert.equal(printer.seen[0].method, 'PATCH');
  assert.deepEqual(JSON.parse(printer.seen[0].body), body);
  // The real printer only answers requests that say who is asking and how the reply may be encoded.
  assert.match(String(printer.seen[0].headers['user-agent'] ?? ''), /\S/);
  assert.match(String(printer.seen[0].headers['accept-encoding'] ?? ''), /gzip/);
});

it('formats the request body the way the printer accepts it', async (t) => {
  const printer = await standInPrinter(t);
  if (!printer) { t.skip('set MAINT_TEST_CERT_DIR to a folder with cert.pem and key.pem'); return; }
  const { pinnedTransport } = await import('../src/printer/maintenance.mjs');

  const transport = pinnedTransport({ host: '127.0.0.1', port: printer.port, fingerprint: printer.fingerprint, timeoutMs: 4_000 });
  await transport('/cdm/report/v1/print', 'PATCH', { state: 'processing', reportId: 'configurationReport', version: '1.0.0' });

  // The printer rejects the compact form. It accepts the body written with a space after each
  // colon and comma, which is what its own web interface sends.
  assert.equal(
    printer.seen[0].body,
    '{"state": "processing", "reportId": "configurationReport", "version": "1.0.0"}',
  );
});
