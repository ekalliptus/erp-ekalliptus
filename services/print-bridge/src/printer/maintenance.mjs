/**
 * Printer maintenance over the printer's own web interface (EWS).
 *
 * The HP Smart Tank 580-590 series publishes a list of reports it can print, and runs one when asked
 * with `PATCH /cdm/report/v1/print`. Cleaning and alignment are among those reports, so the bridge can
 * start them the same way HP's own toolbox does.
 *
 * The printer signs its certificate itself, so the bridge only talks to it after checking that the
 * certificate is the one the operator pinned (`PRINTER_MAINTENANCE_CERT_SHA256`). Without the pin nothing
 * is sent, not even a read-only request.
 */

import { createHash } from 'node:crypto';
import tls from 'node:tls';
import { gunzipSync } from 'node:zlib';

/** ERP action -> the `reportId` the printer publishes for it, in the order the apps list them. */
export const MAINTENANCE_REPORTS = Object.freeze({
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

const REPORTS_PATH = '/cdm/report/v1/reports';
const PRINT_PATH = '/cdm/report/v1/print';
const REQUEST_TIMEOUT_MS = 10_000;
const MAX_RESPONSE_BYTES = 256 * 1024;
/** How long a started action may run before the bridge gives up waiting for the printer. */
const DEFAULT_MAX_POLLS = 180;
const DEFAULT_POLL_INTERVAL_MS = 5_000;
const DEFAULT_POLL_TIMEOUT_MS = 15_000;

/** The fingerprint to compare a certificate against: lowercase hex, with separators removed. */
export function normalizeFingerprint(value) {
  const hex = String(value ?? '')
    .trim()
    .toLowerCase()
    .replace(/[^0-9a-f]/g, '');
  return /^[0-9a-f]{64}$/.test(hex) ? hex : '';
}

/** The SHA-256 fingerprint of a certificate, computed over its DER bytes. */
export function fingerprintOf(certificate) {
  const der = Buffer.isBuffer(certificate)
    ? certificate
    : Buffer.from(String(certificate).replace(/-----(BEGIN|END) CERTIFICATE-----|\s+/g, ''), 'base64');
  return createHash('sha256').update(der).digest('hex');
}

/**
 * Talks to one printer. `transport` is swapped out in tests; in production it is an HTTPS request that
 * refuses to connect unless the printer's certificate matches the pinned fingerprint.
 */
export function createMaintenanceClient({
  host,
  fingerprint,
  transport,
  pollIntervalMs = DEFAULT_POLL_INTERVAL_MS,
  maxPolls = DEFAULT_MAX_POLLS,
  requestTimeoutMs = DEFAULT_POLL_TIMEOUT_MS,
} = {}) {
  const pinned = normalizeFingerprint(fingerprint);
  const base = `https://${host}`;

  async function request(path, method = 'GET', body = null) {
    if (!pinned) {
      throw new Error(
        'Sidik jari sertifikat printer belum diatur (PRINTER_MAINTENANCE_CERT_SHA256), jadi bridge tidak mengirim perawatan.'
      );
    }
    return transport(path, method, body);
  }

  async function readJson(path) {
    const [status, payload] = await request(path);
    if (status !== 200) {
      throw new Error(`Printer menjawab HTTP ${status} saat bridge membaca ${path}.`);
    }
    return payload;
  }

  return {
    /** The actions this printer advertises, in the order the apps list them. */
    async supportedActions() {
      if (!pinned) return [];
      let listed;
      try {
        listed = await readJson(REPORTS_PATH);
      } catch {
        return [];
      }
      const advertised = new Set(
        (Array.isArray(listed?.reports) ? listed.reports : [])
          .map((report) => report?.reportId)
          .filter((reportId) => typeof reportId === 'string')
      );
      return Object.keys(MAINTENANCE_REPORTS).filter((action) => advertised.has(MAINTENANCE_REPORTS[action]));
    },

    /**
     * Runs one action and waits for the printer to report how it went. The command is sent exactly once:
     * if the printer stops answering, the outcome is `unknown` rather than a retry.
     */
    async run(action) {
      const reportId = MAINTENANCE_REPORTS[action];
      if (!reportId) throw new Error(`Perawatan tidak dikenal: ${action}`);

      const listed = await readJson(REPORTS_PATH);
      const report = (Array.isArray(listed?.reports) ? listed.reports : []).find(
        (item) => item?.reportId === reportId
      );
      if (!report) throw new Error(`Printer ini tidak mendukung perawatan ${action}.`);

      const before = await readJson(PRINT_PATH);
      if (before?.state && before.state !== 'idle') {
        throw new Error(`Printer sedang sibuk (${before.state}). Tunggu sampai selesai lalu coba lagi.`);
      }

      const [status] = await request(PRINT_PATH, 'PATCH', {
        state: 'processing',
        reportId,
        version: String(report.version ?? '1.0.0'),
      });
      if (status !== 204 && status !== 200) {
        throw new Error(`Printer menolak perawatan ${action} (HTTP ${status}).`);
      }

      for (let poll = 0; poll < maxPolls; poll += 1) {
        if (pollIntervalMs > 0 && poll > 0) {
          await new Promise((resolve) => setTimeout(resolve, pollIntervalMs));
        }
        let state;
        try {
          state = await readJson(PRINT_PATH);
        } catch {
          continue;
        }
        if (state?.reportId && state.reportId !== reportId) continue;
        if (state?.state === 'processing') continue;
        if (state?.state === 'idle') {
          // The printer names the report the result belongs to, so a result is this action's when it
          // says so. Without a reported result there is no way to tell what happened.
          if (state?.reportId === reportId && state.lastResult === 'success') {
            return { status: action === 'align' ? 'needs_scan' : 'succeeded' };
          }
          if (state?.reportId === reportId && state.lastResult && state.lastResult !== 'success') {
            return { status: 'failed', message: `Printer melaporkan hasil: ${state.lastResult}.` };
          }
          return { status: 'unknown' };
        }
      }
      return { status: 'unknown' };
    },
  };
}

/** The real transport: a pinned HTTPS request with a fixed path, no redirects, and a bounded response. */
export function pinnedTransport({ host, port = 443, fingerprint, timeoutMs = REQUEST_TIMEOUT_MS } = {}) {
  const pinned = normalizeFingerprint(fingerprint);
  if (!pinned) {
    return async () => {
      throw new Error('Sidik jari sertifikat printer belum diatur, jadi bridge tidak menghubungi printer.');
    };
  }

  return (path, method = 'GET', body = null) =>
    new Promise((resolve, reject) => {
      // The printer only accepts the request written the way its own web interface sends it: the body
      // with a space after each colon and comma, and the whole request arriving as one piece.
      const payload = body === null ? null : JSON.stringify(body).replace(/([,:])/g, '$1 ');
      const lines = [
        `${method} ${path} HTTP/1.1`,
        `Host: ${host}`,
        'User-Agent: Mozilla/5.0 (EkalliptusPrintBridge)',
        'Accept: application/json',
        'Accept-Encoding: gzip',
      ];
      if (payload !== null) {
        lines.push('Content-Type: application/json', `Content-Length: ${Buffer.byteLength(payload)}`);
      }
      lines.push('Connection: close');
      const request = `${lines.join('\r\n')}\r\n\r\n${payload ?? ''}`;

      // The printer signs its own certificate, so Node's own check is skipped; the fingerprint check
      // below is what guards this connection.
      const socket = tls.connect({ host, port, servername: '', rejectUnauthorized: false }, () => {
        // Check the certificate before sending anything. A printer that is not the pinned one is
        // disconnected here, so it never receives the request.
        const cert = socket.getPeerCertificate?.();
        if (!cert?.raw || fingerprintOf(cert.raw) !== pinned) {
          socket.destroy(new Error('Sertifikat printer tidak cocok dengan sidik jari yang disematkan.'));
          return;
        }
        socket.write(request);
      });

      // Give up if the printer neither answers nor closes the connection.
      const timer = setTimeout(() => {
        socket.destroy(new Error('Printer tidak menjawab tepat waktu.'));
      }, timeoutMs);

      // The printer sends its whole answer but does not close the connection afterwards, so the
      // answer is taken as complete once it is as long as it says it is.
      const chunks = [];
      let size = 0;
      let finished = false;
      const done = (run) => {
        if (finished) return;
        finished = true;
        clearTimeout(timer);
        run();
      };
      const settle = () => {
        const raw = Buffer.concat(chunks);
        const divider = raw.indexOf('\r\n\r\n');
        if (divider < 0) return false;
        const head = raw.subarray(0, divider).toString('latin1');
        let rest = raw.subarray(divider + 4);

        // The printer sends long answers in pieces, each opened by its length in hex; rejoin them.
        if (/transfer-encoding:\s*chunked/i.test(head)) {
          const joined = [];
          let cursor = 0;
          for (;;) {
            const lineEnd = rest.indexOf('\r\n', cursor);
            if (lineEnd < 0) return false;
            const length = Number.parseInt(rest.subarray(cursor, lineEnd).toString('latin1'), 16);
            if (Number.isNaN(length)) return false;
            cursor = lineEnd + 2;
            if (length === 0) break;
            if (rest.length < cursor + length + 2) return false;
            joined.push(rest.subarray(cursor, cursor + length));
            cursor += length + 2;
          }
          rest = Buffer.concat(joined);
        } else {
          const match = /content-length:\s*(\d+)/i.exec(head);
          const length = match ? Number.parseInt(match[1], 10) : null;
          if (length !== null && rest.length < length) return false;
        }

        const status = Number.parseInt(head.split(' ')[1], 10);
        const packed = /content-encoding:\s*gzip/i.test(head) || rest[0] === 0x1f;
        const text = (packed && rest.length > 1 ? gunzipSync(rest) : rest).toString('utf8');
        let parsed = null;
        if (text) {
          try {
            parsed = JSON.parse(text);
          } catch {
            parsed = null;
          }
        }
        if (status === 301 || status === 302 || status === 307 || status === 308) {
          socket.destroy();
          done(() => reject(new Error('Printer mencoba mengalihkan permintaan perawatan; bridge tidak mengikutinya.')));
          return true;
        }
        socket.destroy();
        done(() => resolve([status, parsed]));
        return true;
      };

      socket.on('data', (chunk) => {
        size += chunk.length;
        if (size > MAX_RESPONSE_BYTES) {
          socket.destroy(new Error('Respons printer terlalu besar.'));
          return;
        }
        chunks.push(chunk);
        settle();
      });
      // When the printer does close the connection, whatever arrived is the whole answer.
      socket.on('end', () => {
        if (!settle()) done(() => reject(new Error('Printer menutup koneksi tanpa menjawab.')));
      });
      socket.on('error', (error) => done(() => reject(error)));
      socket.on('close', () => done(() => reject(new Error('Printer menutup koneksi tanpa menjawab.'))));
    });
}

export async function describeMaintenance({ client, dryRun, stateText }) {
  if (dryRun || stateText !== 'idle') {
    return { maintenance_ready: false, maintenance_actions: [] };
  }
  try {
    const maintenance_actions = await client.supportedActions();
    return { maintenance_ready: maintenance_actions.length > 0, maintenance_actions };
  } catch {
    return { maintenance_ready: false, maintenance_actions: [] };
  }
}

/**
 * Runs one command the ERP handed over and reports the outcome back. The command is never retried: if
 * the printer does not confirm it, the ERP is told the outcome is unknown.
 */
export async function runMaintenanceCommand({ api, client }, command) {
  let result;
  try {
    result = await client.run(command.action);
  } catch (err) {
    result = { status: 'failed', message: err instanceof Error ? err.message : 'Bridge gagal menjalankan perawatan.' };
  }
  await api.submitMaintenanceResult(command.id, result);
  return true;
}

/** Reads the pin from the environment, accepting the usual colon-separated form. */
/** Reads the pin from the environment, accepting the usual colon-separated form. */
export function pinnedFingerprintFromEnv(env = process.env) {
  return normalizeFingerprint(env.PRINTER_MAINTENANCE_CERT_SHA256);
}
