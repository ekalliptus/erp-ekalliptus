<script setup lang="ts">
import {
  extractPublicUrlFromText,
  hasPermission,
  PORTFOLIO_AVAILABILITY_STATUSES,
  PORTFOLIO_CATEGORIES,
  PORTFOLIO_OFFER_TYPES,
  type PortfolioAvailabilityStatus,
  type PortfolioCategory,
  type PortfolioOfferType,
  type PortfolioPriceType,
} from '@ekalliptus/contracts';
import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query';
import {
  Briefcase,
  Check,
  ExternalLink,
  Eye,
  EyeOff,
  ImagePlus,
  MonitorSmartphone,
  Pencil,
  Plus,
  RotateCcw,
  Search,
  SlidersHorizontal,
  Star,
  Trash2,
  Upload,
} from 'lucide-vue-next';
import { computed, onUnmounted, ref, useId } from 'vue';
import { RouterLink } from 'vue-router';
import { ModulePageSkeleton } from '../components/Skeleton.ts';
import SlideOver from '../components/SlideOver.vue';
import { EmptyState, ErrorState } from '../components/StateViews.ts';
import { StatusBadge, type BadgeTone } from '../components/statusBadge.ts';
import {
  erpApi,
  uploadFileViaPresign,
  type CapturePortfolioDemoResponse,
  type CreatePortfolioPayload,
  type MeResponse,
  type PortfolioProjectRow,
  type UpdatePortfolioPayload,
} from '../lib/api.ts';
import { formatDateTimeId, formatRupiah } from '../lib/format.ts';
import { useCurrentMe } from '../lib/me.ts';
import {
  renderLiveMobileShowcaseSlide,
  renderStudioCoverSlide,
  renderStudioHighlightsSlide,
  renderStudioOverviewSlide,
  renderStudioStackSpecSlide,
  type PortfolioStudioInput,
  type StudioTheme,
} from '../lib/portfolioStudioMedia.ts';

interface AutofillSnapshot {
  title: string;
  slug: string;
  slugLockedManual: boolean;
  tagline: string;
  summary: string;
  category: PortfolioCategory;
  offerType: PortfolioOfferType;
  availabilityStatus: PortfolioAvailabilityStatus;
  priceType: PortfolioPriceType;
  priceAmount: string;
  deliveryEstimate: string;
  clientName: string;
  demoUrl: string;
  techStackText: string;
  highlightsText: string;
  whatsappPrefill: string;
  coverImageKey: string | null;
  coverPreviewSrc: string | null;
  coverImageUrl: string;
  galleryKeys: string[];
  galleryPreviewSrcs: string[];
  galleryUrlsText: string;
}

interface HybridMediaDraft {
  title?: string;
  slug?: string;
  tagline?: string;
  summary?: string;
  category?: PortfolioCategory;
  offerType?: PortfolioOfferType;
  availabilityStatus?: PortfolioAvailabilityStatus;
  priceType?: PortfolioPriceType;
  priceAmount?: string;
  deliveryEstimate?: string;
  clientName?: string;
  demoUrl?: string;
  techStackText?: string;
  highlightsText?: string;
  coverImageKey?: string | null;
  coverImageUrl?: string;
  galleryKeys?: string[];
  galleryUrlsText?: string;
}

const CATEGORY_LABELS: Record<PortfolioCategory, string> = {
  website: 'Website',
  mobile_app: 'Mobile App',
  web_mobile: 'Website & Mobile',
  desktop: 'Desktop',
  desktop_mobile: 'Desktop & Mobile',
  erp_system: 'Sistem ERP',
  ui_ux: 'Desain UI/UX',
  automation: 'Otomasi & Bot',
  other: 'Solusi Lainnya',
};

const OFFER_LABELS: Record<PortfolioOfferType, string> = {
  hybrid: 'Hybrid (Siap Beli + Custom)',
  ready_to_buy: 'Produk Siap Pakai',
  custom_similar: 'Pesan Versi Custom',
};

const AVAILABILITY_META: Record<PortfolioAvailabilityStatus, { label: string; tone: BadgeTone }> = {
  available: { label: 'Siap Pakai', tone: 'success' },
  custom_only: { label: 'Khusus Custom', tone: 'info' },
  sold: { label: 'Terjual', tone: 'warning' },
};

const PRICE_TYPE_LABELS: Record<PortfolioPriceType, string> = {
  negotiable: 'Tanpa Harga (Sembunyikan)',
  starting_from: 'Mulai Dari (Opsional)',
  fixed: 'Harga Pasti (Opsional)',
};

const PRICE_TYPE_ORDER: readonly PortfolioPriceType[] = [
  'negotiable',
  'starting_from',
  'fixed',
];

