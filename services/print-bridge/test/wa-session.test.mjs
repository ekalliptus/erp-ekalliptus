import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { after, describe, it } from 'node:test';
import { classifyIncomingMessage } from '../src/message-filter.mjs';
import { createWaPrintSessionManager, parseCaptionShortcuts } from '../src/wa-print-session.mjs';

const PRICING_RULES = [
  { paper_size: 'a4', color_mode: 'color', price_per_page: '1500', duplex_discount_per_page: '0', is_active: true },
  { paper_size: 'a4', color_mode: 'mono', price_per_page: '500', duplex_discount_per_page: '0', is_active: true },
  { paper_size: 'f4', color_mode: 'mono', price_per_page: '400', duplex_discount_per_page: '0', is_active: true },
  { paper_size: 'f4', color_mode: 'color', price_per_page: '1800', duplex_discount_per_page: '0', is_active: true },
  { paper_size: '4x6', color_mode: 'color', price_per_page: '5000', duplex_discount_per_page: '0', is_active: true },
];

const tmpDirs = [];
function makeTmpDir() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ekp-wa-test-'));
  tmpDirs.push(dir);
  return dir;
}

after(() => {
  for (const dir of tmpDirs) {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

describe('classifyIncomingMessage with active WA session', () => {
  it('routes plain text from private chat to session_reply only when session is active', () => {
    const baseText = {
      id: 'msg-1',
      fromMe: false,
      isGroupMsg: false,
      hasMedia: false,
      type: 'chat',
      from: '6281234567890@c.us',
      chatId: '6281234567890@c.us',
      body: '1-5',
    };
    assert.equal(classifyIncomingMessage(baseText, { hasActiveSession: false }).action, 'ignore');
    assert.deepEqual(classifyIncomingMessage(baseText, { hasActiveSession: true }), {
      action: 'session_reply',
      reason: 'active_print_session',
      text: '1-5',
    });

    assert.equal(
      classifyIncomingMessage({ ...baseText, isGroupMsg: true }, { hasActiveSession: true }).action,
      'ignore',
    );
    assert.equal(
      classifyIncomingMessage({ ...baseText, fromMe: true }, { hasActiveSession: true }).action,
      'ignore',
    );
    assert.equal(
      classifyIncomingMessage(
        { ...baseText, hasMedia: true, mimetype: 'application/pdf' },
        { hasActiveSession: true },
      ).action,
      'ingest',
    );
  });
});

describe('WA interactive print draft session', () => {
  it('guides multi-page PDF step by step, quotes ERP pricing, and confirms YA', async () => {
    const draftDir = makeTmpDir();
    let clock = 1_000_000;
    const manager = createWaPrintSessionManager({
      draftDir,
      ttlMs: 15 * 60_000,
      getPricingRules: async () => PRICING_RULES,
      now: () => clock,
    });

    const start = await manager.startDraft({
      chatId: '628111@c.us',
      messageId: 'msg-pdf-10',
      customerName: 'Budi',
      customerPhone: '628111',
      fileName: 'skripsi.pdf',
      fileMime: 'application/pdf',
      buffer: Buffer.from('%PDF-1.4 dummy 10 pages'),
      detectedPageCount: 10,
      caption: '',
    });
    assert.equal(start.step, 'page_range');
    assert.ok(!start.replyText.includes('\u2014'));
    assert.match(start.replyText, /10 halaman/i);

    const badRange = await manager.handleReply('628111@c.us', '99');
    assert.equal(badRange.action, 'prompt');
    assert.equal(badRange.step, 'page_range');

    const afterRange = await manager.handleReply('628111@c.us', '2-5');
    assert.equal(afterRange.action, 'prompt');
    assert.equal(afterRange.step, 'color');

    const afterColor = await manager.handleReply('628111@c.us', '1');
    assert.equal(afterColor.action, 'prompt');
    assert.equal(afterColor.step, 'paper');

    const afterPaper = await manager.handleReply('628111@c.us', '2'); // F4
    assert.equal(afterPaper.action, 'prompt');
    assert.equal(afterPaper.step, 'copies');

    const badCopies = await manager.handleReply('628111@c.us', '100');
    assert.equal(badCopies.action, 'prompt');
    assert.equal(badCopies.step, 'copies');

    const summary = await manager.handleReply('628111@c.us', '3');
    assert.equal(summary.action, 'prompt');
    assert.equal(summary.step, 'confirm');
    assert.ok(!summary.replyText.includes('\u2014'));
    // 4 pages (2-5) x 3 copies x Rp 400 (f4/mono) = Rp 4.800
    assert.match(summary.replyText, /4\.800/);
    assert.match(summary.replyText, /YA/);

    const confirm = await manager.handleReply('628111@c.us', 'ya');
    assert.equal(confirm.action, 'confirm');
    assert.deepEqual(confirm.options, {
      page_range: '2-5',
      color_mode: 'mono',
      paper_size: 'f4',
      copies: 3,
      quality: 'normal',
      borderless: false,
      fit: 'contain',
      orientation: 'auto',
      duplex: false,
    });
    assert.equal(confirm.quote.totalPrice, 4800);
    assert.equal(fs.existsSync(confirm.draft.filePath), true);

    await manager.completeDraft('628111@c.us');
    assert.equal(manager.hasActiveSession('628111@c.us'), false);
    assert.equal(fs.existsSync(confirm.draft.filePath), false);
  });

  it('auto-skips page_range for 1-page PDF and supports image style choices', async () => {
    const draftDir = makeTmpDir();
    const manager = createWaPrintSessionManager({
      draftDir,
      getPricingRules: async () => PRICING_RULES,
    });

    const pdf1 = await manager.startDraft({
      chatId: '628222@c.us',
      messageId: 'msg-pdf-1',
      customerName: 'Sari',
      customerPhone: '628222',
      fileName: 'ktp.pdf',
      fileMime: 'application/pdf',
      buffer: Buffer.from('%PDF-1.4 one page'),
      detectedPageCount: 1,
    });
    assert.equal(pdf1.step, 'color');

    const img = await manager.startDraft({
      chatId: '628333@c.us',
      messageId: 'msg-img-1',
      customerName: 'Ani',
      customerPhone: '628333',
      fileName: 'foto.jpg',
      fileMime: 'image/jpeg',
      buffer: Buffer.from([0xff, 0xd8, 0xff]),
      detectedPageCount: 1,
    });
    assert.equal(img.step, 'color');

    const s1 = await manager.handleReply('628333@c.us', '2'); // Berwarna
    assert.equal(s1.step, 'paper');
    assert.match(s1.replyText, /4x6/);

    const s2 = await manager.handleReply('628333@c.us', '2'); // 4x6
    assert.equal(s2.step, 'copies');

    const s3 = await manager.handleReply('628333@c.us', '2'); // 2 copies
    assert.equal(s3.step, 'image_style');

    const s4 = await manager.handleReply('628333@c.us', '3'); // Foto Kualitas Tinggi Borderless
    assert.equal(s4.step, 'confirm');

    const done = await manager.handleReply('628333@c.us', 'YA');
    assert.equal(done.action, 'confirm');
    assert.equal(done.options.paper_size, '4x6');
    assert.equal(done.options.quality, 'high');
    assert.equal(done.options.borderless, true);
    assert.equal(done.options.fit, 'cover');
    assert.equal(done.quote.totalPrice, 10000);
  });

  it('parses caption shortcuts, supports UBAH/BATAL, replaces previous draft, and expires after TTL', async () => {
    const shortcuts = parseCaptionShortcuts('hal 1-5, bw, f4, 2x', { detectedPageCount: 10, isImage: false });
    assert.deepEqual(shortcuts, {
      page_range: '1-5',
      color_mode: 'mono',
      paper_size: 'f4',
      copies: 2,
    });

    const draftDir = makeTmpDir();
    let clock = 5_000_000;
    const manager = createWaPrintSessionManager({
      draftDir,
      ttlMs: 15 * 60_000,
      getPricingRules: async () => PRICING_RULES,
      now: () => clock,
    });

    const fastStart = await manager.startDraft({
      chatId: '628444@c.us',
      messageId: 'msg-shortcut',
      customerName: 'Dika',
      customerPhone: '628444',
      fileName: 'laporan.pdf',
      fileMime: 'application/pdf',
      buffer: Buffer.from('%PDF-1.4'),
      detectedPageCount: 10,
      caption: 'hal 1-5, bw, f4, 2x',
    });
    assert.equal(fastStart.step, 'confirm');
    assert.match(fastStart.replyText, /4\.000/);

    const firstFile = manager.getActiveDraft('628444@c.us').filePath;
    const edit = await manager.handleReply('628444@c.us', 'UBAH');
    assert.equal(edit.action, 'prompt');
    assert.equal(edit.step, 'page_range');
    assert.equal(fs.existsSync(firstFile), true);

    // Sending a second document replaces and deletes the first draft file.
    await manager.startDraft({
      chatId: '628444@c.us',
      messageId: 'msg-second',
      customerName: 'Dika',
      customerPhone: '628444',
      fileName: 'revisi.pdf',
      fileMime: 'application/pdf',
      buffer: Buffer.from('%PDF-1.4 rev2'),
      detectedPageCount: 5,
    });
    assert.equal(fs.existsSync(firstFile), false);
    const secondFile = manager.getActiveDraft('628444@c.us').filePath;
    assert.equal(fs.existsSync(secondFile), true);

    const cancel = await manager.handleReply('628444@c.us', 'BATAL');
    assert.equal(cancel.action, 'cancelled');
    assert.equal(fs.existsSync(secondFile), false);
    assert.equal(manager.hasActiveSession('628444@c.us'), false);

    // TTL expiration cleans up stale draft and temp file.
    await manager.startDraft({
      chatId: '628555@c.us',
      messageId: 'msg-ttl',
      customerName: 'Eko',
      customerPhone: '628555',
      fileName: 'nota.pdf',
      fileMime: 'application/pdf',
      buffer: Buffer.from('%PDF-1.4 ttl'),
      detectedPageCount: 3,
    });
    const ttlFile = manager.getActiveDraft('628555@c.us').filePath;
    clock += 16 * 60_000;
    assert.equal(manager.hasActiveSession('628555@c.us'), false);
    assert.equal(fs.existsSync(ttlFile), false);
  });
});
