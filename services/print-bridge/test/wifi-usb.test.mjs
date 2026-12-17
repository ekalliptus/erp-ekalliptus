import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  buildConnectivityCapabilities,
  dispatchPrintWithFallback,
  resolveEffectivePrinterState,
} from '../src/printer/usb-transport.mjs';
import {
  buildHpWirelessConfigPayload,
  configurePrinterWifi,
  parseWifiScanOutput,
  sanitizeWifiError,
} from '../src/printer/wifi-setup.mjs';

describe('USB & Wi-Fi connectivity capabilities mapping', () => {
  it('maps USB and Wi-Fi states into accurate transport metadata and printable printer_state', () => {
    const usbOnly = buildConnectivityCapabilities({
      usb: { connected: true, deviceName: 'HP Smart Tank 580-590 series', portName: 'USB001' },
      wifi: { connected: false, ssid: null, ip: null },
      maintenanceActions: ['clean_1'],
    });
    assert.equal(usbOnly.connection_transport, 'usb_only');
    assert.equal(usbOnly.usb.connected, true);
    assert.equal(usbOnly.usb.port_name, 'USB001');
    assert.equal(usbOnly.wifi.connected, false);
    assert.equal(resolveEffectivePrinterState({ wifiProbe: { online: false }, usb: { connected: true } }), 'idle');

    const dual = buildConnectivityCapabilities({
      usb: { connected: true, deviceName: 'HP Smart Tank 580-590 series', portName: 'USB001' },
      wifi: { connected: true, ssid: 'Kalliptus-2.4G', ip: '172.17.47.174', signalPercent: 86 },
      maintenanceActions: ['clean_1'],
    });
    assert.equal(dual.connection_transport, 'usb_and_wifi');
    assert.equal(dual.wifi.ssid, 'Kalliptus-2.4G');

    const wifiOnly = buildConnectivityCapabilities({
      usb: { connected: false },
      wifi: { connected: true, ssid: 'Kalliptus-2.4G', ip: '172.17.47.174' },
    });
    assert.equal(wifiOnly.connection_transport, 'wifi');

    const offline = buildConnectivityCapabilities({
      usb: { connected: false },
      wifi: { connected: false },
    });
    assert.equal(offline.connection_transport, 'offline');
    assert.equal(resolveEffectivePrinterState({ wifiProbe: { online: false }, usb: { connected: false } }), 'unreachable');
  });
});