function toSlugPreview(raw: string): string {
  return raw
    .toLowerCase()
    .normalize('NFKD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 96);
}

function formatPortfolioPricePreview(
  priceType: PortfolioPriceType,
  priceDigits: string,
): string | null {
  const numeric = priceDigits.replace(/\D/g, '');
  if (priceType === 'negotiable' || !numeric || BigInt(numeric) <= 0n) return null;
  const formatted = formatRupiah(numeric);
  return priceType === 'starting_from' ? `Mulai ${formatted}` : formatted;
}

function formatCardPrice(item: PortfolioProjectRow): string | null {
  if (item.price_type === 'negotiable' || !item.price_amount || BigInt(item.price_amount) <= 0n) {
    return null;
  }
  const formatted = formatRupiah(item.price_amount);
  return item.price_type === 'starting_from' ? `Mulai ${formatted}` : formatted;
}

const props = defineProps<{ me?: MeResponse }>();
const fallbackMe = props.me ? null : useCurrentMe();
const me = computed(() => props.me ?? fallbackMe!.value);

const queryClient = useQueryClient();
const baseId = useId();

const canView = computed(() => hasPermission(me.value.permissions, 'portfolio', 'view'));
const canCreate = computed(() => hasPermission(me.value.permissions, 'portfolio', 'create'));
const canUpdate = computed(() => hasPermission(me.value.permissions, 'portfolio', 'update'));
const canDelete = computed(() => hasPermission(me.value.permissions, 'portfolio', 'delete'));
const canManageAi = computed(() => hasPermission(me.value.permissions, 'ai', 'view'));
const canAutofill = computed(
  () => canCreate.value || canUpdate.value || hasPermission(me.value.permissions, 'ai', 'update'),
);

const searchQuery = ref('');
const statusFilter = ref<'all' | 'published' | 'draft'>('all');
const categoryFilter = ref<'all' | PortfolioCategory>('all');
const feedback = ref<{ kind: 'success' | 'error'; text: string } | null>(null);
const confirmDeleteId = ref<string | null>(null);

const drawerOpen = ref(false);
const editing = ref<PortfolioProjectRow | null>(null);
const slugLockedManual = ref(false);

const title = ref('');
const slug = ref('');
const tagline = ref('');
const summary = ref('');
const category = ref<PortfolioCategory>('website');
const offerType = ref<PortfolioOfferType>('hybrid');
const availabilityStatus = ref<PortfolioAvailabilityStatus>('available');
const priceType = ref<PortfolioPriceType>('negotiable');
const priceAmount = ref('');
const originalPriceAmount = ref('');
const clientName = ref('');
const deliveryEstimate = ref('');
const demoUrl = ref('');
const coverImageKey = ref<string | null>(null);
const coverPreviewSrc = ref<string | null>(null);
const coverImageUrl = ref('');
const galleryKeys = ref<string[]>([]);
const galleryPreviewSrcs = ref<string[]>([]);
const galleryUrlsText = ref('');
const techStackText = ref('');
const highlightsText = ref('');
const whatsappPrefill = ref('');
const isFeatured = ref(false);
const isPublished = ref(true);
const sortOrder = ref('0');
const uploadingCover = ref(false);
const uploadingGallery = ref(false);
const autoGenerateMediaWithAi = ref(true);
const studioTheme = ref<StudioTheme>('dark');
const generatingMedia = ref(false);
const mediaProgress = ref<string | null>(null);
const mediaFeedback = ref<{ kind: 'success' | 'info' | 'error'; text: string } | null>(null);
const formError = ref<string | null>(null);
const autofillBrief = ref('');
const autofillMode = ref<'overwrite' | 'fill_empty'>('overwrite');
const autofillFeedback = ref<{ kind: 'success' | 'error'; text: string } | null>(null);
const preAutofillSnapshot = ref<AutofillSnapshot | null>(null);

const trackedBlobUrls = new Set<string>();

function trackBlobUrl(blobUrl: string): string {
  trackedBlobUrls.add(blobUrl);
  return blobUrl;
}

function releaseAllBlobUrls(): void {
  for (const url of trackedBlobUrls) {
    URL.revokeObjectURL(url);
  }
  trackedBlobUrls.clear();
}

onUnmounted(() => {
  releaseAllBlobUrls();
});

const portfolioQuery = useQuery({
  queryKey: ['portfolio', 'list'],
  queryFn: () => erpApi.portfolio.list(),
  enabled: canView,
});

async function invalidatePortfolio(): Promise<void> {
  await queryClient.invalidateQueries({ queryKey: ['portfolio'] });
}

function resetForm(): void {
  releaseAllBlobUrls();
  editing.value = null;
  slugLockedManual.value = false;
  title.value = '';
  slug.value = '';
  tagline.value = '';
  summary.value = '';
  category.value = 'website';
  offerType.value = 'hybrid';
  availabilityStatus.value = 'available';
  priceType.value = 'negotiable';
  priceAmount.value = '';
  originalPriceAmount.value = '';
  clientName.value = '';
  deliveryEstimate.value = '';
  demoUrl.value = '';
  coverImageKey.value = null;
  coverPreviewSrc.value = null;
  coverImageUrl.value = '';
  galleryKeys.value = [];
  galleryPreviewSrcs.value = [];
  galleryUrlsText.value = '';
  techStackText.value = '';
  highlightsText.value = '';
  whatsappPrefill.value = '';
  isFeatured.value = false;
  isPublished.value = true;
  sortOrder.value = '0';
  autoGenerateMediaWithAi.value = true;
  generatingMedia.value = false;
  mediaProgress.value = null;
  mediaFeedback.value = null;
  formError.value = null;
  autofillBrief.value = '';
  autofillMode.value = 'overwrite';
  autofillFeedback.value = null;
  preAutofillSnapshot.value = null;
}

function openCreateDrawer(): void {
  resetForm();
  drawerOpen.value = true;
}

function closeDrawer(): void {
  drawerOpen.value = false;
  resetForm();
}

function openEditDrawer(row: PortfolioProjectRow): void {
  releaseAllBlobUrls();
  editing.value = row;
  slugLockedManual.value = true;
  autofillBrief.value = '';
  autofillMode.value = 'fill_empty';
  autofillFeedback.value = null;
  preAutofillSnapshot.value = null;
  title.value = row.title;
  slug.value = row.slug;
  tagline.value = row.tagline;
  summary.value = row.summary;
  category.value = row.category;
  offerType.value = row.offer_type;
  availabilityStatus.value = row.availability_status;
  priceType.value = row.price_type;
  priceAmount.value = row.price_amount ?? '';
  originalPriceAmount.value = row.original_price_amount ?? '';
  clientName.value = row.client_name ?? '';
  deliveryEstimate.value = row.delivery_estimate ?? '';
  demoUrl.value = row.demo_url ?? '';
  coverImageKey.value = row.cover_image_key ?? null;
  coverPreviewSrc.value = row.cover_preview_url ?? row.cover_image_url ?? null;
  coverImageUrl.value = row.cover_image_url ?? '';
  galleryKeys.value = row.gallery_image_keys ?? [];
  const keyPreviewCount = (row.gallery_image_keys ?? []).length;
  galleryPreviewSrcs.value = (row.gallery_preview_urls ?? []).slice(0, keyPreviewCount);
  galleryUrlsText.value = (row.gallery_image_urls ?? []).join('\n');
  techStackText.value = (row.tech_stack ?? []).join(', ');
  highlightsText.value = (row.highlights ?? []).join('\n');
  whatsappPrefill.value = row.whatsapp_prefill ?? '';
  isFeatured.value = row.is_featured;
  isPublished.value = row.is_published;
  sortOrder.value = String(row.sort_order ?? 0);
  const hasExistingMedia = Boolean(
    row.cover_image_key ||
      row.cover_image_url ||
      (row.gallery_image_keys?.length ?? 0) > 0 ||
      (row.gallery_image_urls?.length ?? 0) > 0,
  );
  autoGenerateMediaWithAi.value = !hasExistingMedia;
  generatingMedia.value = false;
  mediaProgress.value = null;
  mediaFeedback.value = null;
  formError.value = null;
  drawerOpen.value = true;
}

const createMut = useMutation({
  mutationFn: erpApi.portfolio.create,
  onSuccess: async (res) => {
    await invalidatePortfolio();
    drawerOpen.value = false;
    resetForm();
    feedback.value = {
      kind: 'success',
      text: res.item.is_published
        ? `Project "${res.item.title}" berhasil disimpan & ditayangkan ke ekalliptus.com.`
        : `Project "${res.item.title}" berhasil disimpan sebagai draft.`,
    };
  },
  onError: (err) => {
    formError.value = (err as Error).message;
  },
});

const updateMut = useMutation({
  mutationFn: ({ id, payload }: { id: string; payload: UpdatePortfolioPayload }) =>
    erpApi.portfolio.update(id, payload),
  onSuccess: async (res) => {
    await invalidatePortfolio();
    if (drawerOpen.value) {
      drawerOpen.value = false;
      resetForm();
    }
    feedback.value = {
      kind: 'success',
      text: `Perubahan project "${res.item.title}" tersimpan.`,
    };
  },
  onError: (err) => {
    const msg = (err as Error).message;
    if (drawerOpen.value) formError.value = msg;
    else feedback.value = { kind: 'error', text: msg };
  },
});

const deleteMut = useMutation({
  mutationFn: erpApi.portfolio.remove,
  onSuccess: async () => {
    await invalidatePortfolio();
    confirmDeleteId.value = null;
    feedback.value = { kind: 'success', text: 'Project portofolio berhasil dihapus.' };
  },
  onError: (err) => {
    confirmDeleteId.value = null;
    feedback.value = { kind: 'error', text: (err as Error).message };
  },
});

async function runHybridMediaGeneration(opts: {
  scope: 'all' | 'cover' | 'gallery';
  fillEmptyOnly?: boolean;
  draft?: HybridMediaDraft;
}): Promise<void> {
  if (generatingMedia.value) return;

  const effTitle = (opts.draft?.title ?? title.value).trim();
  const detectedBriefUrl = extractPublicUrlFromText(autofillBrief.value) || '';
  const effDemo = (opts.draft?.demoUrl ?? demoUrl.value).trim() || detectedBriefUrl;
  if (effDemo && !demoUrl.value.trim()) {
    demoUrl.value = effDemo;
  }
  if (effTitle.length < 3 && !effDemo) {
    mediaFeedback.value = {
      kind: 'error',
      text: 'Isi Judul Project (minimal 3 karakter) atau URL Live Demo terlebih dahulu.',
    };
    return;
  }

  const curCoverKey =
    opts.draft?.coverImageKey !== undefined ? opts.draft.coverImageKey : coverImageKey.value;
  const curCoverUrl =
    opts.draft?.coverImageUrl !== undefined ? opts.draft.coverImageUrl : coverImageUrl.value;
  const curGalleryKeys =
    opts.draft?.galleryKeys !== undefined ? opts.draft.galleryKeys : galleryKeys.value;
  const curGalleryUrlsText =
    opts.draft?.galleryUrlsText !== undefined
      ? opts.draft.galleryUrlsText
      : galleryUrlsText.value;

  const needCover =
    (opts.scope === 'all' || opts.scope === 'cover') &&
    (!opts.fillEmptyOnly || (!curCoverKey && !curCoverUrl.trim()));
  const needGallery =
    (opts.scope === 'all' || opts.scope === 'gallery') &&
    (!opts.fillEmptyOnly || (curGalleryKeys.length === 0 && !curGalleryUrlsText.trim()));

  if (!needCover && !needGallery) {
    mediaFeedback.value = {
      kind: 'info',
      text: 'Cover dan galeri sudah terisi; mode isi kolom kosong dilewati.',
    };
    return;
  }

  const effSlugRaw = (opts.draft?.slug ?? slug.value).trim();
  const effSlug =
    (effSlugRaw ? toSlugPreview(effSlugRaw) : toSlugPreview(effTitle)) || 'project-ekalliptus';
  const effCategory = opts.draft?.category ?? category.value;
  const effOffer = opts.draft?.offerType ?? offerType.value;
  const effAvail = opts.draft?.availabilityStatus ?? availabilityStatus.value;
  const effPriceType = opts.draft?.priceType ?? priceType.value;
  const effPriceAmount = opts.draft?.priceAmount ?? priceAmount.value;

  const studioInput: PortfolioStudioInput = {
    title: effTitle || effSlug,
    slug: effSlug,
    tagline: (opts.draft?.tagline ?? tagline.value).trim(),
    summary: (opts.draft?.summary ?? summary.value).trim(),
    category: effCategory,
    categoryLabel: CATEGORY_LABELS[effCategory],
    offerType: effOffer,
    offerLabel: OFFER_LABELS[effOffer],
    availabilityStatus: effAvail,
    availabilityLabel: AVAILABILITY_META[effAvail].label,
    priceLabel: formatPortfolioPricePreview(effPriceType, effPriceAmount),
    deliveryEstimate: (opts.draft?.deliveryEstimate ?? deliveryEstimate.value).trim(),
    clientName: (opts.draft?.clientName ?? clientName.value).trim(),
    demoUrl: effDemo,
    techStack: (opts.draft?.techStackText ?? techStackText.value)
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean)
      .slice(0, 12),
    highlights: (opts.draft?.highlightsText ?? highlightsText.value)
      .split(/\r?\n/)
      .map((s) => s.trim())
      .filter(Boolean)
      .slice(0, 10),
  };

  let hasValidHttpsDemo = false;
  if (effDemo) {
    try {
      const parsed = new URL(effDemo);
      hasValidHttpsDemo = parsed.protocol === 'https:' && parsed.hostname.length > 0;
    } catch {
      hasValidHttpsDemo = false;
    }
  }

  formError.value = null;
  mediaFeedback.value = null;
  generatingMedia.value = true;

  const summaryNotes: string[] = [];
  const fallbackWarnings: string[] = [];

  try {
    let captureRes: CapturePortfolioDemoResponse | null = null;
    if (hasValidHttpsDemo) {
      const variants: Array<'desktop' | 'mobile'> = [];
      if (needCover) variants.push('desktop');
      if (needGallery) variants.push('mobile');
      mediaProgress.value = 'Memotret screenshot live dari URL demo...';
      try {
        captureRes = await erpApi.portfolio.captureDemo({
          demo_url: effDemo,
          variants,
        });
      } catch (err) {
        fallbackWarnings.push((err as Error).message);
      }
    } else if (effDemo) {
      fallbackWarnings.push(
        'URL Live Demo harus diawali https:// agar bisa di-capture; memakai Studio Showcase.',
      );
    }

    if (needCover) {
      if (captureRes?.desktop?.ok) {
        coverImageKey.value = captureRes.desktop.object_key;
        coverPreviewSrc.value = captureRes.desktop.preview_url;
        coverImageUrl.value = '';
        summaryNotes.push(`Cover: Screenshot Live Desktop (${captureRes.desktop.provider})`);
      } else {
        if (captureRes?.desktop && !captureRes.desktop.ok) {
          fallbackWarnings.push(`Live desktop gagal (${captureRes.desktop.reason})`);
        }
        mediaProgress.value = 'Merender Cover Studio Showcase...';
        const coverFile = await renderStudioCoverSlide(studioInput, studioTheme.value);
        mediaProgress.value = 'Mengunggah Cover ke Storage...';
        const key = await uploadFileViaPresign('portfolio', coverFile);
        coverImageKey.value = key;
        coverPreviewSrc.value = trackBlobUrl(URL.createObjectURL(coverFile));
        coverImageUrl.value = '';
        summaryNotes.push('Cover: Studio Showcase');
      }
    }

    if (needGallery) {
      const uploadedKeys: string[] = [];
      const localUrls: string[] = [];
      const galleryParts: string[] = [];

      let slide1: File;
      if (captureRes?.mobile?.ok) {
        mediaProgress.value = 'Menyusun Slide Mobile Live...';
        try {
          slide1 = await renderLiveMobileShowcaseSlide(
            studioInput,
            captureRes.mobile.data_url,
            studioTheme.value,
          );
          galleryParts.push(`Mobile Live (${captureRes.mobile.provider})`);
        } catch {
          slide1 = await renderStudioOverviewSlide(studioInput, studioTheme.value);
          galleryParts.push('Ringkasan Studio');
        }
      } else {
        if (captureRes?.mobile && !captureRes.mobile.ok) {
          fallbackWarnings.push(`Live mobile gagal (${captureRes.mobile.reason})`);
        }
        mediaProgress.value = 'Merender Slide Ringkasan Studio...';
        slide1 = await renderStudioOverviewSlide(studioInput, studioTheme.value);
        galleryParts.push('Ringkasan Studio');
      }
      mediaProgress.value = 'Mengunggah slide galeri #1...';
      uploadedKeys.push(await uploadFileViaPresign('portfolio', slide1));
      localUrls.push(trackBlobUrl(URL.createObjectURL(slide1)));

      if (captureRes?.subpage?.ok) {
        uploadedKeys.push(captureRes.subpage.object_key);
        localUrls.push(captureRes.subpage.preview_url);
        galleryParts.push('Subpage Live');
      } else {
        mediaProgress.value = 'Merender & mengunggah slide galeri #2...';
        const slide2 = await renderStudioHighlightsSlide(studioInput, studioTheme.value);
        uploadedKeys.push(await uploadFileViaPresign('portfolio', slide2));
        localUrls.push(trackBlobUrl(URL.createObjectURL(slide2)));
        galleryParts.push('Fitur Studio');
      }

      if (captureRes?.og_image?.ok) {
        uploadedKeys.push(captureRes.og_image.object_key);
        localUrls.push(captureRes.og_image.preview_url);
        galleryParts.push('Banner OG Situs');
      } else {
        mediaProgress.value = 'Merender & mengunggah slide galeri #3...';
        const slide3 = await renderStudioStackSpecSlide(studioInput, studioTheme.value);
        uploadedKeys.push(await uploadFileViaPresign('portfolio', slide3));
        localUrls.push(trackBlobUrl(URL.createObjectURL(slide3)));
        galleryParts.push('Spec Studio');
      }

      galleryKeys.value = uploadedKeys;
      galleryPreviewSrcs.value = localUrls;
      summaryNotes.push(`Galeri: ${galleryParts.join(' + ')}`);
    }

    const fallbackSuffix =
      fallbackWarnings.length > 0 ? ` Catatan fallback: ${fallbackWarnings.join('; ')}.` : '';
    mediaFeedback.value = {
      kind: fallbackWarnings.length > 0 ? 'info' : 'success',
      text: `Media selesai dibuat (${summaryNotes.join(' | ')}).${fallbackSuffix}`,
    };
  } catch (err) {
    mediaFeedback.value = {
      kind: 'error',
      text: (err as Error).message || 'Gagal membuat media otomatis.',
    };
  } finally {
    mediaProgress.value = null;
    generatingMedia.value = false;
  }
}

