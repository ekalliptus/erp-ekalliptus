import { execFile } from 'node:child_process';
import http from 'node:http';
import https from 'node:https';
import { promisify } from 'node:util';
import { usbHttpRequest } from './usb-transport.mjs';

const execFileAsync = promisify(execFile);

export function sanitizeWifiError(errOrText, secrets = []) {
  let msg = errOrText instanceof Error ? errOrText.message : String(errOrText || '');
  for (const s of secrets) {
    if (typeof s === 'string' && s.trim().length > 0) {
      msg = msg.split(s).join('[REDACTED]');
      msg = msg.split(s.trim()).join('[REDACTED]');
    }
  }
  return msg;
}

function bandFromChannel(channel) {
  const ch = Number(channel);
  if (!Number.isFinite(ch) || ch <= 0) return { band: '2.4ghz', supported: true };
  if (ch <= 14) return { band: '2.4ghz', supported: true };
  return { band: '5ghz', supported: false };
}

function parseNetshNetworks(netshOutput) {
  if (!netshOutput || typeof netshOutput !== 'string') return [];
  const networks = [];
  const blocks = netshOutput.split(/\r?\n(?=SSID\s+\d+\s*:)/i);

  for (const block of blocks) {
    const ssidMatch = block.match(/^SSID\s+\d+\s*:\s*(.*)$/im);
    if (!ssidMatch) continue;
    const ssid = ssidMatch[1].trim();
    if (!ssid) continue;

    const authMatch = block.match(/^\s*Authentication\s*:\s*(.+)$/im);
    const encMatch = block.match(/^\s*Encryption\s*:\s*(.+)$/im);
    const authRaw = (authMatch?.[1] || '').trim().toLowerCase();
    const encRaw = (encMatch?.[1] || '').trim().toLowerCase();

    let security = 'wpa2';
    if (authRaw.includes('open') || encRaw === 'none') {
      security = 'open';
    } else if (authRaw.includes('wpa3')) {
      security = 'wpa2';
    } else if (authRaw.includes('wpa') && !authRaw.includes('wpa2')) {
      security = 'wpa';
    }

    const signals = [...block.matchAll(/^\s*Signal\s*:\s*(\d+)%/gim)].map((m) => Number(m[1]));
    const channels = [...block.matchAll(/^\s*Channel\s*:\s*(\d+)/gim)].map((m) => Number(m[1]));

    let bestSignal = signals.length > 0 ? Math.max(...signals) : 0;
    let supported = channels.some((ch) => ch >= 1 && ch <= 14);
    let band = supported ? '2.4ghz' : channels.length > 0 ? '5ghz' : '2.4ghz';

    // Pair BSSID signal with 2.4 GHz channel when a dual-band AP shares the same SSID.
    if (signals.length > 0 && signals.length === channels.length) {
      let best24 = -1;
      for (let i = 0; i < channels.length; i += 1) {
        if (channels[i] >= 1 && channels[i] <= 14 && signals[i] > best24) {
          best24 = signals[i];
        }
      }
      if (best24 >= 0) {
        supported = true;
        band = '2.4ghz';
        bestSignal = best24;
      }
    }

    networks.push({
      ssid,
      signal_percent: bestSignal,
      security,
      band,
      band_supported: supported,
    });
  }
  return networks;
}

