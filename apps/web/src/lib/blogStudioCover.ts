import type { BlogCoverArtDirection } from './api.ts';

export type BlogStudioTheme = 'dark' | 'light';

interface BlogPalette {
  bg: string;
  surface: string;
  surfaceAlt: string;
  border: string;
  textPrimary: string;
  textSecondary: string;
  accent: string;
  accentSecondary: string;
  accentSoft: string;
  gridStroke: string;
}

const CANVAS_W = 1600;
const CANVAS_H = 900;
const DISPLAY_FONT = "'Plus Jakarta Sans', 'Inter', system-ui, -apple-system, sans-serif";
const SANS_FONT = "'Inter', system-ui, -apple-system, sans-serif";
const MONO_FONT = "'JetBrains Mono', ui-monospace, SFMono-Regular, monospace";

function getPalette(name: string, theme: BlogStudioTheme): BlogPalette {
  const specs: Record<
    string,
    { accent: string; accentLight: string; secondary: string; softDark: string; softLight: string }
  > = {
    sapphire: {
      accent: '#38BDF8',
      accentLight: '#0284C7',
      secondary: '#6366F1',
      softDark: '#0F2942',
      softLight: '#E0F2FE',
    },
    amber: {
      accent: '#FBBF24',
      accentLight: '#D97706',
      secondary: '#F97316',
      softDark: '#2E210A',
      softLight: '#FEF3C7',
    },
    violet: {
      accent: '#A78BFA',
      accentLight: '#7C3AED',
      secondary: '#EC4899',
      softDark: '#24173B',
      softLight: '#EDE9FE',
    },
    teal: {
      accent: '#2DD4BF',
      accentLight: '#0D9488',
      secondary: '#0EA5E9',
      softDark: '#0D2B2B',
      softLight: '#CCFBF1',
    },
    coral: {
      accent: '#FB7185',
      accentLight: '#E11D48',
      secondary: '#F59E0B',
      softDark: '#32141E',
      softLight: '#FFE4E6',
    },
    emerald: {
      accent: '#34D399',
      accentLight: '#059669',
      secondary: '#14B8A6',
      softDark: '#0D2D22',
      softLight: '#D1FAE5',
    },
  };
  const chosen = specs[name] ?? specs.emerald;

  if (theme === 'light') {
    return {
      bg: '#F8FAF9',
      surface: '#FFFFFF',
      surfaceAlt: '#EEF3F0',
      border: '#CBD5CE',
      textPrimary: '#0F1714',
      textSecondary: '#3B4A43',
      accent: chosen.accentLight,
      accentSecondary: chosen.secondary,
      accentSoft: chosen.softLight,
      gridStroke: '#DCE4DF',
    };
  }
  return {
    bg: '#090D0C',
    surface: '#111816',
    surfaceAlt: '#17211E',
    border: '#263631',
    textPrimary: '#F3F7F5',
    textSecondary: '#A5B5AE',
    accent: chosen.accent,
    accentSecondary: chosen.secondary,
    accentSoft: chosen.softDark,
    gridStroke: '#17201D',
  };
}

function cleanText(raw: string): string {
  return raw.replace(/\u2014/g, ', ').trim();
}

function drawRoundRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
): void {
  ctx.beginPath();
  ctx.roundRect(x, y, w, h, r);
}

function wrapCanvasText(
  ctx: CanvasRenderingContext2D,
  text: string,
  maxWidth: number,
  maxLines: number,
): string[] {
  const words = cleanText(text).split(/\s+/).filter(Boolean);
  if (words.length === 0) return [];
  const lines: string[] = [];
  let line = '';
  for (const word of words) {
    const test = line ? `${line} ${word}` : word;
    if (ctx.measureText(test).width > maxWidth && line) {
      lines.push(line);
      if (lines.length >= maxLines) return lines;
      line = word;
    } else {
      line = test;
    }
  }
  if (line && lines.length < maxLines) {
    lines.push(line);
  }
  return lines;
}

