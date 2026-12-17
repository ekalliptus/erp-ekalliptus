import crypto from 'node:crypto';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { PrintBridgeApiClient } from './api-client.mjs';
import { findLibreOfficePath, isOfficeExtension } from './doc-inspect.mjs';
import { loadBridgeEnv } from './env-loader.mjs';
import { startOpenWaWorker } from './openwa-worker.mjs';
import { resolvePrinter } from './printer/discover.mjs';
import { getPrinterAttributes, PRINTER_STATES, printJob, validateJob } from './printer/ipp.mjs';
import { getMediaSpec } from './printer/pwg-raster.mjs';
import {
  buildConnectivityCapabilities,
  detectUsbPrinter,
  dispatchPrintWithFallback,
  resolveEffectivePrinterState,
  usbIppRequest,
  usbPrintSpoolerFallback,
} from './printer/usb-transport.mjs';
import {
  configurePrinterWifi,
  readPrinterWifiStatus,
  sanitizeWifiError,
  scanNearbyWifi,
} from './printer/wifi-setup.mjs';
import {
  createMaintenanceClient,
  describeMaintenance,
  pinnedFingerprintFromEnv,
  pinnedTransport,
  runMaintenanceCommand,
} from './printer/maintenance.mjs';
import { buildTestPageHtml, renderInputToPwg } from './printer/render.mjs';

function parseEnvMs(rawValue, fallbackMs, minMs) {
  const n = Number.parseInt(String(rawValue ?? ''), 10);
  if (!Number.isFinite(n) || n < minMs) return fallbackMs;
  return n;
}

export function computeBackoffDelayMs(status, consecutiveErrors = 1) {
  if (status === 402 || status === 401) {
    return 900_000;
  }
  if (status === 429) {
    return 120_000;
  }
  const step = Math.min(Math.max(0, Number(consecutiveErrors || 1) - 1), 5);
  return Math.min(300_000, 10_000 * 2 ** step);
}

export function shouldUseBurstMode({
  nowMs = Date.now(),
  burstUntilMs = 0,
  openwaStatus = 'disconnected',
  hasActiveWork = false,
} = {}) {
  return Boolean(hasActiveWork) || openwaStatus === 'qr_required' || nowMs < burstUntilMs;
}

const QUALITY_MAP = {
  draft: 3,
  normal: 4,
  high: 5,
};

function normalizeColor(rawColor) {
  if (rawColor === 'mono' || rawColor === 'monochrome' || rawColor === 'sgray') {
    return { ippColorMode: 'monochrome', renderColor: 'mono' };
  }
  return { ippColorMode: 'color', renderColor: 'color' };
}

async function safeResolvePrinter(preferredHost, preferredMdnsHost = null, { subnetScan = false } = {}) {
  try {
    const printer = await resolvePrinter({
      host: preferredHost || null,
      mdnsHost: preferredMdnsHost || null,
      subnetScan,
    });
    return { online: true, printer, error: null };
  } catch (err) {
    return {
      online: false,
      printer: null,
      error: err instanceof Error ? err.message : String(err),
    };
  }
}

async function runVerifyPrinter(preferredHost, preferredMdnsHost = null) {
  const probe = await safeResolvePrinter(preferredHost, preferredMdnsHost);
  if (!probe.online || !probe.printer) {
    const report = {
      ok: false,
      mode: 'verify-printer',
      reachable: false,
      host: preferredHost || 'auto',
      error: probe.error,
    };
    console.log(JSON.stringify(report, null, 2));
    return report;
  }

  const printer = probe.printer;
  const mediaSpec = getMediaSpec('a4');
  const html = buildTestPageHtml({ printer, mediaSpec });
  const rendered = await renderInputToPwg({
    html,
    media: 'a4',
    dpi: 300,
    color: 'color',
    quality: 4,
  });

  const valRes = await validateJob(printer.ip, {
    documentFormat: 'image/pwg-raster',
    jobName: 'Ekalliptus Bridge Validate Check',
    copies: 1,
    media: mediaSpec.pwgName,
    colorMode: 'color',
    quality: 4,
  });

  const report = {
    ok: valRes.ok,
    mode: 'verify-printer',
    reachable: true,
    printer: {
      ip: printer.ip,
      model: printer.model,
      state: printer.stateText,
      markers: printer.markers,
    },
    ippStatusCode: `0x${valRes.statusCode.toString(16).padStart(4, '0')}`,
    ippStatusName: valRes.statusName,
    renderedPages: rendered.renderedPages,
    pwgBytes: rendered.sizeBytes,
  };
  console.log(JSON.stringify(report, null, 2));
  return report;
}

