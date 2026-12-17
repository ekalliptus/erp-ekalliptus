import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

export const DEFAULT_DRAFT_TTL_MS = 15 * 60_000;

export const DOC_PAPER_CHOICES = [
  { key: '1', value: 'a4', label: 'A4' },
  { key: '2', value: 'f4', label: 'F4' },
  { key: '3', value: 'a5', label: 'A5' },
  { key: '4', value: 'legal', label: 'Legal' },
  { key: '5', value: 'letter', label: 'Letter' },
];

export const IMAGE_PAPER_CHOICES = [
  { key: '1', value: 'a4', label: 'A4' },
  { key: '2', value: '4x6', label: '4x6 (Foto 10x15 cm)' },
  { key: '3', value: '5x7', label: '5x7 (Foto 13x18 cm)' },
  { key: '4', value: 'a5', label: 'A5' },
  { key: '5', value: 'f4', label: 'F4' },
];

export const FALLBACK_PRICING = {
  'a4:mono': 500,
  'letter:mono': 500,
  'a4:color': 1500,
  'letter:color': 1500,
  'f4:mono': 600,
  'legal:mono': 600,
  'f4:color': 1800,
  'legal:color': 1800,
  'a5:mono': 400,
  'a5:color': 1000,
  '4x6:mono': 2000,
  '4x6:color': 3500,
  '5x7:mono': 3000,
  '5x7:color': 5000,
};

export function formatRupiah(amount) {
  const safe = Math.max(0, Math.round(Number(amount) || 0));
  return `Rp ${safe.toLocaleString('id-ID')}`;
}

export function validateAndCountPageRange(rawRange, totalPages) {
  const maxPages = Math.max(1, Number(totalPages) || 1);
  if (rawRange === null || rawRange === undefined) {
    return { valid: true, normalized: null, pagesToPrint: maxPages };
  }
  const cleaned = String(rawRange).replace(/\s+/g, '').trim();
  if (!cleaned || /^(semua|all)$/i.test(cleaned)) {
    return { valid: true, normalized: null, pagesToPrint: maxPages };
  }
  if (cleaned.length > 100 || !/^\d+(?:-\d+)?(?:,\d+(?:-\d+)?)*$/.test(cleaned)) {
    return {
      valid: false,
      error: `Format halaman tidak dikenali. Ketik *semua*, *1-5*, atau *1,3,5-8* (maks ${maxPages} hal).`,
    };
  }
  const pages = new Set();
  for (const part of cleaned.split(',')) {
    if (!part) continue;
    if (part.includes('-')) {
      const [startStr, endStr] = part.split('-');
      const start = Number.parseInt(startStr, 10);
      const end = Number.parseInt(endStr, 10);
      if (!Number.isInteger(start) || !Number.isInteger(end) || start < 1 || end < start || end > maxPages) {
        return {
          valid: false,
          error: `Rentang halaman harus di antara 1 sampai ${maxPages}. Contoh: *1-${Math.min(5, maxPages)}* atau *semua*.`,
        };
      }
      for (let p = start; p <= end; p += 1) {
        pages.add(p);
      }
    } else {
      const single = Number.parseInt(part, 10);
      if (!Number.isInteger(single) || single < 1 || single > maxPages) {
        return {
          valid: false,
          error: `Halaman ${single} melebihi jumlah halaman dokumen (${maxPages} hal).`,
        };
      }
      pages.add(single);
    }
  }
  if (pages.size === 0) {
    return { valid: false, error: 'Rentang halaman tidak valid.' };
  }
  return { valid: true, normalized: cleaned, pagesToPrint: pages.size };
}