const autofillMut = useMutation({
  mutationFn: erpApi.ai.portfolioAutofill,
  onSuccess: (res) => {
    preAutofillSnapshot.value = {
      title: title.value,
      slug: slug.value,
      slugLockedManual: slugLockedManual.value,
      tagline: tagline.value,
      summary: summary.value,
      category: category.value,
      offerType: offerType.value,
      availabilityStatus: availabilityStatus.value,
      priceType: priceType.value,
      priceAmount: priceAmount.value,
      deliveryEstimate: deliveryEstimate.value,
      clientName: clientName.value,
      demoUrl: demoUrl.value,
      techStackText: techStackText.value,
      highlightsText: highlightsText.value,
      whatsappPrefill: whatsappPrefill.value,
      coverImageKey: coverImageKey.value,
      coverPreviewSrc: coverPreviewSrc.value,
      coverImageUrl: coverImageUrl.value,
      galleryKeys: [...galleryKeys.value],
      galleryPreviewSrcs: [...galleryPreviewSrcs.value],
      galleryUrlsText: galleryUrlsText.value,
    };

    const d = res.draft;
    const overwrite = autofillMode.value === 'overwrite';

    const nextTitle = overwrite || !title.value.trim() ? d.title : title.value;
    const nextSlug =
      !slugLockedManual.value && (overwrite || !slug.value.trim()) ? d.slug : slug.value;
    const nextTagline = overwrite || !tagline.value.trim() ? d.tagline : tagline.value;
    const nextSummary = overwrite || !summary.value.trim() ? d.summary : summary.value;
    const nextCategory = overwrite ? d.category : category.value;
    const nextOfferType = overwrite ? d.offer_type : offerType.value;
    const nextAvailability = overwrite ? d.availability_status : availabilityStatus.value;
    const nextPriceType = overwrite ? d.price_type : priceType.value;
    const nextPriceAmount =
      overwrite || !priceAmount.value.trim() ? d.price_amount ?? '' : priceAmount.value;
    const nextDeliveryEstimate =
      overwrite || !deliveryEstimate.value.trim() ? d.delivery_estimate : deliveryEstimate.value;
    const nextClientName =
      overwrite || !clientName.value.trim() ? d.client_name : clientName.value;
    const extractedBriefUrl = extractPublicUrlFromText(autofillBrief.value) || '';
    const nextDemoUrl =
      overwrite || !demoUrl.value.trim()
        ? d.demo_url || extractedBriefUrl || demoUrl.value
        : demoUrl.value;
    const nextTechStackText =
      overwrite || !techStackText.value.trim() ? d.tech_stack.join(', ') : techStackText.value;
    const nextHighlightsText =
      overwrite || !highlightsText.value.trim() ? d.highlights.join('\n') : highlightsText.value;
    const nextWhatsappPrefill =
      overwrite || !whatsappPrefill.value.trim() ? d.whatsapp_prefill : whatsappPrefill.value;

    title.value = nextTitle;
    slug.value = nextSlug;
    tagline.value = nextTagline;
    summary.value = nextSummary;
    category.value = nextCategory;
    offerType.value = nextOfferType;
    availabilityStatus.value = nextAvailability;
    priceType.value = nextPriceType;
    priceAmount.value = nextPriceAmount;
    deliveryEstimate.value = nextDeliveryEstimate;
    clientName.value = nextClientName;
    demoUrl.value = nextDemoUrl;
    techStackText.value = nextTechStackText;
    highlightsText.value = nextHighlightsText;
    whatsappPrefill.value = nextWhatsappPrefill;

    let fetchedHostNote = '';
    if (res.meta.source_url_fetched) {
      try {
        fetchedHostNote = ` (membaca konten aktual dari ${new URL(res.meta.source_url_fetched).hostname})`;
      } catch {
        fetchedHostNote = ' (membaca konten aktual website demo)';
      }
    }

    autofillFeedback.value = {
      kind: 'success',
      text: `Isian berhasil dibuat via ${res.meta.provider} (${res.meta.model}) dalam ${res.meta.latency_ms} ms${fetchedHostNote}. Silakan tinjau sebelum menyimpan.`,
    };

    if (autoGenerateMediaWithAi.value) {
      void runHybridMediaGeneration({
        scope: 'all',
        fillEmptyOnly: autofillMode.value === 'fill_empty',
        draft: {
          title: nextTitle,
          slug: nextSlug,
          tagline: nextTagline,
          summary: nextSummary,
          category: nextCategory,
          offerType: nextOfferType,
          availabilityStatus: nextAvailability,
          priceType: nextPriceType,
          priceAmount: nextPriceAmount,
          deliveryEstimate: nextDeliveryEstimate,
          clientName: nextClientName,
          demoUrl: nextDemoUrl,
          techStackText: nextTechStackText,
          highlightsText: nextHighlightsText,
          coverImageKey: coverImageKey.value,
          coverImageUrl: coverImageUrl.value,
          galleryKeys: galleryKeys.value,
          galleryUrlsText: galleryUrlsText.value,
        },
      });
    }
  },
  onError: (err) => {
    autofillFeedback.value = {
      kind: 'error',
      text: (err as Error).message,
    };
  },
});

function handleRestoreAutofillSnapshot(): void {
  const snap = preAutofillSnapshot.value;
  if (!snap) return;
  title.value = snap.title;
  slug.value = snap.slug;
  slugLockedManual.value = snap.slugLockedManual;
  tagline.value = snap.tagline;
  summary.value = snap.summary;
  category.value = snap.category;
  offerType.value = snap.offerType;
  availabilityStatus.value = snap.availabilityStatus;
  priceType.value = snap.priceType;
  priceAmount.value = snap.priceAmount;
  deliveryEstimate.value = snap.deliveryEstimate;
  clientName.value = snap.clientName;
  demoUrl.value = snap.demoUrl;
  techStackText.value = snap.techStackText;
  highlightsText.value = snap.highlightsText;
  whatsappPrefill.value = snap.whatsappPrefill;
  coverImageKey.value = snap.coverImageKey;
  coverPreviewSrc.value = snap.coverPreviewSrc;
  coverImageUrl.value = snap.coverImageUrl;
  galleryKeys.value = snap.galleryKeys;
  galleryPreviewSrcs.value = snap.galleryPreviewSrcs;
  galleryUrlsText.value = snap.galleryUrlsText;
  preAutofillSnapshot.value = null;
  autofillFeedback.value = null;
  mediaFeedback.value = null;
}