const MAX_BRIDGE_FILE_BYTES = 26_214_400; // 25 MiB

function isIppNetworkRetryable(err) {
  const msg = String(err?.message || err || '');
  const code = String(err?.code || '');
  return (
    code === 'ECONNREFUSED' ||
    code === 'ETIMEDOUT' ||
    code === 'EHOSTUNREACH' ||
    /ECONNREFUSED|ETIMEDOUT|EHOSTUNREACH|tidak terjangkau|timed out/i.test(msg)
  );
}

async function downloadBoundedFileBuffer(downloadUrl) {
  const res = await fetch(downloadUrl, { signal: AbortSignal.timeout(60_000) });
  if (!res.ok) {
    throw new Error(`Gagal mengunduh file dokumen (HTTP ${res.status})`);
  }
  const declaredLen = Number(res.headers.get('content-length') || '0');
  if (Number.isFinite(declaredLen) && declaredLen > MAX_BRIDGE_FILE_BYTES) {
    throw new Error('Ukuran file dokumen melebihi batas 25 MB.');
  }
  const buf = Buffer.from(await res.arrayBuffer());
  if (buf.length > MAX_BRIDGE_FILE_BYTES) {
    throw new Error('Ukuran file dokumen melebihi batas 25 MB.');
  }
  return buf;
}

async function executeJobPrint(
  job,
  downloadUrl,
  preferredHost,
  preferredMdnsHost,
  dryRun,
  onPrinterResolved = null,
  usbInfo = null,
) {
  const workDir = await fs.mkdtemp(path.join(os.tmpdir(), 'ekp-print-job-'));
  try {
    if (isOfficeExtension(job.file_name)) {
      const soffice = await findLibreOfficePath();
      if (!soffice) {
        throw new Error(
          `Dokumen Office (${path.extname(job.file_name)}) memerlukan LibreOffice (soffice.exe) pada host print-bridge. Minta pelanggan kirim PDF atau export ke PDF terlebih dahulu.`,
        );
      }
    }

    const fileBuf = await downloadBoundedFileBuffer(downloadUrl);
    const cleanedRaw = String(job.file_name || 'document.pdf')
      .replace(/[^A-Za-z0-9._-]/g, '_')
      .replace(/^\.+/, '');
    const safeName = `${crypto.randomUUID().slice(0, 8)}-${cleanedRaw || 'document.pdf'}`;
    const localFilePath = path.join(workDir, safeName);
    await fs.writeFile(localFilePath, fileBuf);

    const probe = await safeResolvePrinter(preferredHost, preferredMdnsHost);
    let activeUsb = usbInfo;
    if ((!probe.online || !probe.printer) && !activeUsb?.connected) {
      activeUsb = await detectUsbPrinter();
    }
    if ((!probe.online || !probe.printer) && !activeUsb?.connected) {
      throw new Error(probe.error || 'Printer HP Smart Tank 583 tidak terjangkau lewat Wi-Fi maupun USB.');
    }
    if (typeof onPrinterResolved === 'function' && probe.online && probe.printer?.ip) {
      onPrinterResolved(probe.printer.ip);
    }

    const mediaSpec = getMediaSpec(job.paper_size || 'a4');
    const { ippColorMode, renderColor } = normalizeColor(job.color_mode || 'color');
    const quality = QUALITY_MAP[job.quality || 'normal'] ?? 4;
    const copies = Math.min(99, Math.max(1, Number(job.copies || 1)));
    const borderless = Boolean(job.borderless);

    const rendered = await renderInputToPwg({
      filePath: localFilePath,
      media: job.paper_size || 'a4',
      dpi: 300,
      color: renderColor,
      quality,
      pages: job.page_range || null,
      orientation: job.orientation || 'auto',
      fit: job.fit || 'contain',
      borderless,
      returnRawPages: true,
    });

    const ippOpts = {
      documentFormat: 'image/pwg-raster',
      jobName: `${job.job_code || 'PRT'} - ${safeName}`.slice(0, 80),
      copies,
      media: mediaSpec.pwgName,
      colorMode: ippColorMode,
      quality,
      borderless,
      mediaSizeMm: borderless ? { widthMm: mediaSpec.widthMm, heightMm: mediaSpec.heightMm } : null,
    };

    const sendIpp = async (targetIp, transport = null) => {
      if (dryRun) {
        const val = await validateJob(targetIp, { ...ippOpts, transport });
        if (!val.ok) {
          throw new Error(`Dry-run Validate-Job ditolak printer (${val.statusName})`);
        }
        return {
          status: 'printed',
          dry_run: true,
          ipp_job_id: null,
          rendered_pages: rendered.renderedPages,
        };
      }

      const printRes = await printJob(targetIp, {
        ...ippOpts,
        data: rendered.pwgBuffer,
        transport,
      });
      if (!printRes.ok) {
        throw new Error(`Print-Job ditolak printer (${printRes.statusName})`);
      }
      const jobAttr = printRes.jobAttributes?.[0] || {};
      return {
        status: 'printed',
        dry_run: false,
        ipp_job_id: typeof jobAttr['job-id'] === 'number' ? jobAttr['job-id'] : null,
        rendered_pages: rendered.renderedPages,
      };
    };

    const printWifiWithRediscovery = async () => {
      try {
        return await sendIpp(probe.printer.ip);
      } catch (ippErr) {
        if (!isIppNetworkRetryable(ippErr)) {
          throw ippErr;
        }
        const rediscovered = await safeResolvePrinter(null, preferredMdnsHost, { subnetScan: true });
        if (!rediscovered.online || !rediscovered.printer || rediscovered.printer.ip === probe.printer.ip) {
          throw ippErr;
        }
        if (typeof onPrinterResolved === 'function' && rediscovered.printer.ip) {
          onPrinterResolved(rediscovered.printer.ip);
        }
        return await sendIpp(rediscovered.printer.ip);
      }
    };

    return await dispatchPrintWithFallback({
      dryRun,
      wifiAvailable: Boolean(probe.online && probe.printer?.ip),
      usbAvailable: Boolean(activeUsb?.connected),
      printWifi: printWifiWithRediscovery,
      printUsbIpp: () => {
        if (!activeUsb?.winusb_available) {
          throw new Error('WinUSB HTTP interface tidak tersedia.');
        }
        return sendIpp('localhost', usbIppRequest);
      },
      printUsbSpooler: async () => {
        await usbPrintSpoolerFallback({
          printerName: activeUsb?.spooler_queue || '',
          rawPages: rendered.rawPages,
          widthPx: rendered.widthPx,
          heightPx: rendered.heightPx,
          colorMode: rendered.colorMode,
          copies,
          orientation: job.orientation || 'auto',
          jobName: ippOpts.jobName,
        });
        return {
          status: 'printed',
          dry_run: false,
          ipp_job_id: null,
          rendered_pages: rendered.renderedPages,
        };
      },
    });
  } finally {
    await fs.rm(workDir, { recursive: true, force: true }).catch(() => {});
  }
}

