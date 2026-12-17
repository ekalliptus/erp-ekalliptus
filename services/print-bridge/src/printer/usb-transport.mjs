import { execFile } from 'node:child_process';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { parseIppResponse } from './ipp.mjs';

const execFileAsync = promisify(execFile);
const __dirname = path.dirname(fileURLToPath(import.meta.url));
const USB_WINUSB_PS1 = path.join(__dirname, 'usb-winusb.ps1');

async function runUsbPs1(action, reqPayload = null, { timeoutMs = 20000 } = {}) {
  const args = ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', USB_WINUSB_PS1, '-Action', action];
  let tempReqPath = null;
  try {
    if (reqPayload !== null) {
      const dir = await fs.mkdtemp(path.join(os.tmpdir(), 'ekp-usb-req-'));
      tempReqPath = path.join(dir, 'req.json');
      await fs.writeFile(tempReqPath, JSON.stringify(reqPayload), { encoding: 'utf8', mode: 0o600 });
      args.push('-RequestFile', tempReqPath);
    }
    const { stdout } = await execFileAsync('powershell', args, {
      timeout: timeoutMs,
      maxBuffer: 16 * 1024 * 1024,
      windowsHide: true,
    });
    const trimmed = String(stdout || '').trim();
    if (!trimmed) {
      throw new Error(`Script USB WinUSB (${action}) tidak menghasilkan output.`);
    }
    const lines = trimmed.split(/\r?\n/).filter(Boolean);
    return JSON.parse(lines[lines.length - 1]);
  } finally {
    if (tempReqPath) {
      await fs.rm(path.dirname(tempReqPath), { recursive: true, force: true }).catch(() => {});
    }
  }
}

export async function detectUsbPrinter() {
  if (process.platform !== 'win32') {
    return {
      connected: false,
      vid: '03F0',
      pid: '4454',
      device_name: null,
      port_name: null,
      spooler_queue: null,
      winusb_available: false,
      winusb_path: null,
    };
  }
  try {
    const raw = await runUsbPs1('detect', null, { timeoutMs: 8000 });
    return {
      connected: Boolean(raw.connected),
      vid: raw.vid || '03F0',
      pid: raw.pid || '4454',
      device_name: raw.device_name || 'HP Smart Tank 580-590 series',
      port_name: raw.port_name || null,
      spooler_queue: raw.spooler_queue || null,
      winusb_available: Boolean(raw.winusb_available),
      winusb_path: raw.winusb_path || null,
    };
  } catch (err) {
    return {
      connected: false,
      vid: '03F0',
      pid: '4454',
      device_name: null,
      port_name: null,
      spooler_queue: null,
      winusb_available: false,
      winusb_path: null,
      error: err?.message || 'Gagal memeriksa perangkat USB',
    };
  }
}

export async function usbHttpRequest({
  method = 'GET',
  path: reqPath = '/',
  headers = {},
  body = null,
  timeoutMs = 15000,
}) {
  if (process.platform !== 'win32') {
    throw new Error('Transport WinUSB hanya didukung pada host Windows.');
  }
  const bodyBuf =
    body === null || body === undefined
      ? Buffer.alloc(0)
      : Buffer.isBuffer(body)
        ? body
        : Buffer.from(typeof body === 'string' ? body : JSON.stringify(body), 'utf8');

  const raw = await runUsbPs1(
    'http',
    {
      method,
      path: reqPath,
      headers,
      bodyBase64: bodyBuf.length > 0 ? bodyBuf.toString('base64') : '',
      timeoutMs,
    },
    { timeoutMs: timeoutMs + 5000 },
  );

  const responseBuf = raw.bodyBase64 ? Buffer.from(raw.bodyBase64, 'base64') : Buffer.alloc(0);
  let data = null;
  if (responseBuf.length > 0) {
    try {
      data = JSON.parse(responseBuf.toString('utf8'));
    } catch {
      data = null;
    }
  }

  return {
    ok: Boolean(raw.ok),
    status: Number(raw.status || 0),
    headers: raw.headers || {},
    body: responseBuf,
    data,
    error: raw.error || '',
  };
}

export async function usbIppRequest({ payload, path: ippPath = '/ipp/print', timeoutMs = 45000 }) {
  const res = await usbHttpRequest({
    method: 'POST',
    path: ippPath,
    headers: {
      'Content-Type': 'application/ipp',
      'Content-Length': String(payload.length),
    },
    body: payload,
    timeoutMs,
  });
  if (!res.body || res.body.length < 8) {
    throw new Error(res.error || `IPP via USB gagal (HTTP ${res.status || 0}).`);
  }
  return { httpStatus: res.status || 200, ...parseIppResponse(res.body) };
}

