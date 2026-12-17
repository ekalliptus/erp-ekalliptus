import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  extractPrinterConnectivity,
  getTransportBadgeMeta,
  validateWifiProvisionInput,
} from './printerWifi.ts';

describe('printerWifi connectivity & validation helpers', () => {
  it('extracts USB and Wi-Fi connectivity states and sorts 2.4 GHz networks first', () => {
    const conn = extractPrinterConnectivity({
      connection_transport: 'usb_only',
      usb: {
        connected: true,
        device_name: 'HP Smart Tank 580-590 series',
        port_name: 'USB001',
        winusb_available: true,
      },
      wifi: {
        connected: false,
        ssid: null,
        ip: null,
        scanned_at: '2026-12-17T10:00:00Z',
        networks: [
          { ssid: 'Studio_5G', signal_percent: 96, security: 'wpa2', band: '5ghz', band_supported: false },
          { ssid: 'Toko_24G', signal_percent: 82, security: 'wpa2', band: '2.4ghz', band_supported: true },
          { ssid: 'Tamu_Open', signal_percent: 60, security: 'open', band: '2.4ghz', band_supported: true },
        ],
      },
    });

    assert.equal(conn.transport, 'usb_only');
    assert.equal(conn.usbConnected, true);
    assert.equal(conn.usbPortName, 'USB001');
    assert.equal(conn.winusbAvailable, true);
    assert.equal(conn.wifiConnected, false);
    assert.equal(conn.wifiNetworks.length, 3);
    assert.equal(conn.wifiNetworks[0].ssid, 'Toko_24G');
    assert.equal(conn.wifiNetworks[2].ssid, 'Studio_5G');
    assert.equal(conn.wifiNetworks[2].bandSupported, false);

    assert.deepEqual(getTransportBadgeMeta(conn), {
      tone: 'warning',
      label: 'USB Saja (Wi-Fi Offline)',
    });
  });

  it('infers fallback transport states honestly when connection_transport is omitted', () => {
    const dual = extractPrinterConnectivity({
      usb: { connected: true },
      wifi: { connected: true, ssid: 'Ekalliptus', ip: '172.17.47.174' },
    });
    assert.equal(dual.transport, 'usb_and_wifi');
    assert.equal(dual.wifiSsid, 'Ekalliptus');
    assert.deepEqual(getTransportBadgeMeta(dual), { tone: 'success', label: 'USB + Wi-Fi' });

    const wifiOnly = extractPrinterConnectivity({
      usb: { connected: false },
      wifi: { connected: true, ssid: 'Ekalliptus' },
    });
    assert.equal(wifiOnly.transport, 'wifi');
    assert.deepEqual(getTransportBadgeMeta(wifiOnly), { tone: 'info', label: 'Wi-Fi' });

    const offline = extractPrinterConnectivity(null);
    assert.equal(offline.transport, 'offline');
    assert.deepEqual(getTransportBadgeMeta(offline), { tone: 'neutral', label: 'Offline' });
  });

  it('validates SSID, WPA2/Open password rules, and optional printer admin PIN cleanly', () => {
    assert.match(
      validateWifiProvisionInput({ ssid: '   ', password: 'Password123', securityMode: 'wpa2' }) || '',
      /SSID/i,
    );
    assert.match(
      validateWifiProvisionInput({ ssid: 'x'.repeat(33), password: 'Password123', securityMode: 'wpa2' }) || '',
      /32/,
    );
    assert.match(
      validateWifiProvisionInput({ ssid: 'TokoWiFi', password: 'short', securityMode: 'wpa2' }) || '',
      /8 sampai 63/,
    );
    assert.match(
      validateWifiProvisionInput({
        ssid: 'TokoWiFi',
        password: 'Password123',
        securityMode: 'wpa2',
        printerPin: '12',
      }) || '',
      /PIN/i,
    );

    assert.equal(
      validateWifiProvisionInput({ ssid: 'TokoWiFi', password: 'Password123', securityMode: 'wpa2', printerPin: '12345678' }),
      null,
    );
    assert.equal(
      validateWifiProvisionInput({ ssid: 'TamuTerbuka', password: '', securityMode: 'open', printerPin: '' }),
      null,
    );
  });
});