describe('Wi-Fi scan parsing & HP CDM provisioning payload', () => {
  it('parses netsh wlan & HP CDM scan output, dedupes SSIDs, and flags 5 GHz incompatibility', () => {
    const netshSample = `
Interface name : Wi-Fi
There are 3 networks currently visible.

SSID 1 : Ekalliptus_5G
    Network type            : Infrastructure
    Authentication          : WPA2-Personal
    Encryption              : CCMP
    BSSID 1                 : 10:20:30:40:50:61
         Signal             : 95%
         Channel            : 149

SSID 2 : Kalliptus-2.4G
    Network type            : Infrastructure
    Authentication          : WPA2-Personal
    Encryption              : CCMP
    BSSID 1                 : 10:20:30:40:50:62
         Signal             : 62%
         Channel            : 6
    BSSID 2                 : 10:20:30:40:50:63
         Signal             : 84%
         Channel            : 11

SSID 3 : TamuTerbuka
    Network type            : Infrastructure
    Authentication          : Open
    Encryption              : None
    BSSID 1                 : 10:20:30:40:50:64
         Signal             : 50%
         Channel            : 1
`;
    const networks = parseWifiScanOutput({ netshOutput: netshSample });
    assert.equal(networks.length, 3);
    // 2.4 GHz supported networks should sort ahead of 5 GHz-only networks.
    assert.equal(networks[0].ssid, 'Kalliptus-2.4G');
    assert.equal(networks[0].signal_percent, 84);
    assert.equal(networks[0].band_supported, true);
    assert.equal(networks[0].security, 'wpa2');

    assert.equal(networks[1].ssid, 'TamuTerbuka');
    assert.equal(networks[1].security, 'open');
    assert.equal(networks[1].band_supported, true);

    assert.equal(networks[2].ssid, 'Ekalliptus_5G');
    assert.equal(networks[2].band_supported, false);
  });

  it('builds HP wirelessConfig payloads for WPA2 and Open networks and never leaks credentials', async () => {
    const wpa2Payload = buildHpWirelessConfigPayload({
      ssid: 'Kalliptus-2.4G',
      password: 'RahasiaWifi2026',
      securityMode: 'wpa2',
    });
    assert.equal(wpa2Payload.preferredProfile, 'wlanProfile1');
    assert.deepEqual(wpa2Payload.wlanProfile1, {
      activeProfile: 'true',
      ssid: 'Kalliptus-2.4G',
      authenticationMode: 'wpaPersonal',
      encryptionType: 'aesOrTkip',
      wpaVersionPreference: 'wpa2',
      passPhrase: 'RahasiaWifi2026',
    });

    const openPayload = buildHpWirelessConfigPayload({
      ssid: 'TamuTerbuka',
      securityMode: 'open',
    });
    assert.equal(openPayload.wlanProfile1.authenticationMode, 'open');
    assert.equal(openPayload.wlanProfile1.encryptionType, 'none');
    assert.equal('passPhrase' in openPayload.wlanProfile1, false);

    // Mock transport configurePrinterWifi: checks Authorization Basic only when PIN given and verifies no secret leak.
    const seen = [];
    const transport = async ({ method, path, headers, body }) => {
      seen.push({ method, path, headers, body });
      if (path === '/cdm/ioConfig/v2/wirelessConfig' && method === 'PATCH') {
        return { ok: true, status: 204, data: null };
      }
      if (path === '/cdm/ioConfig/v2/adapterConfigs/wifi0' && method === 'GET') {
        return {
          ok: true,
          status: 200,
          data: {
            connectionState: 'connected',
            ipv4: { address: { ip: '172.17.47.188' } },
            wifiStationConfig: {
              wirelessNetwork: { ssid: 'Kalliptus-2.4G' },
            },
          },
        };
      }
      return { ok: false, status: 404, data: null };
    };

    const result = await configurePrinterWifi({
      transport,
      ssid: 'Kalliptus-2.4G',
      password: 'SecretWifiValue99',
      securityMode: 'wpa2',
      printerPin: '87654321',
      pollAttempts: 1,
      pollIntervalMs: 0,
    });
    assert.equal(result.ok, true);
    assert.equal(result.ip, '172.17.47.188');
    assert.ok(!JSON.stringify(result).includes('SecretWifiValue99'));
    assert.ok(!JSON.stringify(result).includes('87654321'));
    assert.equal(
      seen[0].headers.Authorization,
      `Basic ${Buffer.from('admin:87654321').toString('base64')}`,
    );

    // 401 returns PIN hint without leaking secrets.
    const sanitized = sanitizeWifiError(
      new Error('HTTP 401 Unauthorized for SecretWifiValue99 / 87654321'),
      ['SecretWifiValue99', '87654321'],
    );
    assert.ok(!sanitized.includes('SecretWifiValue99'));
    assert.ok(!sanitized.includes('87654321'));
  });
});

describe('USB fallback printing transport', () => {
  it('tries Wi-Fi IPP first, falls back to USB IPP, then USB spooler, respecting dryRun', async () => {
    const order = [];
    const viaUsbIpp = await dispatchPrintWithFallback({
      dryRun: false,
      wifiAvailable: true,
      usbAvailable: true,
      printWifi: async () => {
        order.push('wifi');
        throw new Error('connect ETIMEDOUT');
      },
      printUsbIpp: async () => {
        order.push('usb_ipp');
        return { ippJobId: 77, state: 'completed' };
      },
      printUsbSpooler: async () => {
        order.push('usb_spooler');
        return { ok: true };
      },
    });
    assert.deepEqual(order, ['wifi', 'usb_ipp']);
    assert.equal(viaUsbIpp.transport, 'usb_ipp');
    assert.equal(viaUsbIpp.ippJobId, 77);

    const order2 = [];
    const viaSpooler = await dispatchPrintWithFallback({
      dryRun: false,
      wifiAvailable: false,
      usbAvailable: true,
      printWifi: async () => {
        order2.push('wifi');
        throw new Error('offline');
      },
      printUsbIpp: async () => {
        order2.push('usb_ipp');
        throw new Error('WinUSB pipe busy');
      },
      printUsbSpooler: async () => {
        order2.push('usb_spooler');
        return { ok: true };
      },
    });
    assert.deepEqual(order2, ['usb_ipp', 'usb_spooler']);
    assert.equal(viaSpooler.transport, 'usb_spooler');

    const dryOrder = [];
    const dryRes = await dispatchPrintWithFallback({
      dryRun: true,
      wifiAvailable: false,
      usbAvailable: true,
      printWifi: async () => {
        dryOrder.push('wifi');
      },
      printUsbIpp: async () => {
        dryOrder.push('usb_ipp');
        return { ippJobId: null, validated: true };
      },
      printUsbSpooler: async () => {
        dryOrder.push('usb_spooler');
        return { ok: true };
      },
    });
    assert.deepEqual(dryOrder, ['usb_ipp']);
    assert.equal(dryRes.transport, 'usb_ipp');
  });
});