function drawMotifPanel(
  ctx: CanvasRenderingContext2D,
  motif: string,
  p: BlogPalette,
): void {
  drawRoundRect(ctx, 970, 200, 490, 405, 24);
  ctx.fillStyle = p.surfaceAlt;
  ctx.fill();
  ctx.lineWidth = 2.5;
  ctx.strokeStyle = p.border;
  ctx.stroke();

  if (motif === 'growth-chart') {
    ctx.strokeStyle = p.border;
    ctx.lineWidth = 1.5;
    for (const y of [360, 440, 520]) {
      ctx.beginPath();
      ctx.moveTo(1015, y);
      ctx.lineTo(1415, y);
      ctx.stroke();
    }
    const bars = [
      { x: 1035, h: 80, color: p.border },
      { x: 1105, h: 125, color: p.accentSoft },
      { x: 1175, h: 175, color: p.accentSecondary },
      { x: 1245, h: 220, color: p.accent },
      { x: 1315, h: 270, color: p.accent },
    ];
    for (const b of bars) {
      drawRoundRect(ctx, b.x, 525 - b.h, 46, b.h, 8);
      ctx.fillStyle = b.color;
      ctx.fill();
    }
    ctx.beginPath();
    ctx.moveTo(1058, 430);
    ctx.lineTo(1128, 390);
    ctx.lineTo(1198, 340);
    ctx.lineTo(1268, 295);
    ctx.lineTo(1338, 245);
    ctx.lineTo(1408, 228);
    ctx.strokeStyle = p.accent;
    ctx.lineWidth = 5;
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    ctx.stroke();
    return;
  }

  if (motif === 'security-shield') {
    ctx.beginPath();
    ctx.moveTo(1215, 242);
    ctx.lineTo(1335, 290);
    ctx.lineTo(1335, 396);
    ctx.bezierCurveTo(1335, 476, 1280, 536, 1215, 566);
    ctx.bezierCurveTo(1150, 536, 1095, 476, 1095, 396);
    ctx.lineTo(1095, 290);
    ctx.closePath();
    ctx.fillStyle = p.accentSoft;
    ctx.fill();
    ctx.lineWidth = 4;
    ctx.strokeStyle = p.accent;
    ctx.stroke();

    drawRoundRect(ctx, 1176, 386, 78, 62, 12);
    ctx.fillStyle = p.accent;
    ctx.fill();
    ctx.beginPath();
    ctx.arc(1215, 386, 22, Math.PI, 0);
    ctx.lineWidth = 7;
    ctx.strokeStyle = p.accentSecondary;
    ctx.stroke();
    ctx.beginPath();
    ctx.arc(1215, 417, 8, 0, Math.PI * 2);
    ctx.fillStyle = p.surface;
    ctx.fill();
    return;
  }

  if (motif === 'mobile-pwa') {
    drawRoundRect(ctx, 1080, 178, 270, 465, 32);
    ctx.fillStyle = p.surface;
    ctx.fill();
    ctx.lineWidth = 4;
    ctx.strokeStyle = p.accent;
    ctx.stroke();

    drawRoundRect(ctx, 1106, 222, 218, 92, 16);
    ctx.fillStyle = p.accentSoft;
    ctx.fill();
    drawRoundRect(ctx, 1106, 332, 102, 94, 14);
    ctx.fillStyle = p.surfaceAlt;
    ctx.fill();
    drawRoundRect(ctx, 1222, 332, 102, 94, 14);
    ctx.fillStyle = p.surfaceAlt;
    ctx.fill();
    drawRoundRect(ctx, 1138, 532, 154, 44, 22);
    ctx.fillStyle = p.accentSecondary;
    ctx.fill();
    return;
  }

  if (motif === 'cloud-server') {
    const rowsY = [222, 350, 478];
    for (const [idx, y] of rowsY.entries()) {
      drawRoundRect(ctx, 998, y, 434, 102, 16);
      ctx.fillStyle = p.surface;
      ctx.fill();
      ctx.lineWidth = 2;
      ctx.strokeStyle = idx === 0 ? p.accent : p.border;
      ctx.stroke();
      ctx.beginPath();
      ctx.arc(1044, y + 51, 13, 0, Math.PI * 2);
      ctx.fillStyle = idx === 1 ? p.accentSecondary : p.accent;
      ctx.fill();
      drawRoundRect(ctx, 1078, y + 36, 185, 13, 6);
      ctx.fillStyle = p.textPrimary;
      ctx.fill();
      drawRoundRect(ctx, 1078, y + 59, 125, 10, 5);
      ctx.fillStyle = p.border;
      ctx.fill();
    }
    return;
  }

  if (motif === 'video-studio') {
    drawRoundRect(ctx, 1005, 228, 420, 224, 16);
    ctx.fillStyle = p.surface;
    ctx.fill();
    ctx.lineWidth = 2;
    ctx.strokeStyle = p.border;
    ctx.stroke();
    ctx.beginPath();
    ctx.arc(1215, 340, 42, 0, Math.PI * 2);
    ctx.fillStyle = p.accentSoft;
    ctx.fill();
    ctx.strokeStyle = p.accent;
    ctx.lineWidth = 2.5;
    ctx.stroke();
    ctx.beginPath();
    ctx.moveTo(1202, 320);
    ctx.lineTo(1202, 360);
    ctx.lineTo(1238, 340);
    ctx.closePath();
    ctx.fillStyle = p.accent;
    ctx.fill();
    drawRoundRect(ctx, 1005, 478, 125, 34, 8);
    ctx.fillStyle = p.accent;
    ctx.fill();
    drawRoundRect(ctx, 1142, 478, 155, 34, 8);
    ctx.fillStyle = p.accentSecondary;
    ctx.fill();
    drawRoundRect(ctx, 1309, 478, 116, 34, 8);
    ctx.fillStyle = p.accentSoft;
    ctx.fill();
    return;
  }

  // Default & technical motifs (grid-browser, code-speed, design-system, seo-compass)
  drawRoundRect(ctx, 998, 226, 434, 52, 16);
  ctx.fillStyle = p.surface;
  ctx.fill();
  ctx.lineWidth = 2;
  ctx.strokeStyle = p.border;
  ctx.stroke();
  for (const [idx, color] of [p.accentSecondary, p.accent, p.border].entries()) {
    ctx.beginPath();
    ctx.arc(1030 + idx * 24, 252, 7, 0, Math.PI * 2);
    ctx.fillStyle = color;
    ctx.fill();
  }
  drawRoundRect(ctx, 998, 296, 434, 122, 16);
  ctx.fillStyle = p.surface;
  ctx.fill();
  ctx.strokeStyle = p.accent;
  ctx.stroke();
  drawRoundRect(ctx, 1024, 322, 200, 18, 9);
  ctx.fillStyle = p.accent;
  ctx.fill();
  drawRoundRect(ctx, 1024, 356, 300, 13, 6);
  ctx.fillStyle = p.textSecondary;
  ctx.fill();
  drawRoundRect(ctx, 998, 436, 206, 140, 16);
  ctx.fillStyle = p.surface;
  ctx.fill();
  ctx.strokeStyle = p.border;
  ctx.stroke();
  drawRoundRect(ctx, 1226, 436, 206, 140, 16);
  ctx.fillStyle = p.surface;
  ctx.fill();
  ctx.stroke();
}

