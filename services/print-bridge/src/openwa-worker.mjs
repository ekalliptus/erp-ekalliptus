import fs from 'node:fs/promises';
import path from 'node:path';
import { countDocumentPages } from './doc-inspect.mjs';
import { classifyIncomingMessage, MAX_PRINT_FILE_BYTES } from './message-filter.mjs';
import { createWaPrintSessionManager, formatRupiah } from './wa-print-session.mjs';

async function resolveChromeExe(preferredPath) {
  const candidates = [
    preferredPath,
    'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',
    'C:\\Program Files (x86)\\Google\\Chrome\\Application\\chrome.exe',
    'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe',
    'C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe',
  ].filter(Boolean);

  for (const exe of candidates) {
    try {
      await fs.access(exe);
      return exe;
    } catch {
      // Try next candidate executable
    }
  }
  return undefined;
}

/**
 * Decode media payload returned by OpenWA v5 client.decryptMedia (DataURL string)
 * as well as legacy Buffer, Uint8Array, or plain base64 strings.
 */
export function decodeDecryptedMedia(raw) {
  if (!raw) return Buffer.alloc(0);
  if (Buffer.isBuffer(raw)) return raw;
  if (raw instanceof Uint8Array) return Buffer.from(raw);
  if (typeof raw === 'string') {
    const trimmed = raw.trim();
    if (!trimmed) return Buffer.alloc(0);
    const dataUrlMatch = /^data:[^;,]+(?:;[^;,=]+=[^;,]+)*;base64,(.+)$/is.exec(trimmed);
    const base64Body = dataUrlMatch ? dataUrlMatch[1] : trimmed;
    return Buffer.from(base64Body, 'base64');
  }
  return Buffer.alloc(0);
}