export function parseCaptionShortcuts(rawText, { detectedPageCount = 1, isImage = false } = {}) {
  const text = String(rawText || '').trim();
  if (!text) return {};
  const result = {};

  // Strip known tokens carefully as we match so numbers inside "4x6" or "2x" do not confuse page ranges.
  let working = ` ${text} `;

  if (/\b4\s*x\s*6\b|\b4r\b/i.test(working)) {
    result.paper_size = '4x6';
    working = working.replace(/\b4\s*x\s*6\b|\b4r\b/gi, ' ');
  } else if (/\b5\s*x\s*7\b|\b5r\b/i.test(working)) {
    result.paper_size = '5x7';
    working = working.replace(/\b5\s*x\s*7\b|\b5r\b/gi, ' ');
  } else {
    const paperMatch = working.match(/\b(a4|f4|a5|legal|letter)\b/i);
    if (paperMatch) {
      result.paper_size = paperMatch[1].toLowerCase();
      working = working.replace(paperMatch[0], ' ');
    }
  }

  const copyMatch = working.match(/\b(\d{1,2})\s*(?:x|kali|rangkap|copy|copies|salinan|lembar)\b/i);
  if (copyMatch) {
    const n = Number.parseInt(copyMatch[1], 10);
    if (n >= 1 && n <= 99) {
      result.copies = n;
    }
    working = working.replace(copyMatch[0], ' ');
  }

  if (/\b(bw|b\/w|hitam[\s-]*putih|hitam|mono|grayscale)\b/i.test(working)) {
    result.color_mode = 'mono';
    working = working.replace(/\b(bw|b\/w|hitam[\s-]*putih|hitam|mono|grayscale)\b/gi, ' ');
  } else if (/\b(warna|berwarna|color|full[\s-]*color)\b/i.test(working)) {
    result.color_mode = 'color';
    working = working.replace(/\b(warna|berwarna|color|full[\s-]*color)\b/gi, ' ');
  }

  if (isImage) {
    if (/\bborderless\b/i.test(working)) {
      result.quality = 'high';
      result.borderless = true;
      result.fit = 'cover';
    } else if (/\b(foto|photo|hd|tinggi|high)\b/i.test(working)) {
      result.quality = 'high';
      result.borderless = false;
      result.fit = 'contain';
    }
  }

  if (!isImage && detectedPageCount > 1) {
    if (/\b(?:semua(?:\s+halaman)?|all(?:\s+pages)?)\b/i.test(working)) {
      result.page_range = null;
    } else {
      const explicitHal = working.match(/\b(?:hal(?:aman)?|pages?)\s*[:=]?\s*(\d+(?:\s*-\s*\d+)?(?:\s*,\s*\d+(?:\s*-\s*\d+)?)*)/i);
      const candidate = explicitHal
        ? explicitHal[1]
        : (working.match(/(?:^|[\s,])(\d+\s*-\s*\d+(?:\s*,\s*\d+(?:\s*-\s*\d+)?)*)(?=$|[\s,])/)?.[1] ?? null);
      if (candidate) {
        const parsed = validateAndCountPageRange(candidate, detectedPageCount);
        if (parsed.valid) {
          result.page_range = parsed.normalized;
        }
      }
    }
  }

  return result;
}

export function calculateQuote({
  pricingRules = [],
  paperSize = 'a4',
  colorMode = 'color',
  pagesToPrint = 1,
  copies = 1,
  duplex = false,
}) {
  const safePaper = String(paperSize || 'a4').toLowerCase();
  const safeColor = String(colorMode || 'color').toLowerCase();
  const safePages = Math.max(1, Number(pagesToPrint) || 1);
  const safeCopies = Math.min(99, Math.max(1, Number(copies) || 1));

  const matched = Array.isArray(pricingRules)
    ? pricingRules.find(
        (r) =>
          r &&
          String(r.paper_size || '').toLowerCase() === safePaper &&
          String(r.color_mode || '').toLowerCase() === safeColor &&
          r.is_active !== false,
      )
    : null;

  const fallbackKey = `${safePaper}:${safeColor}`;
  const rawPrice = matched ? Number(matched.price_per_page) : (FALLBACK_PRICING[fallbackKey] ?? 1500);
  const duplexDiscount = matched ? Number(matched.duplex_discount_per_page || 0) : 0;
  const effectiveUnit = duplex
    ? Math.max(0, rawPrice - Math.max(0, duplexDiscount))
    : Math.max(0, rawPrice);
  const totalPrice = effectiveUnit * safePages * safeCopies;

  return {
    unitPrice: effectiveUnit,
    pagesToPrint: safePages,
    copies: safeCopies,
    totalPrice,
  };
}

function paperLabelOf(paperSize, isImage) {
  const list = isImage ? IMAGE_PAPER_CHOICES : DOC_PAPER_CHOICES;
  return list.find((item) => item.value === paperSize)?.label || String(paperSize || 'a4').toUpperCase();
}

function colorLabelOf(colorMode) {
  return colorMode === 'mono' ? 'Hitam Putih' : 'Berwarna';
}

function buildStepsForDraft(draft) {
  const steps = [];
  if (!draft.isImage && draft.detectedPageCount > 1) {
    steps.push('page_range');
  }
  steps.push('color', 'paper', 'copies');
  if (draft.isImage) {
    steps.push('image_style');
  }
  steps.push('confirm');
  return steps;
}