/** Renders a 1600x900 editorial blog cover WebP image using AI art direction tokens. */
export async function renderBlogStudioCover(
  direction: BlogCoverArtDirection,
  theme: BlogStudioTheme = 'dark',
  filenameBase = 'blog-cover-ai',
): Promise<File> {
  if (typeof document !== 'undefined' && 'fonts' in document) {
    try {
      await document.fonts.ready;
    } catch {
      // Fonts may fail cleanly offline; system sans fallback handles it
    }
  }

  const canvas = document.createElement('canvas');
  canvas.width = CANVAS_W;
  canvas.height = CANVAS_H;
  const ctx = canvas.getContext('2d');
  if (!ctx) {
    throw new Error('Browser tidak mendukung Canvas 2D untuk merender cover studio.');
  }

  const p = getPalette(direction.palette, theme);

  // Background fill + subtle architectural grid + atmospheric glows
  ctx.fillStyle = p.bg;
  ctx.fillRect(0, 0, CANVAS_W, CANVAS_H);

  ctx.strokeStyle = p.gridStroke;
  ctx.lineWidth = 1;
  for (let x = 0; x <= CANVAS_W; x += 48) {
    ctx.beginPath();
    ctx.moveTo(x, 0);
    ctx.lineTo(x, CANVAS_H);
    ctx.stroke();
  }
  for (let y = 0; y <= CANVAS_H; y += 48) {
    ctx.beginPath();
    ctx.moveTo(0, y);
    ctx.lineTo(CANVAS_W, y);
    ctx.stroke();
  }

  const glowLeft = ctx.createRadialGradient(280, 200, 10, 280, 200, 680);
  glowLeft.addColorStop(0, `${p.accent}33`);
  glowLeft.addColorStop(1, 'transparent');
  ctx.fillStyle = glowLeft;
  ctx.fillRect(0, 0, CANVAS_W, CANVAS_H);

  const glowRight = ctx.createRadialGradient(1280, 520, 10, 1280, 520, 620);
  glowRight.addColorStop(0, `${p.accentSecondary}2b`);
  glowRight.addColorStop(1, 'transparent');
  ctx.fillStyle = glowRight;
  ctx.fillRect(0, 0, CANVAS_W, CANVAS_H);

  // Outer studio frame
  drawRoundRect(ctx, 48, 48, 1504, 804, 34);
  ctx.lineWidth = 2;
  ctx.strokeStyle = p.border;
  ctx.stroke();

  // Eyebrow pill
  const eyebrow = cleanText(direction.eyebrow || 'EKALLIPTUS JOURNAL').toUpperCase();
  ctx.font = `700 16px ${SANS_FONT}`;
  const eyebrowW = Math.min(340, Math.max(170, Math.ceil(ctx.measureText(eyebrow).width) + 74));
  drawRoundRect(ctx, 110, 136, eyebrowW, 44, 22);
  ctx.fillStyle = p.accentSoft;
  ctx.fill();
  ctx.lineWidth = 1.5;
  ctx.strokeStyle = p.accent;
  ctx.stroke();
  ctx.beginPath();
  ctx.arc(138, 158, 6, 0, Math.PI * 2);
  ctx.fillStyle = p.accent;
  ctx.fill();
  ctx.fillStyle = p.textPrimary;
  ctx.textBaseline = 'middle';
  ctx.fillText(eyebrow, 156, 158);

  // Top-right metric badge
  const badge = cleanText(direction.metric_badge || 'EDISI 2026').toUpperCase();
  ctx.font = `700 16px ${MONO_FONT}`;
  const badgeW = Math.min(260, Math.max(130, Math.ceil(ctx.measureText(badge).width) + 44));
  const badgeX = 1460 - badgeW;
  drawRoundRect(ctx, badgeX, 136, badgeW, 42, 14);
  ctx.fillStyle = p.surfaceAlt;
  ctx.fill();
  ctx.lineWidth = 1.5;
  ctx.strokeStyle = p.accent;
  ctx.stroke();
  ctx.fillStyle = p.accent;
  ctx.textAlign = 'center';
  ctx.fillText(badge, badgeX + badgeW / 2, 157);
  ctx.textAlign = 'left';

  // Left display headline
  ctx.font = `800 54px ${DISPLAY_FONT}`;
  ctx.fillStyle = p.textPrimary;
  const headlineLines = wrapCanvasText(ctx, direction.headline, 780, 3);
  let cursorY = 258;
  for (const line of headlineLines) {
    ctx.fillText(line, 110, cursorY);
    cursorY += 66;
  }

  // Left subtitle
  cursorY += 14;
  ctx.font = `500 24px ${SANS_FONT}`;
  ctx.fillStyle = p.textSecondary;
  const subLines = wrapCanvasText(ctx, direction.subtitle, 760, 2);
  for (const line of subLines) {
    ctx.fillText(line, 110, cursorY);
    cursorY += 36;
  }

  // Tag / accent chips
  cursorY += 26;
  ctx.font = `600 16px ${SANS_FONT}`;
  let chipX = 110;
  for (const chipRaw of direction.accent_chips.slice(0, 3)) {
    const chip = cleanText(chipRaw);
    if (!chip) continue;
    const chipW = Math.min(240, Math.max(88, Math.ceil(ctx.measureText(chip).width) + 38));
    if (chipX + chipW > 890) break;
    drawRoundRect(ctx, chipX, cursorY, chipW, 40, 20);
    ctx.fillStyle = p.surfaceAlt;
    ctx.fill();
    ctx.lineWidth = 1.5;
    ctx.strokeStyle = p.border;
    ctx.stroke();
    ctx.fillStyle = p.textPrimary;
    ctx.textAlign = 'center';
    ctx.fillText(chip, chipX + chipW / 2, cursorY + 20);
    ctx.textAlign = 'left';
    chipX += chipW + 12;
  }

  // Right motif showcase
  drawMotifPanel(ctx, direction.motif, p);

  // Footer attribution bar
  ctx.beginPath();
  ctx.moveTo(110, 744);
  ctx.lineTo(1490, 744);
  ctx.strokeStyle = p.border;
  ctx.lineWidth = 1.5;
  ctx.stroke();

  ctx.beginPath();
  ctx.arc(126, 792, 13, 0, Math.PI * 2);
  ctx.fillStyle = p.accent;
  ctx.fill();
  ctx.font = `700 20px ${DISPLAY_FONT}`;
  ctx.fillStyle = p.textPrimary;
  ctx.fillText('Ekalliptus Digital Journal', 154, 792);

  ctx.font = `600 18px ${MONO_FONT}`;
  ctx.fillStyle = p.textSecondary;
  ctx.textAlign = 'right';
  ctx.fillText('ekalliptus.com/id/blog', 1490, 792);
  ctx.textAlign = 'left';

  const slugName = cleanText(filenameBase)
    .toLowerCase()
    .replace(/[^a-z0-9-]+/g, '-')
    .replace(/^-+|-+$/g, '') || 'blog-cover-ai';

  const blob = await new Promise<Blob | null>((resolve) => {
    canvas.toBlob((res) => resolve(res), 'image/webp', 0.92);
  });
  if (blob) {
    return new File([blob], `${slugName}.webp`, { type: 'image/webp' });
  }
  const pngBlob = await new Promise<Blob | null>((resolve) => {
    canvas.toBlob((res) => resolve(res), 'image/png');
  });
  if (!pngBlob) {
    throw new Error('Gagal mengonversi Canvas cover menjadi file gambar.');
  }
  return new File([pngBlob], `${slugName}.png`, { type: 'image/png' });
}
