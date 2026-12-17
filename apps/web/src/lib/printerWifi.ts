import type { BadgeTone } from '../components/statusBadge.ts';

export type PrinterTransportMode = 'usb_and_wifi' | 'usb_only' | 'wifi' | 'offline';
export type WifiSecurityMode = 'wpa2' | 'wpa' | 'open';

export interface PrinterWifiNetwork {
  ssid: string;
  signalPercent: number;
  security: WifiSecurityMode | string;
  band: string;
  bandSupported: boolean;
}

export interface PrinterConnectivity {
  transport: PrinterTransportMode;
  usbConnected: boolean;
  usbDeviceName: string | null;
  usbPortName: string | null;
  spoolerQueue: string | null;
  winusbAvailable: boolean;
  wifiConnected: boolean;
  wifiSsid: string | null;
  wifiIp: string | null;
  wifiSignalPercent: number | null;
  wifiScannedAt: string | null;
  wifiNetworks: PrinterWifiNetwork[];
}

export interface TransportBadgeMeta {
  tone: BadgeTone;
  label: string;
}

export interface WifiProvisionInput {
  ssid: string;
  password?: string | null;
  securityMode?: WifiSecurityMode;
  printerPin?: string | null;
}

function asRecord(value: unknown): Record<string, unknown> | null {
  return value && typeof value === 'object' && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

function cleanText(value: unknown): string | null {
  if (typeof value !== 'string') return null;
  const trimmed = value.trim();
  return trimmed.length > 0 ? trimmed : null;
}

export function extractPrinterConnectivity(
  capabilities: Record<string, unknown> | null | undefined,
): PrinterConnectivity {
  const caps = asRecord(capabilities);
  const usbObj = asRecord(caps?.usb);
  const wifiObj = asRecord(caps?.wifi);

  const usbConnected = Boolean(usbObj?.connected);
  const wifiConnected = Boolean(wifiObj?.connected);
  const rawTransport = cleanText(caps?.connection_transport);

  let transport: PrinterTransportMode;
  if (
    rawTransport === 'usb_and_wifi' ||
    rawTransport === 'usb_only' ||
    rawTransport === 'wifi' ||
    rawTransport === 'offline'
  ) {
    transport = rawTransport;
  } else if (usbConnected && wifiConnected) {
    transport = 'usb_and_wifi';
  } else if (usbConnected) {
    transport = 'usb_only';
  } else if (wifiConnected) {
    transport = 'wifi';
  } else {
    transport = 'offline';
  }

  const rawNetworks = Array.isArray(wifiObj?.networks) ? wifiObj.networks : [];
  const networks: PrinterWifiNetwork[] = [];
  for (const item of rawNetworks) {
    const rec = asRecord(item);
    const ssid = cleanText(rec?.ssid);
    if (!ssid) continue;
    const rawSignal = Number(rec?.signal_percent ?? rec?.signalPercent ?? 0);
    const band = cleanText(rec?.band) || '2.4ghz';
    const bandSupported =
      typeof rec?.band_supported === 'boolean'
        ? rec.band_supported
        : typeof rec?.bandSupported === 'boolean'
          ? rec.bandSupported
          : band !== '5ghz';

    networks.push({
      ssid,
      signalPercent: Number.isFinite(rawSignal) ? Math.max(0, Math.min(100, rawSignal)) : 0,
      security: cleanText(rec?.security) || 'wpa2',
      band,
      bandSupported,
    });
  }

  networks.sort((a, b) => {
    if (a.bandSupported !== b.bandSupported) return a.bandSupported ? -1 : 1;
    if (b.signalPercent !== a.signalPercent) return b.signalPercent - a.signalPercent;
    return a.ssid.localeCompare(b.ssid);
  });

  const rawWifiSig = Number(wifiObj?.signal_percent ?? wifiObj?.signalPercent);

  return {
    transport,
    usbConnected,
    usbDeviceName: cleanText(usbObj?.device_name) || cleanText(usbObj?.deviceName),
    usbPortName: cleanText(usbObj?.port_name) || cleanText(usbObj?.portName),
    spoolerQueue: cleanText(usbObj?.spooler_queue) || cleanText(usbObj?.spoolerQueue),
    winusbAvailable: Boolean(usbObj?.winusb_available ?? usbObj?.winusbAvailable),
    wifiConnected,
    wifiSsid: cleanText(wifiObj?.ssid),
    wifiIp: cleanText(wifiObj?.ip),
    wifiSignalPercent: Number.isFinite(rawWifiSig) ? rawWifiSig : null,
    wifiScannedAt: cleanText(wifiObj?.scanned_at) || cleanText(wifiObj?.scannedAt),
    wifiNetworks: networks,
  };
}

export function getTransportBadgeMeta(conn: PrinterConnectivity): TransportBadgeMeta {
  switch (conn.transport) {
    case 'usb_and_wifi':
      return { tone: 'success', label: 'USB + Wi-Fi' };
    case 'usb_only':
      return { tone: 'warning', label: 'USB Saja (Wi-Fi Offline)' };
    case 'wifi':
      return { tone: 'info', label: 'Wi-Fi' };
    case 'offline':
    default:
      return { tone: 'neutral', label: 'Offline' };
  }
}

export function validateWifiProvisionInput({
  ssid,
  password = '',
  securityMode = 'wpa2',
  printerPin = '',
}: WifiProvisionInput): string | null {
  const cleanSsid = String(ssid || '').trim();
  const ssidByteLen = new TextEncoder().encode(cleanSsid).length;
  if (!cleanSsid || ssidByteLen > 32) {
    return 'Nama Wi-Fi (SSID) wajib diisi (1-32 karakter).';
  }

  const cleanPassword = String(password ?? '').trim();
  if (securityMode === 'open') {
    if (cleanPassword.length > 0) {
      return 'Wi-Fi terbuka tidak menggunakan kata sandi.';
    }
  } else {
    if (cleanPassword.length < 8 || cleanPassword.length > 63) {
      return 'Kata sandi Wi-Fi harus 8 sampai 63 karakter.';
    }
  }

  const cleanPin = String(printerPin ?? '').trim();
  if (cleanPin.length > 0 && (cleanPin.length < 4 || cleanPin.length > 32)) {
    return 'PIN admin printer harus 4 sampai 32 karakter.';
  }

  return null;
}