const items = computed(() => portfolioQuery.data.value?.items ?? []);

const stats = computed(() => {
  let published = 0;
  let draft = 0;
  let featured = 0;
  for (const item of items.value) {
    if (item.is_published) published += 1;
    else draft += 1;
    if (item.is_featured) featured += 1;
  }
  return { total: items.value.length, published, draft, featured };
});

const filteredItems = computed(() => {
  const q = searchQuery.value.trim().toLowerCase();
  return items.value.filter((item) => {
    if (statusFilter.value === 'published' && !item.is_published) return false;
    if (statusFilter.value === 'draft' && item.is_published) return false;
    if (categoryFilter.value !== 'all' && item.category !== categoryFilter.value) return false;
    if (!q) return true;
    const inTitle = item.title.toLowerCase().includes(q);
    const inSlug = item.slug.toLowerCase().includes(q);
    const inTagline = item.tagline.toLowerCase().includes(q);
    const inStack = item.tech_stack.some((t) => t.toLowerCase().includes(q));
    return inTitle || inSlug || inTagline || inStack;
  });
});

function resetFilters(): void {
  searchQuery.value = '';
  statusFilter.value = 'all';
  categoryFilter.value = 'all';
}

async function handleCoverUpload(event: Event): Promise<void> {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = '';
  if (!file) return;
  formError.value = null;
  uploadingCover.value = true;
  try {
    const key = await uploadFileViaPresign('portfolio', file);
    coverImageKey.value = key;
    coverPreviewSrc.value = trackBlobUrl(URL.createObjectURL(file));
  } catch (err) {
    formError.value = (err as Error).message;
  } finally {
    uploadingCover.value = false;
  }
}

async function handleGalleryUpload(event: Event): Promise<void> {
  const input = event.target as HTMLInputElement;
  const files = Array.from(input.files ?? []);
  input.value = '';
  if (files.length === 0) return;

  const remaining = Math.max(0, 8 - galleryKeys.value.length);
  if (remaining === 0) {
    formError.value = 'Maksimal 8 file gambar galeri per project.';
    return;
  }

  formError.value = null;
  uploadingGallery.value = true;
  try {
    const selected = files.slice(0, remaining);
    const uploadedKeys: string[] = [];
    const localUrls: string[] = [];
    for (const file of selected) {
      const key = await uploadFileViaPresign('portfolio', file);
      uploadedKeys.push(key);
      localUrls.push(trackBlobUrl(URL.createObjectURL(file)));
    }
    galleryKeys.value = [...galleryKeys.value, ...uploadedKeys];
    galleryPreviewSrcs.value = [...galleryPreviewSrcs.value, ...localUrls];
  } catch (err) {
    formError.value = (err as Error).message;
  } finally {
    uploadingGallery.value = false;
  }
}

function handleSubmit(): void {
  formError.value = null;

  const cleanTitle = title.value.trim();
  if (cleanTitle.length < 3) {
    formError.value = 'Judul project minimal 3 karakter.';
    return;
  }

  const cleanPriceDigits = priceAmount.value.replace(/\D/g, '');
  const cleanOriginalDigits = originalPriceAmount.value.replace(/\D/g, '');
  const hasPositivePrice = Boolean(cleanPriceDigits) && BigInt(cleanPriceDigits) > 0n;
  const effectivePriceType: PortfolioPriceType =
    hasPositivePrice && priceType.value !== 'negotiable' ? priceType.value : 'negotiable';
  const cleanSort = Number.parseInt(sortOrder.value, 10);

  const techStack = techStackText.value
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean)
    .slice(0, 16);

  const highlights = highlightsText.value
    .split(/\r?\n/)
    .map((s) => s.trim())
    .filter(Boolean)
    .slice(0, 16);

  const galleryUrls = galleryUrlsText.value
    .split(/\r?\n/)
    .map((s) => s.trim())
    .filter(Boolean)
    .slice(0, 8);

  const cleanSlug = slug.value.trim() ? toSlugPreview(slug.value) : undefined;

  const payload: CreatePortfolioPayload = {
    title: cleanTitle,
    ...(cleanSlug ? { slug: cleanSlug } : {}),
    tagline: tagline.value.trim(),
    summary: summary.value.trim(),
    category: category.value,
    offer_type: offerType.value,
    availability_status: availabilityStatus.value,
    price_type: effectivePriceType,
    price_amount:
      hasPositivePrice && effectivePriceType !== 'negotiable' ? cleanPriceDigits : null,
    original_price_amount:
      hasPositivePrice && effectivePriceType !== 'negotiable' && cleanOriginalDigits
        ? cleanOriginalDigits
        : null,
    client_name: clientName.value.trim() || null,
    delivery_estimate: deliveryEstimate.value.trim() || null,
    demo_url: demoUrl.value.trim() || null,
    cover_image_key: coverImageKey.value,
    cover_image_url: coverImageUrl.value.trim() || null,
    gallery_image_keys: galleryKeys.value,
    gallery_image_urls: galleryUrls,
    tech_stack: techStack,
    highlights,
    whatsapp_prefill: whatsappPrefill.value.trim() || null,
    is_featured: isFeatured.value,
    is_published: isPublished.value,
    sort_order: Number.isFinite(cleanSort) ? cleanSort : 0,
  };

  if (editing.value) {
    updateMut.mutate({ id: editing.value.id, payload });
  } else {
    createMut.mutate(payload);
  }
}

function triggerAutofill(): void {
  autofillFeedback.value = null;
  const detectedDemoUrl =
    demoUrl.value.trim() || extractPublicUrlFromText(autofillBrief.value) || '';
  if (detectedDemoUrl && !demoUrl.value.trim()) {
    demoUrl.value = detectedDemoUrl;
  }
  autofillMut.mutate({
    brief: autofillBrief.value.trim(),
    title: title.value.trim(),
    category: category.value,
    demo_url: detectedDemoUrl,
    tech_stack_hint: techStackText.value.trim(),
    language: 'id',
  });
}

function onTitleInput(event: Event): void {
  const nextTitle = (event.target as HTMLInputElement).value;
  title.value = nextTitle;
  if (!slugLockedManual.value) {
    slug.value = toSlugPreview(nextTitle);
  }
}

function onSlugInput(event: Event): void {
  slugLockedManual.value = true;
  slug.value = (event.target as HTMLInputElement).value;
}

function onPriceAmountInput(event: Event): void {
  const input = event.target as HTMLInputElement;
  const clean = input.value.replace(/\D/g, '');
  priceAmount.value = clean;
  if (input.value !== clean) input.value = clean;
}

function onOriginalPriceAmountInput(event: Event): void {
  const input = event.target as HTMLInputElement;
  const clean = input.value.replace(/\D/g, '');
  originalPriceAmount.value = clean;
  if (input.value !== clean) input.value = clean;
}

function onCoverImageUrlInput(event: Event): void {
  const val = (event.target as HTMLInputElement).value;
  coverImageUrl.value = val;
  if (!coverImageKey.value) {
    coverPreviewSrc.value = val.trim() || null;
  }
}

function removeGalleryItem(index: number): void {
  galleryKeys.value = galleryKeys.value.filter((_, i) => i !== index);
  galleryPreviewSrcs.value = galleryPreviewSrcs.value.filter((_, i) => i !== index);
}

function clearCover(): void {
  coverImageKey.value = null;
  coverPreviewSrc.value = null;
  coverImageUrl.value = '';
}

function clearGallery(): void {
  galleryKeys.value = [];
  galleryPreviewSrcs.value = [];
}

const previewSlug = computed(
  () => (slug.value.trim() ? toSlugPreview(slug.value) : toSlugPreview(title.value)) || 'slug-project',
);

const previewPrice = computed(() =>
  formatPortfolioPricePreview(priceType.value, priceAmount.value),
);

const waPreviewText = computed(() =>
  [
    whatsappPrefill.value.trim() ||
      `Halo Ekalliptus, saya tertarik dengan project "${title.value.trim() || 'Nama Project'}".`,
    `Kode project: ${previewSlug.value}`,
    `Kebutuhan: ${offerType.value === 'custom_similar' ? 'Pesan Versi Custom' : 'Beli Project Siap Pakai'}`,
    previewPrice.value ? `Harga tertera: ${previewPrice.value}` : '',
    `Halaman: https://ekalliptus.com/id/portfolio/${previewSlug.value}`,
  ]
    .filter(Boolean)
    .join('\n'),
);

const busyMedia = computed(
  () => uploadingCover.value || uploadingGallery.value || generatingMedia.value,
);

const busySubmit = computed(
  () => createMut.isPending.value || updateMut.isPending.value || busyMedia.value,
);

const queryErrorMessage = computed(() =>
  portfolioQuery.error.value instanceof Error
    ? portfolioQuery.error.value.message
    : 'Gagal memuat katalog portofolio.',
);
</script>