function parseHpCdmWifiScan(cdmScan) {
  if (!cdmScan || typeof cdmScan !== 'object') return [];
  const rawList =
    cdmScan.wifiNetworks ||
    cdmScan.networks ||
    cdmScan.scanResults ||
    cdmScan.wirelessNetworks ||
    [];
  if (!Array.isArray(rawList)) return [];

  const list = [];
  for (const item of rawList) {
    const ssid = String(item?.ssid || item?.wirelessNetwork?.ssid || '').trim();
    if (!ssid) continue;
    const rawSig = item?.signalStrength?.signalStrength ?? item?.signalPercent ?? item?.signal ?? 0;
    const dbm = Number(item?.signalStrength?.dBm);
    let signalPercent = Number(rawSig) || 0;
    if (signalPercent <= 5 && signalPercent > 0) {
      signalPercent = signalPercent * 20;
    } else if (signalPercent === 0 && Number.isFinite(dbm) && dbm < 0) {
      signalPercent = Math.max(5, Math.min(100, Math.round(2 * (dbm + 100))));
    }
    const ch = item?.channel ?? item?.wirelessNetwork?.channel ?? 0;
    const bandInfo = item?.band === 'band5Ghz' ? { band: '5ghz', supported: false } : bandFromChannel(ch);
    const auth = String(item?.authenticationMode || item?.wirelessNetwork?.authenticationMode || 'wpaPersonal').toLowerCase();
    const security = auth === 'open' || auth === 'none' ? 'open' : 'wpa2';

    list.push({
      ssid,
      signal_percent: Math.max(0, Math.min(100, signalPercent)),
      security,
      band: bandInfo.band,
      band_supported: bandInfo.supported,
    });
  }
  return list;
}

export function parseWifiScanOutput({ cdmScan = null, netshOutput = '' } = {}) {
  const merged = [...parseHpCdmWifiScan(cdmScan), ...parseNetshNetworks(netshOutput)];
  const bySsid = new Map();

  for (const net of merged) {
    const prev = bySsid.get(net.ssid);
    if (!prev) {
      bySsid.set(net.ssid, { ...net });
      continue;
    }
    if (net.band_supported && !prev.band_supported) {
      bySsid.set(net.ssid, { ...net, signal_percent: Math.max(net.signal_percent, prev.signal_percent) });
    } else if (net.band_supported === prev.band_supported && net.signal_percent > prev.signal_percent) {
      bySsid.set(net.ssid, { ...net });
    }
  }

  return [...bySsid.values()].sort((a, b) => {
    if (a.band_supported !== b.band_supported) return a.band_supported ? -1 : 1;
    if (b.signal_percent !== a.signal_percent) return b.signal_percent - a.signal_percent;
    return a.ssid.localeCompare(b.ssid);
  });
}

export function buildHpWirelessConfigPayload({ ssid, password = '', securityMode = 'wpa2' }) {
  const cleanSsid = String(ssid || '').trim();
  const mode = String(securityMode || 'wpa2').toLowerCase();
  const isOpen = mode === 'open' || !password;

  const wlanProfile1 = isOpen
    ? {
        activeProfile: 'true',
        ssid: cleanSsid,
        authenticationMode: 'open',
        encryptionType: 'none',
      }
    : {
        activeProfile: 'true',
        ssid: cleanSsid,
        authenticationMode: 'wpaPersonal',
        encryptionType: 'aesOrTkip',
        wpaVersionPreference: mode === 'wpa' ? 'wpa' : 'wpa2',
        passPhrase: String(password),
      };

  return {
    band: 'band2pt4Ghz',
    preferredProfile: 'wlanProfile1',
    version: '2.0.0',
    wlanProfile1,
  };
}

function wifiHostHttpRequest(host, { method = 'GET', path: reqPath = '/', headers = {}, body = null, timeoutMs = 8000 }) {
  return new Promise((resolve) => {
    const bodyBuf =
      body === null || body === undefined
        ? null
        : Buffer.isBuffer(body)
          ? body
          : Buffer.from(typeof body === 'string' ? body : JSON.stringify(body), 'utf8');

    const tryProto = (mod, port) =>
      new Promise((resProto, rejProto) => {
        const req = mod.request(
          {
            host,
            port,
            path: reqPath,
            method,
            headers: {
              ...(bodyBuf ? { 'Content-Type': 'application/json', 'Content-Length': String(bodyBuf.length) } : {}),
              ...headers,
            },
            rejectUnauthorized: false,
            timeout: timeoutMs,
          },
          (res) => {
            const chunks = [];
            res.on('data', (c) => chunks.push(c));
            res.on('end', () => {
              const rawBuf = Buffer.concat(chunks);
              let data = null;
              try {
                data = JSON.parse(rawBuf.toString('utf8'));
              } catch {
                data = null;
              }
              resProto({
                ok: (res.statusCode || 0) >= 200 && (res.statusCode || 0) < 400,
                status: res.statusCode || 0,
                headers: res.headers || {},
                body: rawBuf,
                data,
              });
            });
          },
        );
        req.on('timeout', () => req.destroy(new Error('timeout')));
        req.on('error', rejProto);
        if (bodyBuf) req.write(bodyBuf);
        req.end();
      });

    tryProto(https, 443)
      .catch(() => tryProto(http, 80))
      .then(resolve)
      .catch((err) => resolve({ ok: false, status: 0, headers: {}, body: Buffer.alloc(0), data: null, error: err?.message }));
  });
}