function findNextMissingStep(draft) {
  const steps = buildStepsForDraft(draft);
  for (const step of steps) {
    if (step === 'page_range' && !draft.answered.page_range) return 'page_range';
    if (step === 'color' && !draft.answered.color_mode) return 'color';
    if (step === 'paper' && !draft.answered.paper_size) return 'paper';
    if (step === 'copies' && !draft.answered.copies) return 'copies';
    if (step === 'image_style' && !draft.answered.image_style) return 'image_style';
  }
  return 'confirm';
}

function buildPromptForStep(step, draft, quote = null, prefixError = '') {
  const head = prefixError ? `${prefixError}\n\n` : '';
  if (step === 'page_range') {
    const sampleMax = Math.min(5, draft.detectedPageCount);
    return (
      `${head}File *${draft.fileName}* diterima (${draft.detectedPageCount} halaman).\n` +
      `Halaman mana yang ingin dicetak?\n` +
      `Balas: *semua*, *1-${sampleMax}*, atau *1,3,5* (ketik *BATAL* untuk membatalkan)`
    );
  }

  if (step === 'color') {
    return (
      `${head}Pilih mode warna untuk *${draft.fileName}*:\n` +
      `1. Hitam Putih (Mono)\n` +
      `2. Berwarna\n` +
      `Balas angka *1* atau *2*`
    );
  }

  if (step === 'paper') {
    const choices = draft.isImage ? IMAGE_PAPER_CHOICES : DOC_PAPER_CHOICES;
    const lines = choices.map((c) => `${c.key}. ${c.label}`).join('\n');
    return `${head}Pilih ukuran kertas:\n${lines}\nBalas angka *1-${choices.length}*`;
  }

  if (step === 'copies') {
    return `${head}Mau cetak berapa rangkap/salinan? (1-99, contoh: *1* atau *2*)`;
  }

  if (step === 'image_style') {
    return (
      `${head}Pilih gaya cetak gambar:\n` +
      `1. Normal\n` +
      `2. Foto Kualitas Tinggi\n` +
      `3. Foto Kualitas Tinggi Borderless (penuh tanpa tepi)\n` +
      `Balas angka *1*, *2*, atau *3*`
    );
  }

  // confirm step
  const opts = draft.options;
  const pageText = draft.isImage
    ? '1 gambar'
    : draft.detectedPageCount <= 1
      ? '1 halaman'
      : opts.page_range
        ? `Hal ${opts.page_range} (${quote.pagesToPrint} hal)`
        : `Semua (${quote.pagesToPrint} hal)`;
  const styleLine = draft.isImage
    ? `- Gaya: ${opts.borderless ? 'Foto HD Borderless' : opts.quality === 'high' ? 'Foto HD' : 'Normal'}\n`
    : '';
  return (
    `${head}*Ringkasan Cetak (${draft.fileName})*\n` +
    `- Halaman: ${pageText}\n` +
    `- Warna: ${colorLabelOf(opts.color_mode)}\n` +
    `- Kertas: ${paperLabelOf(opts.paper_size, draft.isImage)}\n` +
    `- Salinan: ${opts.copies}x\n` +
    styleLine +
    `- Estimasi Total: ${quote.pagesToPrint} hal x ${quote.copies} x ${formatRupiah(quote.unitPrice)} = *${formatRupiah(quote.totalPrice)}*\n\n` +
    `Balas *YA* untuk langsung cetak, *UBAH* untuk ganti opsi, atau *BATAL* untuk membatalkan.`
  );
}

function safeExtForFile(fileName, fileMime) {
  const ext = path.extname(String(fileName || '')).toLowerCase();
  if (/^\.[a-z0-9]{1,8}$/.test(ext)) return ext;
  if (String(fileMime || '').includes('pdf')) return '.pdf';
  if (String(fileMime || '').includes('png')) return '.png';
  if (String(fileMime || '').includes('jpeg')) return '.jpg';
  return '.bin';
}