export async function usbPrintSpoolerFallback({
  printerName = '',
  rawPages = [],
  widthPx = 2480,
  heightPx = 3508,
  colorMode = 'srgb',
  copies = 1,
  orientation = 'auto',
  jobName = 'Ekalliptus Print Job',
}) {
  if (process.platform !== 'win32') {
    throw new Error('Windows USB spooler fallback hanya didukung di Windows.');
  }
  if (!Array.isArray(rawPages) || rawPages.length === 0) {
    throw new Error('Tidak ada halaman raster untuk dikirim ke USB spooler.');
  }

  const pagesDir = await fs.mkdtemp(path.join(os.tmpdir(), 'ekp-usb-spool-'));
  try {
    for (let i = 0; i < rawPages.length; i += 1) {
      const pagePath = path.join(pagesDir, `page-${String(i + 1).padStart(4, '0')}.raw`);
      await fs.writeFile(pagePath, rawPages[i]);
    }
    const res = await runUsbPs1(
      'print_spooler',
      {
        printerName,
        renderedPagesDir: pagesDir,
        widthPx,
        heightPx,
        colorMode,
        copies,
        orientation,
        jobName,
      },
      { timeoutMs: 120000 },
    );
    if (!res.ok) {
      throw new Error(res.error || 'Gagal mencetak melalui antrean USB Windows.');
    }
    return res;
  } finally {
    await fs.rm(pagesDir, { recursive: true, force: true }).catch(() => {});
  }
}

export function buildConnectivityCapabilities({
  usb = null,
  wifi = null,
  wifiScan = null,
  maintenanceActions = null,
} = {}) {
  const usbConnected = Boolean(usb?.connected);
  const wifiConnected = Boolean(wifi?.connected);
  const transport =
    usbConnected && wifiConnected
      ? 'usb_and_wifi'
      : usbConnected
        ? 'usb_only'
        : wifiConnected
          ? 'wifi'
          : 'offline';

  const capabilities = {
    connection_transport: transport,
    usb: {
      connected: usbConnected,
      device_name: usb?.deviceName || usb?.device_name || null,
      port_name: usb?.portName || usb?.port_name || null,
      spooler_queue: usb?.spoolerQueue || usb?.spooler_queue || null,
      winusb_available: Boolean(usb?.winusbAvailable ?? usb?.winusb_available),
    },
    wifi: {
      connected: wifiConnected,
      ssid: wifi?.ssid || null,
      ip: wifi?.ip || null,
      signal_percent: wifi?.signalPercent ?? wifi?.signal_percent ?? null,
      networks: Array.isArray(wifiScan?.networks) ? wifiScan.networks : [],
      scanned_at: wifiScan?.scannedAt || wifiScan?.scanned_at || null,
    },
  };

  if (Array.isArray(maintenanceActions)) {
    capabilities.maintenance_actions = maintenanceActions;
  }

  return capabilities;
}

export function resolveEffectivePrinterState({ wifiProbe, usb, usbAttributes = null } = {}) {
  if (wifiProbe?.online && wifiProbe?.printer?.stateText) {
    return wifiProbe.printer.stateText;
  }
  if (usb?.connected) {
    return usbAttributes?.stateText || 'idle';
  }
  return 'unreachable';
}

export async function dispatchPrintWithFallback({
  dryRun = false,
  wifiAvailable = false,
  usbAvailable = false,
  printWifi,
  printUsbIpp,
  printUsbSpooler,
}) {
  let lastWifiErr = null;
  if (wifiAvailable && typeof printWifi === 'function') {
    try {
      const res = await printWifi();
      return { ...res, transport: 'wifi_ipp' };
    } catch (err) {
      lastWifiErr = err;
    }
  }

  let lastUsbErr = null;
  if (usbAvailable && typeof printUsbIpp === 'function') {
    try {
      const res = await printUsbIpp();
      return { ...res, transport: 'usb_ipp' };
    } catch (err) {
      lastUsbErr = err;
    }
  }

  if (!dryRun && usbAvailable && typeof printUsbSpooler === 'function') {
    try {
      const res = await printUsbSpooler();
      return { ...res, transport: 'usb_spooler' };
    } catch (err) {
      lastUsbErr = err;
    }
  }

  throw (
    lastUsbErr ||
    lastWifiErr ||
    new Error('Printer HP Smart Tank 583 tidak terjangkau lewat Wi-Fi maupun USB.')
  );
}