function createCdmTransport({ usbConnected = false, wifiHost = null, customTransport = null }) {
  if (typeof customTransport === 'function') {
    return customTransport;
  }
  return async ({ method, path: reqPath, headers = {}, body = null, timeoutMs = 12000 }) => {
    const jsonHeaders = body
      ? { 'Content-Type': 'application/json', ...headers }
      : { ...headers };
    if (usbConnected) {
      try {
        return await usbHttpRequest({
          method,
          path: reqPath,
          headers: jsonHeaders,
          body: body ? JSON.stringify(body) : null,
          timeoutMs,
        });
      } catch (err) {
        if (!wifiHost) {
          return { ok: false, status: 0, headers: {}, data: null, error: err?.message || 'USB HTTP gagal' };
        }
      }
    }
    if (wifiHost) {
      return wifiHostHttpRequest(wifiHost, { method, path: reqPath, headers: jsonHeaders, body, timeoutMs });
    }
    return { ok: false, status: 0, headers: {}, data: null, error: 'Printer tidak terhubung melalui USB maupun Wi-Fi.' };
  };
}

export async function readPrinterWifiStatus({ usbConnected = false, wifiHost = null, transport = null } = {}) {
  const send = createCdmTransport({ usbConnected, wifiHost, customTransport: transport });
  const res = await send({ method: 'GET', path: '/cdm/ioConfig/v2/adapterConfigs/wifi0', timeoutMs: 5000 });
  if (!res?.ok || !res.data) {
    return { connected: false, ssid: null, ip: wifiHost || null, signalPercent: null };
  }
  const connState = String(res.data.connectionState || res.data.wifiStationConfig?.associationState || '').toLowerCase();
  const connected = connState === 'connected' || connState === 'associated';
  const ip = res.data.ipv4?.address?.ip || wifiHost || null;
  const ssid = res.data.wifiStationConfig?.wirelessNetwork?.ssid || null;
  const rawSig = res.data.wifiStationConfig?.wirelessNetwork?.signalStrength?.signalStrength;
  const signalPercent = Number.isFinite(Number(rawSig))
    ? Number(rawSig) <= 5
      ? Number(rawSig) * 20
      : Number(rawSig)
    : null;
  return { connected, ssid, ip, signalPercent };
}

export async function scanNearbyWifi({
  usbConnected = false,
  wifiHost = null,
  transport = null,
  runNetsh = null,
} = {}) {
  const send = createCdmTransport({ usbConnected, wifiHost, customTransport: transport });
  let cdmScan = null;

  try {
    const patchRes = await send({
      method: 'PATCH',
      path: '/cdm/ioConfig/v2/wifiScan',
      body: { scanType: 'directed' },
      timeoutMs: 8000,
    });
    if (patchRes?.status === 200 && patchRes.data) {
      cdmScan = patchRes.data;
    } else {
      const getRes = await send({ method: 'GET', path: '/cdm/ioConfig/v2/wifiScan', timeoutMs: 6000 });
      if (getRes?.ok && getRes.data) {
        cdmScan = getRes.data;
      }
    }
  } catch {
    cdmScan = null;
  }

  let netshOutput = '';
  if (typeof runNetsh === 'function') {
    netshOutput = await runNetsh().catch(() => '');
  } else if (process.platform === 'win32') {
    try {
      const { stdout } = await execFileAsync('netsh', ['wlan', 'show', 'networks', 'mode=bssid'], {
        timeout: 8000,
        windowsHide: true,
      });
      netshOutput = String(stdout || '');
    } catch {
      netshOutput = '';
    }
  }

  const networks = parseWifiScanOutput({ cdmScan, netshOutput });
  return {
    networks,
    scannedAt: new Date().toISOString(),
  };
}