export function startOpenWaWorker({
  apiClient,
  sessionId = 'ekalliptus-printer',
  sessionPath = './.openwa-session',
  chromePath = '',
  headless = true,
  linkCode = '',
  onStateChange = null,
  onJobIngested = null,
  logger = console,
}) {
  const resolvedSessionPath = path.resolve(sessionPath);
  const sessions = createWaPrintSessionManager({
    getPricingRules: () => apiClient.getPricing(),
  });
  let status = 'qr_required';
  let currentQrCode = null;
  let currentLinkCode = null;
  let client = null;
  let activeBootClient = null;
  let stopped = false;
  let bootGen = 0;

  const notifyStateChange = () => {
    if (typeof onStateChange === 'function') {
      try {
        onStateChange();
      } catch {
        // Ignore listener errors
      }
    }
  };

  async function stopSession({ clearSession = false } = {}) {
    bootGen += 1;
    const target = client || activeBootClient;
    client = null;
    activeBootClient = null;
    currentQrCode = null;
    currentLinkCode = null;

    if (target && typeof target.stop === 'function') {
      await target.stop('bridge_reconfigure').catch(() => {});
    }

    if (clearSession) {
      await fs.rm(resolvedSessionPath, { recursive: true, force: true }).catch(() => {});
      await fs.mkdir(resolvedSessionPath, { recursive: true }).catch(() => {});
    }
  }

  async function bootSession({ clearSession = false, nextLinkCode = linkCode } = {}) {
    await stopSession({ clearSession });
    if (stopped) return;

    const myGen = bootGen;
    status = 'qr_required';
    currentQrCode = null;
    currentLinkCode = null;
    notifyStateChange();

    let coreMod;
    let clientMod;
    let driverMod;
    let qrcodeTerminal;

    try {
      [coreMod, clientMod, driverMod] = await Promise.all([
        import('@open-wa/core'),
        import('@open-wa/client'),
        import('@open-wa/driver-puppeteer'),
      ]);
      const qrMod = await import('qrcode-terminal');
      qrcodeTerminal = qrMod.default || qrMod;
    } catch (err) {
      if (myGen !== bootGen) return;
      status = 'disconnected';
      currentQrCode = null;
      currentLinkCode = null;
      notifyStateChange();
      logger.warn('[openwa] Paket OpenWA v5 belum siap:', err?.message || err);
      return;
    }

    const createClient = coreMod.createClient || coreMod.default?.createClient;
    const Client = clientMod.Client || clientMod.default?.Client;
    const PuppeteerDriver = driverMod.PuppeteerDriver || driverMod.default?.PuppeteerDriver;
    if (
      typeof createClient !== 'function' ||
      typeof Client !== 'function' ||
      typeof PuppeteerDriver !== 'function'
    ) {
      if (myGen !== bootGen) return;
      status = 'disconnected';
      currentQrCode = null;
      currentLinkCode = null;
      notifyStateChange();
      logger.error('[openwa] Export createClient/Client/PuppeteerDriver tidak ditemukan.');
      return;
    }

    try {
      await fs.mkdir(resolvedSessionPath, { recursive: true });
      const executablePath = await resolveChromeExe(chromePath);
      const cleanLinkCode = String(nextLinkCode || '').replace(/[^\d]/g, '');

      const core = await createClient({
        driver: new PuppeteerDriver(),
        sessionId,
        sessionDataPath: resolvedSessionPath,
        headless: Boolean(headless),
        executablePath,
        browser: executablePath
          ? { source: 'system', kind: 'chrome', download: 'never' }
          : undefined,
        browserArgs: process.platform === 'win32' ? [] : ['--no-sandbox', '--disable-setuid-sandbox'],
        qrTimeoutMs: 0,
        authTimeoutMs: 0,
        logConsole: false,
        logConsoleErrors: false,
        eventMode: true,
        plugins: [],
        ...(cleanLinkCode ? { linkCode: cleanLinkCode } : {}),
      });

      if (stopped || myGen !== bootGen) {
        if (typeof core.stop === 'function') {
          await core.stop('bridge_stale_boot').catch(() => {});
        }
        return;
      }

      const waClient = new Client({
        client: core,
        transport: core.getTransport(),
      });
      activeBootClient = waClient;

      let lastQrRendered = '';
      waClient.events.on('launch.auth.qr.generated', (evt) => {
        if (myGen !== bootGen) return;
        const qrData = evt?.details?.qr;
        if (qrData && typeof qrData === 'string' && !qrData.startsWith('data:image/')) {
          status = 'qr_required';
          currentQrCode = qrData;
          currentLinkCode = null;
          notifyStateChange();
          if (qrData !== lastQrRendered) {
            lastQrRendered = qrData;
            logger.log(
              '[openwa] QR Code siap. Pindai dari https://my.ekalliptus.com/printer atau terminal ini:',
            );
            qrcodeTerminal.generate(qrData, { small: true });
          }
        }
      });

      waClient.events.on('launch.auth.linkCode.generated', (evt) => {
        if (myGen !== bootGen) return;
        const code = evt?.details?.linkCode;
        if (code) {
          status = 'qr_required';
          currentLinkCode = String(code);
          currentQrCode = null;
          notifyStateChange();
          logger.log(
            `[openwa] Kode pairing 8 digit tersedia di https://my.ekalliptus.com/printer: ${code}`,
          );
        }
      });

      waClient.events.on('launch.auth.qr.expired', () => {
        if (myGen !== bootGen) return;
        currentQrCode = null;
        notifyStateChange();
      });

      waClient.events.on('launch.auth.qr.scanned', () => {
        if (myGen !== bootGen) return;
        logger.log('[openwa] QR Code terpindai, sedang menghubungkan perangkat...');
      });

      waClient.events.on('launch.auth.pairing', () => {
        if (myGen !== bootGen) return;
        logger.log('[openwa] Sedang menyinkronkan sesi WhatsApp...');
      });

      waClient.events.on('auth.logout', () => {
        if (myGen !== bootGen) return;
        status = 'qr_required';
        currentQrCode = null;
        currentLinkCode = null;
        notifyStateChange();
        logger.log('[openwa] Sesi WhatsApp keluar (logout). Scan QR ulang diperlukan.');
      });

      await waClient.start();

      if (stopped || myGen !== bootGen) {
        await waClient.stop('bridge_shutdown').catch(() => {});
        return;
      }

      client = waClient;
      status = 'connected';
      currentQrCode = null;
      currentLinkCode = null;
      notifyStateChange();
      logger.log(`[openwa] Terhubung (session: ${sessionId})`);

      waClient.onStateChanged((state) => {
        if (myGen !== bootGen) return;
        const normalized = String(state || '').toUpperCase();
        if (normalized === 'CONNECTED' || normalized === 'READY') {
          status = 'connected';
          currentQrCode = null;
          currentLinkCode = null;
        } else if (normalized.includes('QR') || normalized === 'UNPAIRED') {
          status = 'qr_required';
        } else if (
          normalized === 'CONFLICT' ||
          normalized === 'UNLAUNCHED' ||
          normalized === 'DISCONNECTED'
        ) {
          status = 'disconnected';
          currentQrCode = null;
          currentLinkCode = null;
        }
        notifyStateChange();
        logger.log(`[openwa] State berubah -> ${state} (${status})`);
      });

      waClient.onMessage(async (message) => {
        if (myGen !== bootGen) return;
        try {
          const incomingChatId = String(message?.chatId || message?.from || '').trim();
          const decision = classifyIncomingMessage(message, {
            hasActiveSession: incomingChatId ? sessions.hasActiveSession(incomingChatId) : false,
          });
          if (decision.action === 'ignore') {
            return;
          }

          if (decision.action === 'session_reply') {
            const outcome = await sessions.handleReply(incomingChatId, decision.text);
            if (outcome.action === 'none') return;
            if (outcome.action === 'prompt' || outcome.action === 'cancelled') {
              await waClient.sendText(incomingChatId, outcome.replyText).catch(() => {});
              return;
            }
            if (outcome.action === 'confirm') {
              const { draft, options, quote } = outcome;
              try {
                const fileBuffer = await fs.readFile(draft.filePath);
                const presign = await apiClient.presignUpload({
                  filename: draft.fileName,
                  content_type: draft.fileMime,
                  file_size_bytes: fileBuffer.length,
                });
                await apiClient.uploadBufferToS3(presign.upload_url, fileBuffer, draft.fileMime);

                const ingested = await apiClient.ingestJob({
                  wa_message_id: draft.messageId,
                  wa_chat_id: draft.chatId,
                  customer_name: draft.customerName,
                  customer_phone: draft.customerPhone,
                  customer_note: draft.customerNote,
                  file_name: draft.fileName,
                  file_mime: draft.fileMime,
                  file_size_bytes: fileBuffer.length,
                  file_object_key: presign.object_key,
                  detected_page_count: draft.detectedPageCount,
                  ...options,
                  confirmed_by_customer: true,
                });

                const job = ingested?.job || null;
                const totalText = formatRupiah(job?.total_price ?? quote?.totalPrice ?? 0);
                const codeLabel = job?.job_code || draft.fileName;
                await waClient
                  .sendText(
                    incomingChatId,
                    `Sip! Pesanan cetak *${codeLabel}* masuk antrean cetak otomatis.\n` +
                      `Total: *${totalText}*.\n` +
                      `Kami kabari lagi setelah selesai dicetak.`,
                  )
                  .catch(() => {});
                await sessions.completeDraft(incomingChatId);

                logger.log(
                  `[openwa] Pesanan terkonfirmasi -> ${codeLabel} (${draft.detectedPageCount} hal, status=${job?.status || 'queued'}, total=${totalText})`,
                );
                if (typeof onJobIngested === 'function') {
                  try {
                    onJobIngested(job);
                  } catch {
                    // Ignore listener errors
                  }
                }
              } catch (confirmErr) {
                logger.error('[openwa] Gagal mengunggah atau mengirim job terkonfirmasi:', confirmErr?.message || confirmErr);
                await waClient
                  .sendText(
                    incomingChatId,
                    'Maaf, gagal mengirim dokumen ke server. Balas *YA* untuk coba lagi atau *BATAL* untuk membatalkan.',
                  )
                  .catch(() => {});
              }
            }
            return;
          }

          if (decision.action === 'reject_size') {
            await waClient
              .sendText(
                decision.chatId,
                `Maaf, file "${decision.filename}" melebihi batas maksimal 25 MB untuk cetak otomatis.`,
              )
              .catch(() => {});
            return;
          }

          const rawMedia = await waClient.decryptMedia(message);
          const buffer = decodeDecryptedMedia(rawMedia);
          if (buffer.length === 0) return;
          if (buffer.length > MAX_PRINT_FILE_BYTES) {
            await waClient
              .sendText(
                decision.chatId,
                `Maaf, file "${decision.filename}" melebihi batas maksimal 25 MB.`,
              )
              .catch(() => {});
            return;
          }

          const detectedPages = await countDocumentPages({
            buffer,
            filename: decision.filename,
            mimeType: decision.mimeType,
          });

          const start = await sessions.startDraft({
            chatId: decision.chatId,
            messageId: decision.waMessageId,
            customerName: decision.customerName,
            customerPhone: decision.customerPhone,
            customerNote: decision.customerNote,
            fileName: decision.filename,
            fileMime: decision.mimeType,
            buffer,
            detectedPageCount: detectedPages,
            caption: typeof message.caption === 'string' ? message.caption : decision.customerNote || '',
          });

          await waClient.sendText(decision.chatId, start.replyText).catch(() => {});
          logger.log(
            `[openwa] Draft WA dibuat (${decision.filename}, ${detectedPages} hal) -> langkah=${start.step}`,
          );
        } catch (err) {
          logger.error('[openwa] Gagal memproses pesan masuk:', err?.message || err);
        }
      });
    } catch (err) {
      if (myGen !== bootGen) return;
      status = 'disconnected';
      currentQrCode = null;
      currentLinkCode = null;
      notifyStateChange();
      logger.error('[openwa] Gagal inisialisasi sesi WhatsApp:', err?.message || err);
    }
  }

  bootSession().catch((err) => {
    status = 'disconnected';
    currentQrCode = null;
    currentLinkCode = null;
    notifyStateChange();
    logger.error('[openwa] Error fatal worker WhatsApp:', err?.message || err);
  });

  return {
    getStatus: () => status,
    getPairingState: () => ({ qrCode: currentQrCode, linkCode: currentLinkCode }),
    reconnect: async ({ clearSession = false, linkCode: nextLinkCode = '' } = {}) => {
      if (stopped) return;
      await bootSession({ clearSession, nextLinkCode });
    },
    disconnect: async ({ clearSession = true } = {}) => {
      await stopSession({ clearSession });
      status = 'disconnected';
      notifyStateChange();
    },
    sendText: async (chatId, text) => {
      if (!client || status !== 'connected') {
        return false;
      }
      await client.sendText(chatId, text);
      return true;
    },
    close: async () => {
      stopped = true;
      await stopSession({ clearSession: false });
    },
  };
}