async function main() {
  loadBridgeEnv();
  const args = process.argv.slice(2);
  const cliDryRun = args.includes('--dry-run');
  const envDryRun = String(process.env.PRINT_DRY_RUN || 'false').toLowerCase() === 'true';
  let serverDryRun = null;
  let effectiveHost = (process.env.PRINTER_HOST || '').trim() || null;
  let effectiveMdnsHost = (process.env.PRINTER_MDNS_HOST || '').trim() || null;

  const isDryRunActive = () => cliDryRun || envDryRun || Boolean(serverDryRun);

  if (args.includes('--verify-printer')) {
    const result = await runVerifyPrinter(effectiveHost, effectiveMdnsHost);
    if (!result.reachable || !result.ok) {
      process.exitCode = 1;
    }
    return;
  }

  const baseUrl = (process.env.ERP_API_BASE_URL || '').trim();
  const agentToken = (process.env.PRINT_AGENT_TOKEN || '').trim();
  if (!baseUrl || !agentToken) {
    throw new Error(
      'ERP_API_BASE_URL dan PRINT_AGENT_TOKEN wajib diisi di .env atau .env.local (services/print-bridge maupun root repo)',
    );
  }

  const activePollMs = parseEnvMs(process.env.BRIDGE_ACTIVE_POLL_MS, 5_000, 1_000);
  const doorbellPollMs = parseEnvMs(process.env.BRIDGE_DOORBELL_POLL_MS, 10_000, 2_000);
  const idleSyncMs = parseEnvMs(process.env.BRIDGE_IDLE_SYNC_MS, 180_000, 60_000);
  const burstWindowMs = parseEnvMs(process.env.BRIDGE_BURST_WINDOW_MS, 180_000, 10_000);
  const fallbackPollMs = parseEnvMs(process.env.BRIDGE_FALLBACK_POLL_MS, 300_000, 30_000);
  const signalRefreshMarginMs = 30 * 60_000;

  const apiClient = new PrintBridgeApiClient({ baseUrl, agentToken });
  const enableOpenWa = String(process.env.ENABLE_OPENWA || 'true').toLowerCase() !== 'false';
  const openwaHeadless = String(process.env.OPENWA_HEADLESS || 'true').toLowerCase() !== 'false';
  const openwaLinkPhone = (process.env.OPENWA_LINK_PHONE || '').trim();

  let syncInFlight = false;
  let syncQueued = false;
  let syncConfirmed = false;
  let commandInFlight = false;
  let isPrinting = false;
  let shuttingDown = false;
  let consecutiveErrors = 0;
  let lastErrorStatus = null;
  let lastSyncAt = 0;
  let burstUntilMs = Date.now() + burstWindowMs;
  let schedulerTimer = null;

  const signalState = {
    url: null,
    expiresAtMs: 0,
    etag: null,
    seq: null,
  };

  let openwa = {
    getStatus: () => 'disconnected',
    getPairingState: () => ({ qrCode: null, linkCode: null }),
    reconnect: async () => {},
    disconnect: async () => {},
    sendText: async () => false,
    close: async () => {},
  };

  function extendBurst(reason) {
    burstUntilMs = Math.max(burstUntilMs, Date.now() + burstWindowMs);
    if (reason && syncConfirmed) {
      // Quietly extend active window
    }
  }

  function scheduleNextTick(delayMs) {
    if (shuttingDown) return;
    if (schedulerTimer) {
      clearTimeout(schedulerTimer);
      schedulerTimer = null;
    }
    schedulerTimer = setTimeout(() => {
      schedulerTimer = null;
      void tickScheduler();
    }, Math.max(500, delayMs));
  }

  let lastUsbState = null;
  let lastWifiScan = null;
  let lastWifiAdapter = null;

  async function executePendingCommand(cmd) {
    if (!cmd || !cmd.command || commandInFlight) return;
    commandInFlight = true;
    const action = String(cmd.command);
    try {
      if (action === 'scan_wifi') {
        const usb = await detectUsbPrinter();
        lastUsbState = usb;
        const scanRes = await scanNearbyWifi({
          usbConnected: Boolean(usb.connected && usb.winusb_available),
          wifiHost: effectiveHost,
        });
        lastWifiScan = scanRes;
        await apiClient.ackCommand({
          command: action,
          ok: true,
          message:
            scanRes.networks.length > 0
              ? `Ditemukan ${scanRes.networks.length} jaringan Wi-Fi.`
              : 'Tidak ada jaringan Wi-Fi ditemukan.',
        });
        triggerImmediateSync('wifi_scan');
        return;
      }

      if (action === 'configure_wifi') {
        let payloadObj = cmd.payload && typeof cmd.payload === 'object' ? { ...cmd.payload } : {};
        const ssid = String(payloadObj.ssid || '').trim();
        const password = typeof payloadObj.password === 'string' ? payloadObj.password : '';
        const securityMode = String(payloadObj.security_mode || (password ? 'wpa2' : 'open'));
        const printerPin = typeof payloadObj.printer_pin === 'string' ? payloadObj.printer_pin : '';
        const secrets = [password, printerPin];
        payloadObj.password = '';
        payloadObj.printer_pin = '';
        payloadObj = null;

        try {
          const usb = await detectUsbPrinter();
          lastUsbState = usb;
          const res = await configurePrinterWifi({
            usbConnected: Boolean(usb.connected && usb.winusb_available),
            wifiHost: effectiveHost,
            ssid,
            password,
            securityMode,
            printerPin,
          });
          if (res.ip) {
            effectiveHost = res.ip;
          }
          lastWifiAdapter = null;
          await apiClient.ackCommand({
            command: action,
            ok: Boolean(res.ok),
            message: sanitizeWifiError(res.message || 'Selesai.', secrets).slice(0, 280),
          });
          triggerImmediateSync('wifi_configured');
        } catch (wifiErr) {
          await apiClient.ackCommand({
            command: action,
            ok: false,
            message: sanitizeWifiError(wifiErr, secrets).slice(0, 280),
          });
        }
        return;
      }

      if (!enableOpenWa) {
        await apiClient.ackCommand({
          command: action,
          ok: false,
          message: 'OpenWA dinonaktifkan di bridge (ENABLE_OPENWA=false).',
        });
        return;
      }

      if (action === 'connect_qr') {
        if (openwa.getStatus() === 'connected') {
          await apiClient.ackCommand({
            command: action,
            ok: true,
            message: 'WhatsApp sudah terhubung.',
          });
        } else {
          void openwa.reconnect({ clearSession: false, linkCode: '' });
          await apiClient.ackCommand({
            command: action,
            ok: true,
            message: 'Memulai sesi QR WhatsApp...',
          });
        }
        return;
      }

      if (action === 'reset_qr') {
        void openwa.reconnect({ clearSession: true, linkCode: '' });
        await apiClient.ackCommand({
          command: action,
          ok: true,
          message: 'Sesi direset, membuat QR Code baru...',
        });
        return;
      }

      if (action === 'pair_link_code') {
        const phone = String(cmd.payload?.phone || '').replace(/[^\d]/g, '');
        if (!phone) {
          await apiClient.ackCommand({
            command: action,
            ok: false,
            message: 'Nomor WhatsApp pairing tidak ditemukan.',
          });
          return;
        }
        void openwa.reconnect({ clearSession: true, linkCode: phone });
        await apiClient.ackCommand({
          command: action,
          ok: true,
          message: 'Membuat kode pairing 8 digit...',
        });
        return;
      }

      if (action === 'logout_wa') {
        await openwa.disconnect({ clearSession: true });
        await apiClient.ackCommand({
          command: action,
          ok: true,
          message: 'Sesi WhatsApp diputuskan.',
        });
        return;
      }

      await apiClient.ackCommand({
        command: action,
        ok: false,
        message: `Perintah tidak dikenal: ${action}`,
      });
    } catch (err) {
      await apiClient
        .ackCommand({
          command: action,
          ok: false,
          message: err instanceof Error ? err.message.slice(0, 280) : 'Gagal menjalankan perintah.',
        })
        .catch(() => {});
    } finally {
      commandInFlight = false;
    }
  }

  const sentOutboxIds = new Set();

  function rememberSentOutbox(id) {
    sentOutboxIds.add(id);
    if (sentOutboxIds.size > 500) {
      const oldest = sentOutboxIds.values().next().value;
      if (oldest) sentOutboxIds.delete(oldest);
    }
  }

  async function processOutboxMessages(messages) {
    if (shuttingDown || openwa.getStatus() !== 'connected') return false;
    if (!Array.isArray(messages) || messages.length === 0) return false;

    let sentAny = false;
    for (const msg of messages) {
      let alreadyDispatched = sentOutboxIds.has(msg.id);
      if (!alreadyDispatched) {
        try {
          const sent = await openwa.sendText(msg.wa_chat_id, msg.message_text);
          if (!sent) continue;
          alreadyDispatched = true;
          rememberSentOutbox(msg.id);
        } catch (err) {
          await apiClient
            .ackOutbox(msg.id, {
              status: 'failed',
              error_message: err instanceof Error ? err.message : String(err),
            })
            .catch(() => {});
          continue;
        }
      }

      if (alreadyDispatched) {
        try {
          await apiClient.ackOutbox(msg.id, { status: 'sent' });
          sentAny = true;
        } catch (ackErr) {
          console.warn(
            `[openwa] Pesan outbox ${msg.id} terkirim tetapi ACK gagal:`,
            ackErr instanceof Error ? ackErr.message : String(ackErr),
          );
        }
      }
    }
    return sentAny;
  }

  async function processClaimedJob(job, downloadUrl) {
    if (!job || !downloadUrl || isPrinting || shuttingDown) return false;
    isPrinting = true;
    const runDry = isDryRunActive();
    console.log(`[queue] Memproses ${job.job_code} (${job.file_name}) [dryRun=${runDry}]`);
    try {
      let result;
      try {
        result = await executeJobPrint(
          job,
          downloadUrl,
          effectiveHost,
          effectiveMdnsHost,
          runDry,
          (resolvedIp) => {
            if (resolvedIp) effectiveHost = resolvedIp;
          },
          lastUsbState,
        );
      } catch (printErr) {
        const msg = printErr instanceof Error ? printErr.message : String(printErr);
        console.error(`[queue] Gagal mencetak ${job.job_code}:`, msg);
        await apiClient
          .submitJobResult(job.id, {
            status: 'failed',
            error_message: msg.slice(0, 480),
            dry_run: runDry,
          })
          .catch(() => {});
        return true;
      }

      // Physical print (or dry-run) succeeded: never overwrite with 'failed' if result ACK fails temporarily
      for (let attempt = 1; attempt <= 3; attempt++) {
        try {
          await apiClient.submitJobResult(job.id, result);
          console.log(
            `[queue] Selesai ${job.job_code} -> printed (ippJob=${result.ipp_job_id ?? 'dry-run'})`,
          );
          return true;
        } catch (ackErr) {
          console.warn(
            `[queue] Cetak fisik ${job.job_code} berhasil tetapi lapor status gagal (attempt ${attempt}/3):`,
            ackErr instanceof Error ? ackErr.message : String(ackErr),
          );
          if (attempt < 3) {
            await new Promise((r) => setTimeout(r, attempt * 2000));
          }
        }
      }
      return true;
    } finally {
      isPrinting = false;
    }
  }

  async function primeSignalBaseline() {
    if (!signalState.url || (signalState.etag !== null && signalState.seq !== null)) return;
    try {
      const baseline = await apiClient.checkSignal(signalState.url, {
        lastEtag: null,
        lastSeq: null,
      });
      if (baseline.ok) {
        signalState.etag = baseline.etag;
        signalState.seq = baseline.seq;
      }
    } catch {
      // Next idle doorbell tick will establish baseline
    }
  }

  // Maintenance talks to the printer's own web interface, and only with a pinned certificate.
  const maintenanceFingerprint = pinnedFingerprintFromEnv();
  const maintenanceClient = () =>
    createMaintenanceClient({
      host: effectiveHost,
      fingerprint: maintenanceFingerprint,
      transport: pinnedTransport({ host: effectiveHost, fingerprint: maintenanceFingerprint }),
    });

  async function runUnifiedSync() {
    if (shuttingDown) return { ok: false, activeWork: false };
    if (syncInFlight) {
      syncQueued = true;
      return { ok: true, activeWork: true };
    }
    syncInFlight = true;
    let activeWork = false;
    try {
      const [probe, usb] = await Promise.all([
        safeResolvePrinter(effectiveHost, effectiveMdnsHost),
        detectUsbPrinter(),
      ]);
      lastUsbState = usb;
      const p = probe.printer;
      if (probe.online && p?.ip) {
        effectiveHost = p.ip;
      }
      if (probe.online && p?.mdnsHost) {
        effectiveMdnsHost = p.mdnsHost;
      }

      let usbAttributes = null;
      if (!probe.online && usb.connected && usb.winusb_available) {
        try {
          const attrRes = await getPrinterAttributes('localhost', {
            transport: usbIppRequest,
            timeoutMs: 4000,
            requestedAttributes: ['printer-state', 'printer-state-reasons'],
          });
          if (attrRes?.ok && attrRes.printerAttributes) {
            const code = attrRes.printerAttributes['printer-state'];
            const reasonsRaw = attrRes.printerAttributes['printer-state-reasons'];
            usbAttributes = {
              stateText: PRINTER_STATES[code] || 'idle',
              reasons: Array.isArray(reasonsRaw) ? reasonsRaw.map(String) : reasonsRaw ? [String(reasonsRaw)] : ['none'],
            };
          }
        } catch {
          usbAttributes = null;
        }
      }

      let wifiStatus = null;
      if (usb.connected && usb.winusb_available) {
        wifiStatus = await readPrinterWifiStatus({
          usbConnected: true,
          wifiHost: probe.online ? p?.ip : null,
        }).catch(() => null);
        lastWifiAdapter = wifiStatus;
      } else if (probe.online && p?.ip) {
        if (!lastWifiAdapter || lastWifiAdapter.ip !== p.ip) {
          lastWifiAdapter = await readPrinterWifiStatus({
            usbConnected: false,
            wifiHost: p.ip,
          }).catch(() => ({ connected: true, ssid: null, ip: p.ip, signalPercent: null }));
        }
        wifiStatus = {
          connected: true,
          ssid: lastWifiAdapter?.ssid || null,
          ip: p.ip,
          signalPercent: lastWifiAdapter?.signalPercent ?? null,
        };
      } else {
        wifiStatus = { connected: false, ssid: null, ip: null, signalPercent: null };
      }

      const effectiveState = resolveEffectivePrinterState({ wifiProbe: probe, usb, usbAttributes });
      const anyPrintable = Boolean(probe.online || usb.connected);
      const openwaStatus = openwa.getStatus();
      const pairing = openwa.getPairingState();
      const syncPayload = {
        printer_model: p?.model || usb?.device_name || 'HP Smart Tank 580-590 series',
        printer_state: effectiveState,
        printer_state_reasons: probe.online
          ? Array.isArray(p.stateReasons)
            ? p.stateReasons.map(String)
            : [String(p.stateReasons || 'none')]
          : usb.connected
            ? usbAttributes?.reasons || ['usb-connected']
            : ['unreachable'],
        ink_levels: probe.online ? p.markers : [],
        openwa_status: openwaStatus,
        openwa_qr_code: openwaStatus === 'qr_required' ? pairing.qrCode : null,
        openwa_link_code: openwaStatus === 'qr_required' ? pairing.linkCode : null,
        include_job: !isPrinting && anyPrintable,
        include_outbox: openwaStatus === 'connected',
        wa_connected: openwaStatus === 'connected',
      };

      let maintenanceActions = null;
      if (probe.online && p?.ip && !isDryRunActive()) {
        const maintenance = await describeMaintenance({
          client: maintenanceClient(),
          dryRun: false,
          stateText: p.stateText,
        });
        syncPayload.maintenance_ready = maintenance.maintenance_ready;
        maintenanceActions = maintenance.maintenance_actions;
      } else {
        syncPayload.maintenance_ready = false;
      }

      syncPayload.capabilities = buildConnectivityCapabilities({
        usb,
        wifi: wifiStatus,
        wifiScan: lastWifiScan,
        maintenanceActions,
      });

      if (probe.online && p?.ip) {
        syncPayload.printer_host = p.ip;
      }
      const syncRes = await apiClient.sync(syncPayload);

      consecutiveErrors = 0;
      lastErrorStatus = null;
      lastSyncAt = Date.now();

      if (syncRes?.config) {
        if (typeof syncRes.config.dry_run_mode === 'boolean') {
          serverDryRun = syncRes.config.dry_run_mode;
        }
        if (typeof syncRes.config.mdns_host === 'string' && syncRes.config.mdns_host.trim()) {
          effectiveMdnsHost = syncRes.config.mdns_host.trim();
        }
        if (!probe.online && typeof syncRes.config.host === 'string' && syncRes.config.host.trim()) {
          effectiveHost = syncRes.config.host.trim();
        }
      }

      if (syncRes?.signal?.url) {
        signalState.url = syncRes.signal.url;
        signalState.expiresAtMs =
          Date.parse(syncRes.signal.expires_at || '') || Date.now() + 43_200_000;
        if (signalState.etag === null && signalState.seq === null) {
          await primeSignalBaseline();
        }
      }

      if (!syncConfirmed) {
        syncConfirmed = true;
        console.log(
          `[sync] Terhubung ke ERP API (device online, printer=${probe.online ? p.stateText : 'offline'}, dryRun=${isDryRunActive()}, doorbell=${signalState.url ? 'armed' : 'fallback'}).`,
        );
      }

      if (syncRes?.maintenance?.id && syncRes.maintenance.action) {
        extendBurst('maintenance');
        activeWork = true;
        isPrinting = true;
        try {
          await runMaintenanceCommand({ api: apiClient, client: maintenanceClient() }, syncRes.maintenance);
        } finally {
          isPrinting = false;
        }
      }

      if (syncRes?.pending_command) {
        extendBurst('pending_command');
        activeWork = true;
        await executePendingCommand(syncRes.pending_command);
      }

      if (Array.isArray(syncRes?.outbox_messages) && syncRes.outbox_messages.length > 0) {
        extendBurst('outbox_messages');
        activeWork = true;
        await processOutboxMessages(syncRes.outbox_messages);
      }

      if (syncRes?.job && syncRes?.download_url) {
        extendBurst('claimed_job');
        activeWork = true;
        await processClaimedJob(syncRes.job, syncRes.download_url);
      }

      if (
        syncRes?.has_active_work ||
        openwa.getStatus() === 'qr_required' ||
        shouldUseBurstMode({
          nowMs: Date.now(),
          burstUntilMs,
          openwaStatus: openwa.getStatus(),
          hasActiveWork: Boolean(syncRes?.has_active_work),
        })
      ) {
        if (syncRes?.has_active_work || openwa.getStatus() === 'qr_required') {
          extendBurst('active_work');
          activeWork = true;
        }
      }

      return { ok: true, activeWork };
    } catch (err) {
      syncConfirmed = false;
      consecutiveErrors += 1;
      lastErrorStatus = typeof err?.status === 'number' ? err.status : null;
      const delayMs = computeBackoffDelayMs(lastErrorStatus, consecutiveErrors);
      console.warn(
        `[sync] Gagal sync ke ERP API (attempt=${consecutiveErrors}, backoff=${Math.round(delayMs / 1000)}s):`,
        err?.message || err,
      );
      return { ok: false, activeWork: false, backoffMs: delayMs };
    } finally {
      syncInFlight = false;
      if (syncQueued && !shuttingDown) {
        syncQueued = false;
        void triggerImmediateSync('queued');
      }
    }
  }

  async function tickScheduler() {
    if (shuttingDown) return;

    const nowMs = Date.now();
    const openwaStatus = openwa.getStatus();
    const inBurst = shouldUseBurstMode({
      nowMs,
      burstUntilMs,
      openwaStatus,
      hasActiveWork: false,
    });

    if (inBurst || nowMs - lastSyncAt >= idleSyncMs) {
      const res = await runUnifiedSync();
      if (!res.ok && res.backoffMs) {
        scheduleNextTick(res.backoffMs);
        return;
      }
      const stillBurst = shouldUseBurstMode({
        nowMs: Date.now(),
        burstUntilMs,
        openwaStatus: openwa.getStatus(),
        hasActiveWork: res.activeWork,
      });
      scheduleNextTick(stillBurst ? activePollMs : signalState.url ? doorbellPollMs : fallbackPollMs);
      return;
    }

    if (!signalState.url || signalState.expiresAtMs - nowMs <= signalRefreshMarginMs) {
      const res = await runUnifiedSync();
      if (!res.ok && res.backoffMs) {
        scheduleNextTick(res.backoffMs);
        return;
      }
      scheduleNextTick(signalState.url ? doorbellPollMs : fallbackPollMs);
      return;
    }

    try {
      const probe = await apiClient.checkSignal(signalState.url, {
        lastEtag: signalState.etag,
        lastSeq: signalState.seq,
      });
      if (probe.expired) {
        signalState.url = null;
        signalState.etag = null;
        signalState.seq = null;
        const res = await runUnifiedSync();
        if (!res.ok && res.backoffMs) {
          scheduleNextTick(res.backoffMs);
          return;
        }
        scheduleNextTick(activePollMs);
        return;
      }

      if (probe.ok) {
        signalState.etag = probe.etag;
        signalState.seq = probe.seq;
      }

      if (probe.changed) {
        extendBurst('s3_doorbell');
        const res = await runUnifiedSync();
        if (!res.ok && res.backoffMs) {
          scheduleNextTick(res.backoffMs);
          return;
        }
        scheduleNextTick(activePollMs);
        return;
      }

      scheduleNextTick(doorbellPollMs);
    } catch (err) {
      console.warn('[doorbell] Gagal memeriksa sinyal S3:', err?.message || err);
      scheduleNextTick(Math.max(doorbellPollMs, 30_000));
    }
  }

  function triggerImmediateSync(reason) {
    if (shuttingDown) return;
    extendBurst(reason);
    if (syncInFlight) {
      syncQueued = true;
      return;
    }
    if (schedulerTimer) {
      clearTimeout(schedulerTimer);
      schedulerTimer = null;
    }
    void tickScheduler();
  }

  if (enableOpenWa) {
    openwa = startOpenWaWorker({
      apiClient,
      sessionId: process.env.OPENWA_SESSION_ID || 'ekalliptus-printer',
      sessionPath: process.env.OPENWA_SESSION_PATH || './.openwa-session',
      chromePath: process.env.CHROME_PATH || '',
      headless: openwaHeadless,
      linkCode: openwaLinkPhone,
      onStateChange: () => {
        triggerImmediateSync('openwa_state');
      },
      onJobIngested: () => {
        triggerImmediateSync('openwa_ingest');
      },
    });
  }

  console.log(
    `[bridge] Smart Printer Bridge berjalan (dryRun=${isDryRunActive()}, openwa=${enableOpenWa ? 'enabled' : 'disabled'}, host=${effectiveHost || 'auto'}, standbySync=${Math.round(idleSyncMs / 3_600_000)}h, doorbell=${Math.round(doorbellPollMs / 1000)}s)`,
  );

  await tickScheduler();

  const shutdown = async () => {
    shuttingDown = true;
    if (schedulerTimer) {
      clearTimeout(schedulerTimer);
      schedulerTimer = null;
    }
    await openwa.close();
    process.exit(0);
  };
  process.on('SIGINT', shutdown);
  process.on('SIGTERM', shutdown);
}

const isEntrypoint =
  Boolean(process.argv[1]) && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);

if (isEntrypoint) {
  main().catch((err) => {
    console.error('[bridge fatal]', err);
    process.exit(1);
  });
}