export function createWaPrintSessionManager({
  draftDir = path.join(os.tmpdir(), 'ekp-wa-drafts'),
  ttlMs = DEFAULT_DRAFT_TTL_MS,
  getPricingRules = async () => [],
  now = () => Date.now(),
} = {}) {
  const sessions = new Map();

  function removeFileQuietly(filePath) {
    if (!filePath) return;
    try {
      fs.unlinkSync(filePath);
    } catch {
      // Ignore missing temp files during cleanup
    }
  }

  function purgeExpired() {
    const cutoff = now() - ttlMs;
    for (const [chatId, draft] of sessions.entries()) {
      if (draft.lastActivityAt <= cutoff) {
        sessions.delete(chatId);
        removeFileQuietly(draft.filePath);
      }
    }
  }

  function hasActiveSession(chatId) {
    purgeExpired();
    return sessions.has(String(chatId || '').trim());
  }

  function getActiveDraft(chatId) {
    purgeExpired();
    return sessions.get(String(chatId || '').trim()) || null;
  }

  async function computeDraftQuote(draft) {
    let rules = [];
    try {
      rules = await getPricingRules();
    } catch {
      rules = [];
    }
    const { pagesToPrint } = draft.isImage
      ? { pagesToPrint: 1 }
      : validateAndCountPageRange(draft.options.page_range, draft.detectedPageCount);

    return calculateQuote({
      pricingRules: rules,
      paperSize: draft.options.paper_size,
      colorMode: draft.options.color_mode,
      pagesToPrint: pagesToPrint || draft.detectedPageCount,
      copies: draft.options.copies,
      duplex: draft.options.duplex,
    });
  }

  async function startDraft({
    chatId,
    messageId,
    customerName = null,
    customerPhone = null,
    customerNote = null,
    fileName,
    fileMime,
    buffer,
    detectedPageCount = 1,
    caption = '',
  }) {
    purgeExpired();
    const key = String(chatId || '').trim();
    if (!key) {
      throw new Error('chatId is required for WA print draft');
    }

    const previous = sessions.get(key);
    if (previous) {
      sessions.delete(key);
      removeFileQuietly(previous.filePath);
    }

    fs.mkdirSync(draftDir, { recursive: true });
    const ext = safeExtForFile(fileName, fileMime);
    const filePath = path.join(draftDir, `${now()}-${crypto.randomUUID()}${ext}`);
    fs.writeFileSync(filePath, buffer);

    const safePages = Math.max(1, Number(detectedPageCount) || 1);
    const isImage = String(fileMime || '').toLowerCase().startsWith('image/');
    const captionTrimmed = typeof caption === 'string' ? caption.trim() : '';
    const shortcuts = parseCaptionShortcuts(captionTrimmed, {
      detectedPageCount: safePages,
      isImage,
    });

    const draft = {
      chatId: key,
      messageId,
      customerName,
      customerPhone,
      customerNote: customerNote || (captionTrimmed ? captionTrimmed.slice(0, 500) : null),
      fileName,
      fileMime,
      fileSizeBytes: buffer.length,
      filePath,
      detectedPageCount: safePages,
      isImage,
      createdAt: now(),
      lastActivityAt: now(),
      options: {
        page_range: Object.prototype.hasOwnProperty.call(shortcuts, 'page_range') ? shortcuts.page_range : null,
        color_mode: shortcuts.color_mode || 'color',
        paper_size: shortcuts.paper_size || 'a4',
        copies: shortcuts.copies || 1,
        quality: shortcuts.quality || 'normal',
        borderless: Boolean(shortcuts.borderless),
        fit: shortcuts.fit || 'contain',
        orientation: 'auto',
        duplex: false,
      },
      answered: {
        page_range: isImage || safePages <= 1 || Object.prototype.hasOwnProperty.call(shortcuts, 'page_range'),
        color_mode: Boolean(shortcuts.color_mode),
        paper_size: Boolean(shortcuts.paper_size),
        copies: Boolean(shortcuts.copies),
        image_style: !isImage || Boolean(shortcuts.quality || shortcuts.borderless),
      },
      currentStep: 'color',
    };

    const nextStep = findNextMissingStep(draft);
    draft.currentStep = nextStep;
    sessions.set(key, draft);

    const quote = nextStep === 'confirm' ? await computeDraftQuote(draft) : null;
    return {
      step: nextStep,
      replyText: buildPromptForStep(nextStep, draft, quote),
      draft,
    };
  }

  async function handleReply(chatId, rawText) {
    purgeExpired();
    const key = String(chatId || '').trim();
    const draft = sessions.get(key);
    if (!draft) {
      return { action: 'none' };
    }

    const input = String(rawText || '').trim();
    const lower = input.toLowerCase();
    draft.lastActivityAt = now();

    if (/^(?:batal|cancel)$/i.test(lower)) {
      sessions.delete(key);
      removeFileQuietly(draft.filePath);
      return {
        action: 'cancelled',
        replyText: `Pesanan cetak *${draft.fileName}* dibatalkan. Kirim file lagi kapan saja jika ingin mencetak.`,
      };
    }

    if (draft.currentStep === 'page_range') {
      const parsed = validateAndCountPageRange(input, draft.detectedPageCount);
      if (!parsed.valid) {
        return {
          action: 'prompt',
          step: 'page_range',
          replyText: buildPromptForStep('page_range', draft, null, parsed.error),
        };
      }
      draft.options.page_range = parsed.normalized;
      draft.answered.page_range = true;
    } else if (draft.currentStep === 'color') {
      if (lower === '1' || /^(?:bw|b\/w|hitam[\s-]*putih|hitam|mono|grayscale)$/i.test(lower)) {
        draft.options.color_mode = 'mono';
        draft.answered.color_mode = true;
      } else if (lower === '2' || /^(?:warna|berwarna|color|full[\s-]*color)$/i.test(lower)) {
        draft.options.color_mode = 'color';
        draft.answered.color_mode = true;
      } else {
        return {
          action: 'prompt',
          step: 'color',
          replyText: buildPromptForStep('color', draft, null, 'Pilihan warna belum dikenali.'),
        };
      }
    } else if (draft.currentStep === 'paper') {
      const choices = draft.isImage ? IMAGE_PAPER_CHOICES : DOC_PAPER_CHOICES;
      const byNum = choices.find((c) => c.key === lower);
      const normalized = lower.replace(/\s+/g, '');
      const byName = choices.find((c) => c.value === normalized);
      const picked = byNum || byName;
      if (!picked) {
        return {
          action: 'prompt',
          step: 'paper',
          replyText: buildPromptForStep('paper', draft, null, 'Ukuran kertas tidak valid.'),
        };
      }
      draft.options.paper_size = picked.value;
      draft.answered.paper_size = true;
    } else if (draft.currentStep === 'copies') {
      const numMatch = lower.match(/^(\d{1,2})\s*(?:x|kali|rangkap|copy|salinan|lembar)?$/i);
      const copies = numMatch ? Number.parseInt(numMatch[1], 10) : Number.NaN;
      if (!Number.isInteger(copies) || copies < 1 || copies > 99) {
        return {
          action: 'prompt',
          step: 'copies',
          replyText: buildPromptForStep('copies', draft, null, 'Masukkan jumlah salinan antara 1 sampai 99.'),
        };
      }
      draft.options.copies = copies;
      draft.answered.copies = true;
    } else if (draft.currentStep === 'image_style') {
      if (lower === '1' || lower === 'normal') {
        draft.options.quality = 'normal';
        draft.options.borderless = false;
        draft.options.fit = 'contain';
        draft.answered.image_style = true;
      } else if (lower === '2' || /^(?:foto|hd|tinggi|high)$/.test(lower)) {
        draft.options.quality = 'high';
        draft.options.borderless = false;
        draft.options.fit = 'contain';
        draft.answered.image_style = true;
      } else if (lower === '3' || /borderless/.test(lower)) {
        draft.options.quality = 'high';
        draft.options.borderless = true;
        draft.options.fit = 'cover';
        draft.answered.image_style = true;
      } else {
        return {
          action: 'prompt',
          step: 'image_style',
          replyText: buildPromptForStep('image_style', draft, null, 'Pilih angka 1, 2, atau 3.'),
        };
      }
    } else if (draft.currentStep === 'confirm') {
      if (/^(?:ya|ok|oke|yes|lanjut|cetak|setuju)$/i.test(lower)) {
        const quote = await computeDraftQuote(draft);
        return {
          action: 'confirm',
          step: 'confirm',
          draft,
          options: { ...draft.options },
          quote,
        };
      }
      if (/^(?:ubah|ganti|edit)$/i.test(lower)) {
        draft.answered = {
          page_range: draft.isImage || draft.detectedPageCount <= 1,
          color_mode: false,
          paper_size: false,
          copies: false,
          image_style: !draft.isImage,
        };
        const restartStep = findNextMissingStep(draft);
        draft.currentStep = restartStep;
        return {
          action: 'prompt',
          step: restartStep,
          replyText: buildPromptForStep(restartStep, draft),
        };
      }
      const quote = await computeDraftQuote(draft);
      return {
        action: 'prompt',
        step: 'confirm',
        replyText: buildPromptForStep(
          'confirm',
          draft,
          quote,
          'Balas *YA* untuk mencetak, *UBAH* untuk mengganti opsi, atau *BATAL*.',
        ),
      };
    }

    const nextStep = findNextMissingStep(draft);
    draft.currentStep = nextStep;
    const quote = nextStep === 'confirm' ? await computeDraftQuote(draft) : null;
    return {
      action: 'prompt',
      step: nextStep,
      replyText: buildPromptForStep(nextStep, draft, quote),
    };
  }

  async function completeDraft(chatId) {
    const key = String(chatId || '').trim();
    const draft = sessions.get(key);
    if (!draft) return;
    sessions.delete(key);
    removeFileQuietly(draft.filePath);
  }

  return {
    hasActiveSession,
    getActiveDraft,
    startDraft,
    handleReply,
    completeDraft,
    purgeExpired,
  };
}