export async function configurePrinterWifi({
  usbConnected = false,
  wifiHost = null,
  transport = null,
  ssid,
  password = '',
  securityMode = 'wpa2',
  printerPin = '',
  pollAttempts = 8,
  pollIntervalMs = 2000,
} = {}) {
  const cleanSsid = String(ssid || '').trim();
  if (!cleanSsid) {
    throw new Error('Nama Wi-Fi (SSID) wajib diisi.');
  }

  const send = createCdmTransport({ usbConnected, wifiHost, customTransport: transport });
  const payload = buildHpWirelessConfigPayload({ ssid: cleanSsid, password, securityMode });
  const headers = {};
  const cleanPin = String(printerPin || '').trim();
  if (cleanPin) {
    headers.Authorization = `Basic ${Buffer.from(`admin:${cleanPin}`, 'utf8').toString('base64')}`;
  }

  const secrets = [password, printerPin, cleanPin];
  let writeRes = await send({
    method: 'PATCH',
    path: '/cdm/ioConfig/v2/wirelessConfig',
    headers,
    body: payload,
    timeoutMs: 12000,
  });

  if (writeRes?.status === 405) {
    writeRes = await send({
      method: 'PUT',
      path: '/cdm/ioConfig/v2/wirelessConfig',
      headers,
      body: payload,
      timeoutMs: 12000,
    });
  }

  if (writeRes?.status === 401 || writeRes?.status === 403) {
    return {
      ok: false,
      ssid: cleanSsid,
      ip: null,
      message: 'Printer meminta PIN Admin 8 digit (tertera di stiker pintu tinta printer). Isi kolom PIN Admin lalu coba lagi.',
    };
  }

  if (!writeRes?.ok) {
    const reason = sanitizeWifiError(writeRes?.error || `HTTP ${writeRes?.status || 0}`, secrets);
    return {
      ok: false,
      ssid: cleanSsid,
      ip: null,
      message: `Gagal menyimpan pengaturan Wi-Fi ke printer (${reason}). Pastikan printer mendukung jaringan 2.4 GHz dan kabel USB terpasang.`,
    };
  }

  let acquiredIp = null;
  let connectedSsid = cleanSsid;
  for (let i = 0; i < Math.max(1, pollAttempts); i += 1) {
    if (pollIntervalMs > 0) {
      await new Promise((r) => setTimeout(r, pollIntervalMs));
    }
    const statusRes = await send({
      method: 'GET',
      path: '/cdm/ioConfig/v2/adapterConfigs/wifi0',
      timeoutMs: 5000,
    });
    const state = String(statusRes?.data?.connectionState || '').toLowerCase();
    const ip = statusRes?.data?.ipv4?.address?.ip || null;
    const activeSsid = statusRes?.data?.wifiStationConfig?.wirelessNetwork?.ssid || cleanSsid;
    if ((state === 'connected' || Boolean(ip)) && activeSsid === cleanSsid) {
      acquiredIp = ip;
      connectedSsid = activeSsid;
      if (acquiredIp) break;
    }
  }

  return {
    ok: true,
    ssid: connectedSsid,
    ip: acquiredIp,
    message: acquiredIp
      ? `Printer terhubung ke Wi-Fi "${connectedSsid}" (IP: ${acquiredIp}).`
      : `Konfigurasi Wi-Fi "${cleanSsid}" dikirim ke printer. Menunggu printer mendapat IP dari router.`,
  };
}