<template>
  <EmptyState
    v-if="!canView"
    title="Akses Portofolio Dibatasi"
    description="Akun Anda belum memiliki izin portfolio:view untuk mengelola katalog portofolio web."
  />

  <ModulePageSkeleton
    v-else-if="portfolioQuery.isLoading.value"
    variant="portfolio"
    label="Memuat katalog portofolio..."
  />

  <ErrorState
    v-else-if="portfolioQuery.isError.value"
    :message="queryErrorMessage"
    @retry="() => void portfolioQuery.refetch()"
  />

  <div v-else class="space-y-6">
    <!-- Header -->
    <div class="flex flex-wrap items-center justify-between gap-4">
      <div class="min-w-0 space-y-1">
        <h2 class="font-display text-lg font-bold text-text-primary">
          Manajemen Portofolio Web
        </h2>
        <p class="text-xs text-text-secondary">
          Input project dari sini agar otomatis tersinkron ke katalog
          <span class="font-mono font-semibold text-text-primary">ekalliptus.com/portfolio</span>
          dengan tombol beli langsung ke WhatsApp.
        </p>
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <a
          href="https://ekalliptus.com/id/portfolio"
          target="_blank"
          rel="noopener noreferrer"
          class="inline-flex min-h-[44px] cursor-pointer items-center gap-2 rounded-md border border-border-strong bg-surface px-3.5 py-2 text-xs font-semibold text-text-primary hover:bg-surface-subtle focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
        >
          <ExternalLink class="h-4 w-4" aria-hidden="true" />
          <span>Lihat Katalog Publik</span>
        </a>
        <button
          v-if="canCreate"
          type="button"
          class="inline-flex min-h-[44px] cursor-pointer items-center gap-2 rounded-md bg-accent px-4 py-2 text-xs font-semibold text-on-accent hover:bg-accent-hover focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
          @click="openCreateDrawer"
        >
          <Plus class="h-4 w-4" aria-hidden="true" />
          <span>Upload Project</span>
        </button>
      </div>
    </div>

    <!-- Feedback Banner -->
    <div
      v-if="feedback"
      :role="feedback.kind === 'error' ? 'alert' : 'status'"
      :class="[
        'flex items-center justify-between gap-3 rounded-lg border px-4 py-3 text-xs font-medium',
        feedback.kind === 'success'
          ? 'border-[#86EFAC] bg-success-soft text-[#14532D] dark:border-[#166534] dark:text-[#86EFAC]'
          : 'border-[#FCA5A5] bg-danger-soft text-[#991B1B] dark:border-[#991B1B] dark:text-[#FCA5A5]',
      ]"
    >
      <span>{{ feedback.text }}</span>
      <button
        type="button"
        class="min-h-[44px] cursor-pointer rounded px-2 py-1 text-[11px] font-semibold underline sm:min-h-0"
        @click="feedback = null"
      >
        Tutup
      </button>
    </div>

    <!-- Summary Strip -->
    <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">
      <div class="rounded-lg border border-border bg-surface p-4">
        <p class="text-[11px] font-medium text-text-secondary">Total Project</p>
        <p class="mt-1 font-display text-2xl font-bold text-text-primary tabular-nums">
          {{ stats.total }}
        </p>
      </div>
      <div class="rounded-lg border border-border bg-surface p-4">
        <p class="text-[11px] font-medium text-text-secondary">Tayang di Web</p>
        <p
          class="mt-1 font-display text-2xl font-bold text-[#15803D] tabular-nums dark:text-[#22C55E]"
        >
          {{ stats.published }}
        </p>
      </div>
      <div class="rounded-lg border border-border bg-surface p-4">
        <p class="text-[11px] font-medium text-text-secondary">Draft Internal</p>
        <p class="mt-1 font-display text-2xl font-bold text-text-primary tabular-nums">
          {{ stats.draft }}
        </p>
      </div>
      <div class="rounded-lg border border-border bg-surface p-4">
        <p class="text-[11px] font-medium text-text-secondary">Unggulan</p>
        <p class="mt-1 font-display text-2xl font-bold text-text-primary tabular-nums">
          {{ stats.featured }}
        </p>
      </div>
    </div>

    <!-- Filter Bar -->
    <div class="flex flex-wrap items-center gap-3 rounded-lg border border-border bg-surface p-3">
      <div class="relative min-w-[220px] flex-1">
        <Search
          class="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-text-secondary"
          aria-hidden="true"
        />
        <label :for="`${baseId}-search`" class="sr-only">
          Cari judul, slug, atau teknologi
        </label>
        <input
          :id="`${baseId}-search`"
          v-model="searchQuery"
          type="search"
          placeholder="Cari judul, slug, atau teknologi..."
          class="h-11 w-full rounded-md border border-border bg-canvas pr-3 pl-9 text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
        />
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <label :for="`${baseId}-status-filter`" class="sr-only">
          Filter status tayang
        </label>
        <select
          :id="`${baseId}-status-filter`"
          v-model="statusFilter"
          class="h-11 cursor-pointer rounded-md border border-border bg-canvas px-3 text-xs font-medium text-text-primary focus:border-accent focus:outline-none"
        >
          <option value="all">Semua Status</option>
          <option value="published">Tayang di Web</option>
          <option value="draft">Draft</option>
        </select>

        <label :for="`${baseId}-category-filter`" class="sr-only">
          Filter kategori project
        </label>
        <select
          :id="`${baseId}-category-filter`"
          v-model="categoryFilter"
          class="h-11 cursor-pointer rounded-md border border-border bg-canvas px-3 text-xs font-medium text-text-primary focus:border-accent focus:outline-none"
        >
          <option value="all">Semua Kategori</option>
          <option v-for="cat in PORTFOLIO_CATEGORIES" :key="cat" :value="cat">
            {{ CATEGORY_LABELS[cat] }}
          </option>
        </select>
      </div>
    </div>

    <!-- Empty States or Portfolio Cards -->
    <EmptyState
      v-if="items.length === 0"
      title="Belum Ada Project Portofolio"
      description="Unggah project pertama Anda di sini agar muncul di halaman katalog ekalliptus.com dengan tombol beli langsung ke WhatsApp."
      :action-label="canCreate ? 'Upload Project Pertama' : undefined"
      @action="openCreateDrawer"
    />

    <EmptyState
      v-else-if="filteredItems.length === 0"
      title="Tidak Ada Project yang Cocok"
      description="Tidak ditemukan project sesuai kata kunci atau filter yang aktif saat ini."
      action-label="Reset Filter"
      @action="resetFilters"
    />

    <div v-else class="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3">
      <article
        v-for="item in filteredItems"
        :key="item.id"
        class="flex min-w-0 flex-col overflow-hidden rounded-xl border border-border bg-surface"
      >
        <div
          class="relative aspect-[16/10] w-full overflow-hidden border-b border-border bg-surface-subtle"
        >
          <img
            v-if="item.cover_preview_url ?? item.cover_image_url"
            :src="(item.cover_preview_url ?? item.cover_image_url)!"
            :alt="`Preview ${item.title}`"
            width="640"
            height="400"
            loading="lazy"
            class="h-full w-full object-cover"
          />
          <div
            v-else
            class="flex h-full w-full flex-col items-center justify-center gap-1.5 text-text-secondary"
          >
            <Briefcase class="h-7 w-7" aria-hidden="true" />
            <span class="text-[11px] font-medium">Tanpa gambar cover</span>
          </div>

          <div class="absolute top-2.5 left-2.5 flex flex-wrap gap-1.5">
            <StatusBadge
              :tone="item.is_published ? 'success' : 'neutral'"
              :label="item.is_published ? 'Tayang' : 'Draft'"
            />
            <StatusBadge v-if="item.is_featured" tone="accent" label="Unggulan" />
          </div>
        </div>

        <div class="flex flex-1 flex-col gap-3 p-4">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="text-[11px] font-semibold uppercase tracking-wide text-text-secondary">
              {{ CATEGORY_LABELS[item.category] }}
            </span>
            <StatusBadge
              :tone="AVAILABILITY_META[item.availability_status].tone"
              :label="AVAILABILITY_META[item.availability_status].label"
            />
          </div>

          <div class="min-w-0 space-y-1">
            <h3 class="font-display text-base font-bold text-text-primary">
              {{ item.title }}
            </h3>
            <p class="truncate font-mono text-[11px] text-text-secondary">/{{ item.slug }}</p>
            <p
              v-if="item.tagline"
              class="line-clamp-2 text-xs leading-relaxed text-text-secondary"
            >
              {{ item.tagline }}
            </p>
          </div>

          <div class="flex items-baseline justify-between gap-2 border-t border-border/70 pt-3">
            <div v-if="formatCardPrice(item)">
              <p class="text-[11px] text-text-secondary">Harga Tayang</p>
              <p class="font-display text-sm font-bold text-text-primary tabular-nums">
                {{ formatCardPrice(item) }}
              </p>
            </div>
            <p v-else class="text-[11px] font-medium text-text-secondary">
              Harga disembunyikan
            </p>
            <p class="text-[11px] text-text-secondary tabular-nums">
              Update {{ formatDateTimeId(item.updated_at) }}
            </p>
          </div>

          <div v-if="item.tech_stack.length > 0" class="flex flex-wrap gap-1.5">
            <span
              v-for="tech in item.tech_stack.slice(0, 4)"
              :key="tech"
              class="rounded border border-border bg-surface-subtle px-2 py-0.5 text-[11px] font-medium text-text-primary"
            >
              {{ tech }}
            </span>
            <span
              v-if="item.tech_stack.length > 4"
              class="rounded border border-border bg-surface-subtle px-2 py-0.5 text-[11px] text-text-secondary"
            >
              +{{ item.tech_stack.length - 4 }}
            </span>
          </div>

          <div class="mt-auto space-y-2 border-t border-border pt-3">
            <div class="flex flex-wrap items-center gap-2">
              <button
                v-if="canUpdate"
                type="button"
                :disabled="updateMut.isPending.value"
                class="inline-flex min-h-[44px] flex-1 cursor-pointer items-center justify-center gap-1.5 rounded-md border border-border-strong bg-surface-subtle px-3 py-1.5 text-xs font-semibold text-text-primary hover:bg-surface disabled:cursor-not-allowed disabled:opacity-50"
                @click="
                  updateMut.mutate({
                    id: item.id,
                    payload: { is_published: !item.is_published },
                  })
                "
              >
                <template v-if="item.is_published">
                  <EyeOff class="h-3.5 w-3.5" aria-hidden="true" />
                  <span>Tarik Draft</span>
                </template>
                <template v-else>
                  <Eye class="h-3.5 w-3.5" aria-hidden="true" />
                  <span>Publikasikan</span>
                </template>
              </button>

              <button
                v-if="canUpdate"
                type="button"
                :disabled="updateMut.isPending.value"
                :aria-pressed="item.is_featured"
                :aria-label="
                  item.is_featured
                    ? `Hapus ${item.title} dari unggulan`
                    : `Jadikan ${item.title} unggulan`
                "
                :class="[
                  'inline-flex min-h-[44px] min-w-[44px] cursor-pointer items-center justify-center rounded-md border px-2.5 text-xs font-semibold',
                  item.is_featured
                    ? 'border-accent bg-accent-soft text-[#115E59] dark:text-[#34D399]'
                    : 'border-border bg-canvas text-text-secondary hover:text-text-primary',
                ]"
                @click="
                  updateMut.mutate({
                    id: item.id,
                    payload: { is_featured: !item.is_featured },
                  })
                "
              >
                <Star class="h-4 w-4" aria-hidden="true" />
              </button>

              <button
                v-if="canUpdate"
                type="button"
                :aria-label="`Edit ${item.title}`"
                class="inline-flex min-h-[44px] min-w-[44px] cursor-pointer items-center justify-center rounded-md border border-border-strong bg-surface px-2.5 text-xs font-semibold text-text-primary hover:bg-surface-subtle"
                @click="openEditDrawer(item)"
              >
                <Pencil class="h-4 w-4" aria-hidden="true" />
              </button>

              <a
                v-if="item.is_published"
                :href="item.public_url"
                target="_blank"
                rel="noopener noreferrer"
                :aria-label="`Buka ${item.title} di web ekalliptus.com`"
                class="inline-flex min-h-[44px] min-w-[44px] cursor-pointer items-center justify-center rounded-md border border-border-strong bg-surface px-2.5 text-xs font-semibold text-text-primary hover:bg-surface-subtle"
              >
                <ExternalLink class="h-4 w-4" aria-hidden="true" />
              </a>
            </div>

            <template v-if="canDelete">
              <div
                v-if="confirmDeleteId === item.id"
                class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-[#FCA5A5] bg-danger-soft p-2 text-xs text-[#991B1B] dark:border-[#991B1B] dark:text-[#FCA5A5]"
              >
                <span class="font-medium">Hapus permanen project ini?</span>
                <div class="flex items-center gap-1.5">
                  <button
                    type="button"
                    class="min-h-[44px] cursor-pointer rounded border border-border bg-surface px-2.5 font-semibold text-text-primary sm:min-h-[36px]"
                    @click="confirmDeleteId = null"
                  >
                    Batal
                  </button>
                  <button
                    type="button"
                    :disabled="deleteMut.isPending.value"
                    class="min-h-[44px] cursor-pointer rounded bg-danger px-2.5 font-semibold text-white disabled:opacity-50 sm:min-h-[36px]"
                    @click="deleteMut.mutate(item.id)"
                  >
                    Ya, Hapus
                  </button>
                </div>
              </div>
              <button
                v-else
                type="button"
                class="inline-flex min-h-[44px] w-full cursor-pointer items-center justify-center gap-1.5 rounded-md border border-border bg-canvas px-3 py-1.5 text-xs font-medium text-[#991B1B] hover:border-[#FCA5A5] hover:bg-danger-soft dark:text-[#FCA5A5]"
                @click="confirmDeleteId = item.id"
              >
                <Trash2 class="h-3.5 w-3.5" aria-hidden="true" />
                <span>Hapus Project</span>
              </button>
            </template>
          </div>
        </div>
      </article>
    </div>

    <!-- SlideOver Create/Edit Form -->
    <SlideOver
      :open="drawerOpen"
      :title="editing ? `Edit Project: ${editing.title}` : 'Upload Project Portofolio Baru'"
      subtitle="Simpan dan publikasikan agar otomatis tampil di web ekalliptus.com dengan CTA WhatsApp."
      @close="closeDrawer"
    >
      <form class="space-y-4 pb-6" @submit.prevent="handleSubmit">
        <div
          v-if="formError"
          role="alert"
          class="rounded-md border border-[#FCA5A5] bg-danger-soft p-3 text-xs font-medium text-[#991B1B] dark:border-[#991B1B] dark:text-[#FCA5A5]"
        >
          {{ formError }}
        </div>

        <div
          v-if="canAutofill"
          class="space-y-3 rounded-lg border border-border-strong bg-surface-subtle p-3.5"
        >
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-2">
              <SlidersHorizontal class="h-4 w-4 text-accent" aria-hidden="true" />
              <span class="text-xs font-bold text-text-primary">
                Auto-Generate Isian Form (AI)
              </span>
            </div>
            <RouterLink
              v-if="canManageAi"
              to="/ai"
              class="text-[11px] font-semibold text-[#115E59] underline dark:text-[#34D399]"
            >
              Atur AI Management
            </RouterLink>
          </div>

          <div class="space-y-1.5">
            <label
              :for="`${baseId}-autofill-brief`"
              class="block text-[11px] font-medium text-text-secondary"
            >
              Tulis catatan singkat, rincian, atau link website project (jika mencantumkan URL/domain seperti saver.ekalliptus.com, sistem otomatis membaca halaman dan memotret screenshot live).
            </label>
            <textarea
              :id="`${baseId}-autofill-brief`"
              v-model="autofillBrief"
              rows="3"
              maxlength="2000"
              placeholder="Contoh: Aplikasi kasir & stok multi gudang untuk toko bangunan pakai React dan PostgreSQL, estimasi siap 5 hari, harga mulai 4.5 juta."
              class="w-full rounded-md border border-border bg-canvas px-3 py-2 text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
            />
          </div>

          <div class="space-y-2">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div class="flex flex-wrap items-center gap-3 text-[11px] text-text-primary">
                <label class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 font-medium sm:min-h-[36px]">
                  <input
                    v-model="autofillMode"
                    type="radio"
                    :name="`${baseId}-autofill-mode`"
                    value="overwrite"
                    class="cursor-pointer accent-accent"
                  />
                  <span>Timpa semua draft</span>
                </label>
                <label class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 font-medium sm:min-h-[36px]">
                  <input
                    v-model="autofillMode"
                    type="radio"
                    :name="`${baseId}-autofill-mode`"
                    value="fill_empty"
                    class="cursor-pointer accent-accent"
                  />
                  <span>Isi kolom kosong saja</span>
                </label>
              </div>

              <button
                type="button"
                :disabled="
                  autofillMut.isPending.value ||
                  generatingMedia ||
                  (autofillBrief.trim().length < 4 && title.trim().length < 3)
                "
                class="inline-flex min-h-[44px] cursor-pointer items-center gap-2 rounded-md border border-border-strong bg-surface px-3.5 text-xs font-semibold text-text-primary hover:bg-canvas disabled:cursor-not-allowed disabled:opacity-50"
                @click="triggerAutofill"
              >
                <span>
                  {{
                    autofillMut.isPending.value
                      ? 'Menyusun Isian...'
                      : generatingMedia
                        ? 'Membuat Media...'
                        : 'Generate Isian Form'
                  }}
                </span>
              </button>
            </div>

            <label class="inline-flex min-h-[44px] cursor-pointer items-center gap-2 text-[11px] font-medium text-text-primary sm:min-h-[36px]">
              <input
                v-model="autoGenerateMediaWithAi"
                type="checkbox"
                class="h-4 w-4 cursor-pointer accent-accent"
              />
              <span>Sekalian buatkan Cover &amp; Galeri otomatis</span>
            </label>
          </div>

          <div
            v-if="autofillFeedback"
            role="status"
            :class="[
              'flex flex-wrap items-center justify-between gap-2 rounded-md border px-3 py-2 text-[11px] font-medium',
              autofillFeedback.kind === 'success'
                ? 'border-[#86EFAC] bg-[#F0FDF4] text-[#166534] dark:border-[#166534] dark:bg-[#052E16] dark:text-[#86EFAC]'
                : 'border-[#FCA5A5] bg-danger-soft text-[#991B1B] dark:border-[#991B1B] dark:text-[#FCA5A5]',
            ]"
          >
            <span>{{ autofillFeedback.text }}</span>
            <div class="flex items-center gap-2">
              <button
                v-if="preAutofillSnapshot"
                type="button"
                class="inline-flex min-h-[44px] cursor-pointer items-center gap-1 rounded border border-current px-2 font-semibold sm:min-h-[32px]"
                @click="handleRestoreAutofillSnapshot"
              >
                <RotateCcw class="h-3 w-3" aria-hidden="true" />
                <span>Batalkan Auto-Fill</span>
              </button>
              <RouterLink
                v-if="autofillFeedback.kind === 'error' && canManageAi"
                to="/ai"
                class="font-semibold underline"
              >
                Buka AI Management
              </RouterLink>
            </div>
          </div>
        </div>

        <div class="space-y-1.5">
          <label :for="`${baseId}-title`" class="block text-xs font-semibold text-text-primary">
            Judul Project *
          </label>
          <input
            :id="`${baseId}-title`"
            type="text"
            required
            minlength="3"
            maxlength="140"
            :value="title"
            placeholder="Contoh: Sistem Kasir & Inventory Toko Bangunan"
            class="h-11 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
            @input="onTitleInput"
          />
        </div>

        <div class="space-y-1.5">
          <label :for="`${baseId}-slug`" class="block text-xs font-semibold text-text-primary">
            Slug URL Publik
          </label>
          <input
            :id="`${baseId}-slug`"
            type="text"
            maxlength="96"
            :value="slug"
            placeholder="otomatis-dari-judul-project"
            class="h-11 w-full rounded-md border border-border bg-canvas px-3 font-mono text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
            @input="onSlugInput"
          />
          <p class="break-all text-[11px] text-text-secondary">
            URL target:
            <span class="font-mono">https://ekalliptus.com/id/portfolio/{{ previewSlug }}</span>
          </p>
        </div>

        <div class="space-y-1.5">
          <label :for="`${baseId}-tagline`" class="block text-xs font-semibold text-text-primary">
            Tagline Singkat
          </label>
          <input
            :id="`${baseId}-tagline`"
            v-model="tagline"
            type="text"
            maxlength="220"
            placeholder="Ringkasan 1 kalimat nilai utama project"
            class="h-11 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
          />
        </div>

        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div class="space-y-1.5">
            <label :for="`${baseId}-cat`" class="block text-xs font-semibold text-text-primary">
              Kategori
            </label>
            <select
              :id="`${baseId}-cat`"
              v-model="category"
              class="h-11 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary focus:border-accent focus:outline-none"
            >
              <option v-for="c in PORTFOLIO_CATEGORIES" :key="c" :value="c">
                {{ CATEGORY_LABELS[c] }}
              </option>
            </select>
          </div>

          <div class="space-y-1.5">
            <label :for="`${baseId}-offer`" class="block text-xs font-semibold text-text-primary">
              Model Penjualan
            </label>
            <select
              :id="`${baseId}-offer`"
              v-model="offerType"
              class="h-11 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary focus:border-accent focus:outline-none"
            >
              <option v-for="o in PORTFOLIO_OFFER_TYPES" :key="o" :value="o">
                {{ OFFER_LABELS[o] }}
              </option>
            </select>
          </div>

          <div class="space-y-1.5">
            <label :for="`${baseId}-avail`" class="block text-xs font-semibold text-text-primary">
              Status Ketersediaan
            </label>
            <select
              :id="`${baseId}-avail`"
              v-model="availabilityStatus"
              class="h-11 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary focus:border-accent focus:outline-none"
            >
              <option v-for="s in PORTFOLIO_AVAILABILITY_STATUSES" :key="s" :value="s">
                {{ AVAILABILITY_META[s].label }}
              </option>
            </select>
          </div>

          <div class="space-y-1.5">
            <label
              :for="`${baseId}-pricetype`"
              class="block text-xs font-semibold text-text-primary"
            >
              Skema Harga
            </label>
            <select
              :id="`${baseId}-pricetype`"
              v-model="priceType"
              class="h-11 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary focus:border-accent focus:outline-none"
            >
              <option v-for="pt in PRICE_TYPE_ORDER" :key="pt" :value="pt">
                {{ PRICE_TYPE_LABELS[pt] }}
              </option>
            </select>
          </div>
        </div>

        <p
          v-if="priceType === 'negotiable'"
          class="rounded-md border border-border bg-surface-subtle px-3 py-2.5 text-[11px] text-text-secondary"
        >
          Harga tidak dicantumkan di katalog publik maupun pesan WhatsApp. Pilih Mulai Dari atau Harga Pasti di atas jika sewaktu-waktu ingin menampilkan nominal harga.
        </p>

        <div v-else class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div class="space-y-1.5">
            <label :for="`${baseId}-price`" class="block text-xs font-semibold text-text-primary">
              Harga Tayang (IDR) (Opsional)
            </label>
            <input
              :id="`${baseId}-price`"
              type="text"
              inputmode="numeric"
              :value="priceAmount"
              placeholder="3500000"
              class="h-11 w-full rounded-md border border-border bg-canvas px-3 font-mono text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
              @input="onPriceAmountInput"
            />
          </div>

          <div class="space-y-1.5">
            <label
              :for="`${baseId}-origprice`"
              class="block text-xs font-semibold text-text-primary"
            >
              Harga Sebelum Diskon (Opsional)
            </label>
            <input
              :id="`${baseId}-origprice`"
              type="text"
              inputmode="numeric"
              :value="originalPriceAmount"
              placeholder="5000000"
              class="h-11 w-full rounded-md border border-border bg-canvas px-3 font-mono text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
              @input="onOriginalPriceAmountInput"
            />
          </div>
        </div>

        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div class="space-y-1.5">
            <label
              :for="`${baseId}-delivery`"
              class="block text-xs font-semibold text-text-primary"
            >
              Estimasi Siap / Deploy
            </label>
            <input
              :id="`${baseId}-delivery`"
              v-model="deliveryEstimate"
              type="text"
              maxlength="80"
              placeholder="3-5 hari kerja"
              class="h-11 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
            />
          </div>

          <div class="space-y-1.5">
            <label :for="`${baseId}-client`" class="block text-xs font-semibold text-text-primary">
              Klien / Industri (Opsional)
            </label>
            <input
              :id="`${baseId}-client`"
              v-model="clientName"
              type="text"
              maxlength="120"
              placeholder="Retail / F&B / Logistik"
              class="h-11 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
            />
          </div>
        </div>

        <div class="space-y-1.5">
          <label :for="`${baseId}-demo`" class="block text-xs font-semibold text-text-primary">
            URL Live Demo (HTTPS)
          </label>
          <input
            :id="`${baseId}-demo`"
            v-model="demoUrl"
            type="url"
            placeholder="https://demo.ekalliptus.com"
            class="h-11 w-full rounded-md border border-border bg-canvas px-3 font-mono text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
          />
        </div>

        <!-- Hybrid Auto-Media Toolbar -->
        <div class="space-y-2.5 rounded-lg border border-border-strong bg-surface-subtle p-3">
          <div class="flex flex-wrap items-start justify-between gap-2">
            <div class="space-y-0.5">
              <div class="flex items-center gap-1.5">
                <MonitorSmartphone class="h-4 w-4 text-accent" aria-hidden="true" />
                <span class="text-xs font-bold text-text-primary">
                  Auto-Buat Media Portofolio (Hybrid)
                </span>
              </div>
              <p class="text-[11px] leading-relaxed text-text-secondary">
                Jika URL Live Demo diisi, sistem mencoba memotret screenshot desktop &amp; mobile lalu fallback otomatis ke Studio Showcase jika URL tidak aktif.
              </p>
            </div>
          </div>

          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-1.5" role="group" aria-label="Tema Studio Showcase">
              <span class="text-[11px] font-medium text-text-secondary">Tema Studio:</span>
              <button
                type="button"
                :aria-pressed="studioTheme === 'dark'"
                :class="[
                  'min-h-[44px] cursor-pointer rounded-md border px-2.5 text-[11px] font-semibold sm:min-h-[36px]',
                  studioTheme === 'dark'
                    ? 'border-accent bg-accent-soft text-[#115E59] dark:text-[#34D399]'
                    : 'border-border bg-canvas text-text-secondary hover:text-text-primary',
                ]"
                @click="studioTheme = 'dark'"
              >
                Gelap
              </button>
              <button
                type="button"
                :aria-pressed="studioTheme === 'light'"
                :class="[
                  'min-h-[44px] cursor-pointer rounded-md border px-2.5 text-[11px] font-semibold sm:min-h-[36px]',
                  studioTheme === 'light'
                    ? 'border-accent bg-accent-soft text-[#115E59] dark:text-[#34D399]'
                    : 'border-border bg-canvas text-text-secondary hover:text-text-primary',
                ]"
                @click="studioTheme = 'light'"
              >
                Terang
              </button>
            </div>

            <button
              type="button"
              :disabled="busyMedia || (title.trim().length < 3 && !demoUrl.trim())"
              class="inline-flex min-h-[44px] cursor-pointer items-center gap-2 rounded-md border border-border-strong bg-surface px-3.5 text-xs font-semibold text-text-primary hover:bg-canvas focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent disabled:cursor-not-allowed disabled:opacity-50"
              @click="() => void runHybridMediaGeneration({ scope: 'all' })"
            >
              <MonitorSmartphone class="h-4 w-4 text-accent" aria-hidden="true" />
              <span>
                {{ generatingMedia ? 'Membuat Cover & Galeri...' : 'Auto-Buat Cover & Galeri' }}
              </span>
            </button>
          </div>

          <p v-if="mediaProgress" role="status" class="text-[11px] font-medium text-accent">
            {{ mediaProgress }}
          </p>

          <div
            v-if="mediaFeedback"
            :role="mediaFeedback.kind === 'error' ? 'alert' : 'status'"
            :class="[
              'rounded-md border px-3 py-2 text-[11px] font-medium',
              mediaFeedback.kind === 'success'
                ? 'border-[#86EFAC] bg-[#F0FDF4] text-[#166534] dark:border-[#166534] dark:bg-[#052E16] dark:text-[#86EFAC]'
                : mediaFeedback.kind === 'info'
                  ? 'border-border-strong bg-canvas text-text-primary'
                  : 'border-[#FCA5A5] bg-danger-soft text-[#991B1B] dark:border-[#991B1B] dark:text-[#FCA5A5]',
            ]"
          >
            {{ mediaFeedback.text }}
          </div>
        </div>

        <!-- Media Upload Cover -->
        <div class="space-y-2 rounded-lg border border-border bg-surface-subtle/50 p-3">
          <div class="flex items-center justify-between gap-2">
            <span class="text-xs font-semibold text-text-primary">
              Gambar Cover Utama (WEBP / PNG / JPG / AVIF)
            </span>
            <button
              v-if="coverPreviewSrc || coverImageKey"
              type="button"
              class="cursor-pointer text-[11px] font-semibold text-[#991B1B] underline dark:text-[#FCA5A5]"
              @click="clearCover"
            >
              Hapus Cover
            </button>
          </div>

          <div
            v-if="coverPreviewSrc"
            class="overflow-hidden rounded-md border border-border bg-canvas"
          >
            <img
              :src="coverPreviewSrc"
              alt="Preview cover portofolio"
              width="640"
              height="400"
              class="aspect-[16/10] w-full object-cover"
            />
          </div>

          <div class="flex flex-wrap items-center gap-2">
            <label
              :for="`${baseId}-cover-file`"
              class="inline-flex min-h-[44px] cursor-pointer items-center gap-2 rounded-md border border-border-strong bg-surface px-3 py-2 text-xs font-semibold text-text-primary hover:bg-surface-subtle"
            >
              <Upload class="h-4 w-4" aria-hidden="true" />
              <span>{{ uploadingCover ? 'Mengunggah cover...' : 'Upload Gambar Cover' }}</span>
            </label>
            <input
              :id="`${baseId}-cover-file`"
              type="file"
              accept="image/webp,image/png,image/jpeg,image/avif"
              :disabled="busyMedia"
              class="sr-only"
              @change="handleCoverUpload"
            />
            <button
              type="button"
              :disabled="busyMedia || (title.trim().length < 3 && !demoUrl.trim())"
              class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 rounded-md border border-border-strong bg-canvas px-3 py-2 text-xs font-semibold text-text-primary hover:bg-surface disabled:cursor-not-allowed disabled:opacity-50"
              @click="() => void runHybridMediaGeneration({ scope: 'cover' })"
            >
              <MonitorSmartphone class="h-4 w-4 text-accent" aria-hidden="true" />
              <span>Auto-Buat Cover</span>
            </button>
          </div>

          <div class="space-y-1">
            <label :for="`${baseId}-cover-url`" class="block text-[11px] text-text-secondary">
              Atau isi URL HTTPS eksternal (opsional)
            </label>
            <input
              :id="`${baseId}-cover-url`"
              type="url"
              :value="coverImageUrl"
              placeholder="https://..."
              class="h-11 w-full rounded-md border border-border bg-canvas px-3 font-mono text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none sm:h-10"
              @input="onCoverImageUrlInput"
            />
          </div>
        </div>

        <!-- Media Upload Gallery -->
        <div class="space-y-2 rounded-lg border border-border bg-surface-subtle/50 p-3">
          <div class="flex items-center justify-between gap-2">
            <span class="text-xs font-semibold text-text-primary">
              Galeri Screenshot Tambahan ({{ galleryKeys.length }}/8 file)
            </span>
            <button
              v-if="galleryKeys.length > 0"
              type="button"
              class="cursor-pointer text-[11px] font-semibold text-[#991B1B] underline dark:text-[#FCA5A5]"
              @click="clearGallery"
            >
              Kosongkan Galeri
            </button>
          </div>

          <div v-if="galleryKeys.length > 0" class="grid grid-cols-3 gap-2">
            <div
              v-for="(key, idx) in galleryKeys"
              :key="key"
              class="group relative aspect-[16/10] overflow-hidden rounded border border-border bg-canvas"
            >
              <img
                v-if="galleryPreviewSrcs[idx]"
                :src="galleryPreviewSrcs[idx]"
                :alt="`Screenshot galeri ${idx + 1}`"
                width="320"
                height="200"
                class="h-full w-full object-cover"
              />
              <span
                v-else
                class="flex h-full items-center justify-center p-1 text-center font-mono text-[10px] text-text-secondary"
              >
                File #{{ idx + 1 }}
              </span>
              <button
                type="button"
                :aria-label="`Hapus gambar galeri ${idx + 1}`"
                class="absolute top-1 right-1 cursor-pointer rounded bg-black/70 px-1.5 py-0.5 text-[10px] font-semibold text-white"
                @click="removeGalleryItem(idx)"
              >
                Hapus
              </button>
            </div>
          </div>

          <div class="flex flex-wrap items-center gap-2">
            <label
              :for="`${baseId}-gallery-files`"
              class="inline-flex min-h-[44px] cursor-pointer items-center gap-2 rounded-md border border-border-strong bg-surface px-3 py-2 text-xs font-semibold text-text-primary hover:bg-surface-subtle"
            >
              <ImagePlus class="h-4 w-4" aria-hidden="true" />
              <span>{{ uploadingGallery ? 'Mengunggah screenshot...' : 'Tambah Screenshot Galeri' }}</span>
            </label>
            <input
              :id="`${baseId}-gallery-files`"
              type="file"
              multiple
              accept="image/webp,image/png,image/jpeg,image/avif"
              :disabled="busyMedia || galleryKeys.length >= 8"
              class="sr-only"
              @change="handleGalleryUpload"
            />
            <button
              type="button"
              :disabled="busyMedia || (title.trim().length < 3 && !demoUrl.trim())"
              class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 rounded-md border border-border-strong bg-canvas px-3 py-2 text-xs font-semibold text-text-primary hover:bg-surface disabled:cursor-not-allowed disabled:opacity-50"
              @click="() => void runHybridMediaGeneration({ scope: 'gallery' })"
            >
              <MonitorSmartphone class="h-4 w-4 text-accent" aria-hidden="true" />
              <span>Auto-Buat Galeri</span>
            </button>
          </div>

          <div class="space-y-1">
            <label :for="`${baseId}-gallery-urls`" class="block text-[11px] text-text-secondary">
              URL Screenshot HTTPS tambahan (1 baris = 1 URL, opsional)
            </label>
            <textarea
              :id="`${baseId}-gallery-urls`"
              v-model="galleryUrlsText"
              rows="2"
              placeholder="https://..."
              class="w-full rounded-md border border-border bg-canvas px-3 py-2 font-mono text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
            />
          </div>
        </div>

        <div class="space-y-1.5">
          <label :for="`${baseId}-summary`" class="block text-xs font-semibold text-text-primary">
            Deskripsi Lengkap Project
          </label>
          <textarea
            :id="`${baseId}-summary`"
            v-model="summary"
            rows="4"
            maxlength="5000"
            placeholder="Jelaskan masalah yang diselesaikan, alur utama aplikasi, dan cakupan source code / paket."
            class="w-full rounded-md border border-border bg-canvas px-3 py-2 text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
          />
        </div>

        <div class="space-y-1.5">
          <label :for="`${baseId}-stack`" class="block text-xs font-semibold text-text-primary">
            Tech Stack (pisahkan dengan koma)
          </label>
          <input
            :id="`${baseId}-stack`"
            v-model="techStackText"
            type="text"
            placeholder="Astro, React, PostgreSQL, Cloudflare Workers"
            class="h-11 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
          />
        </div>

        <div class="space-y-1.5">
          <label
            :for="`${baseId}-highlights`"
            class="block text-xs font-semibold text-text-primary"
          >
            Fitur &amp; Deliverables Utama (1 baris = 1 poin)
          </label>
          <textarea
            :id="`${baseId}-highlights`"
            v-model="highlightsText"
            rows="4"
            :placeholder="'Source code lengkap siap deploy\nDashboard admin multi-role\nDokumentasi instalasi'"
            class="w-full rounded-md border border-border bg-canvas px-3 py-2 text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
          />
        </div>

        <div class="space-y-1.5">
          <label
            :for="`${baseId}-waprefill`"
            class="block text-xs font-semibold text-text-primary"
          >
            Pembuka Pesan WhatsApp (Opsional)
          </label>
          <input
            :id="`${baseId}-waprefill`"
            v-model="whatsappPrefill"
            type="text"
            maxlength="300"
            placeholder="Kosongkan untuk memakai template otomatis Ekalliptus"
            class="h-11 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
          />
          <div class="rounded-md border border-border bg-surface-subtle p-2.5">
            <p class="text-[11px] font-semibold text-text-secondary">
              Preview Pesan WhatsApp Pembeli:
            </p>
            <pre class="mt-1 whitespace-pre-wrap font-sans text-[11px] leading-relaxed text-text-primary">{{ waPreviewText }}</pre>
          </div>
        </div>

        <div class="grid grid-cols-1 gap-3 sm:grid-cols-3">
          <div class="space-y-1.5">
            <label :for="`${baseId}-order`" class="block text-xs font-semibold text-text-primary">
              Urutan Tampil
            </label>
            <input
              :id="`${baseId}-order`"
              type="number"
              min="-999"
              max="9999"
              :value="sortOrder"
              class="h-11 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary focus:border-accent focus:outline-none"
              @input="sortOrder = ($event.target as HTMLInputElement).value"
            />
          </div>

          <label
            class="flex min-h-[44px] cursor-pointer items-center gap-2 rounded-md border border-border bg-canvas px-3 py-2 text-xs font-semibold text-text-primary sm:mt-5"
          >
            <input
              v-model="isFeatured"
              type="checkbox"
              class="h-4 w-4 cursor-pointer accent-accent"
            />
            <span>Jadikan Unggulan</span>
          </label>

          <label
            class="flex min-h-[44px] cursor-pointer items-center gap-2 rounded-md border border-border bg-canvas px-3 py-2 text-xs font-semibold text-text-primary sm:mt-5"
          >
            <input
              v-model="isPublished"
              type="checkbox"
              class="h-4 w-4 cursor-pointer accent-accent"
            />
            <span>Tayangkan di Web</span>
          </label>
        </div>

        <div class="flex items-center justify-end gap-2 border-t border-border pt-4">
          <button
            type="button"
            class="min-h-[44px] cursor-pointer rounded-md border border-border-strong bg-surface px-4 text-xs font-semibold text-text-primary hover:bg-surface-subtle"
            @click="closeDrawer"
          >
            Batal
          </button>
          <button
            type="submit"
            :disabled="busySubmit"
            class="inline-flex min-h-[44px] cursor-pointer items-center gap-2 rounded-md bg-accent px-5 text-xs font-semibold text-on-accent hover:bg-accent-hover disabled:cursor-not-allowed disabled:opacity-50"
          >
            <Check class="h-4 w-4" aria-hidden="true" />
            <span>
              {{
                busySubmit
                  ? 'Menyimpan...'
                  : editing
                    ? 'Simpan Perubahan'
                    : isPublished
                      ? 'Simpan & Publikasikan'
                      : 'Simpan Draft'
              }}
            </span>
          </button>
        </div>
      </form>
    </SlideOver>
  </div>
</template>
