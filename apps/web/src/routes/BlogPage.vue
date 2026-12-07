<script setup lang="ts">
import { hasPermission } from '@ekalliptus/contracts';
import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query';
import {
  Calendar,
  ExternalLink,
  Eye,
  EyeOff,
  FileText,
  Image as ImageIcon,
  Pencil,
  Plus,
  RotateCcw,
  Search,
  SlidersHorizontal,
  Sparkles,
  Star,
  Trash2,
  Upload,
  X,
} from 'lucide-vue-next';
import { computed, onUnmounted, ref, useId } from 'vue';
import { RouterLink } from 'vue-router';
import BlogRichEditor from '../components/BlogRichEditor.vue';
import { ModulePageSkeleton } from '../components/Skeleton.ts';
import SlideOver from '../components/SlideOver.vue';
import { EmptyState, ErrorState } from '../components/StateViews.ts';
import { StatusBadge } from '../components/statusBadge.ts';
import {
  erpApi,
  uploadFileViaPresign,
  type BlogPostRow,
  type BlogPostStatus,
  type BlogPostUpsertPayload,
  type MeResponse,
} from '../lib/api.ts';
import { renderBlogStudioCover, type BlogStudioTheme } from '../lib/blogStudioCover.ts';
import { formatDateTimeId } from '../lib/format.ts';
import { useCurrentMe } from '../lib/me.ts';

const PUBLIC_WEB_ORIGIN = 'https://ekalliptus.com';
const DEFAULT_CATEGORIES = [
  'Web Development',
  'Digital Marketing',
  'Mobile App',
  'Tips & Tutorial',
  'Multimedia',
  'WordPress',
];

function toSlugPreview(raw: string): string {
  return raw
    .toLowerCase()
    .normalize('NFKD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 120);
}

function resolvePreviewUrl(item: BlogPostRow): string | null {
  if (item.image_preview_url) return item.image_preview_url;
  const img = item.image?.trim();
  if (!img) return null;
  if (img.startsWith('/')) return `${PUBLIC_WEB_ORIGIN}${img}`;
  return img;
}

const props = defineProps<{ me?: MeResponse }>();
const fallbackMe = props.me ? null : useCurrentMe();
const me = computed(() => props.me ?? fallbackMe!.value);

const queryClient = useQueryClient();
const baseId = useId();

const canView = computed(() => hasPermission(me.value.permissions, 'blog', 'view'));
const canCreate = computed(() => hasPermission(me.value.permissions, 'blog', 'create'));
const canUpdate = computed(() => hasPermission(me.value.permissions, 'blog', 'update'));
const canDelete = computed(() => hasPermission(me.value.permissions, 'blog', 'delete'));
const canManageAi = computed(() => hasPermission(me.value.permissions, 'ai', 'view'));
const canUseAi = computed(
  () => canCreate.value || canUpdate.value || hasPermission(me.value.permissions, 'ai', 'update'),
);

const searchQuery = ref('');
const statusFilter = ref<'all' | BlogPostStatus>('all');
const categoryFilter = ref<string>('all');
const feedback = ref<{ kind: 'success' | 'error'; text: string } | null>(null);
const confirmDeleteId = ref<string | null>(null);

const drawerOpen = ref(false);
const editing = ref<BlogPostRow | null>(null);
const loadingDetail = ref(false);
const slugLockedManual = ref(false);
const formError = ref<string | null>(null);

const title = ref('');
const slug = ref('');
const locale = ref<'id' | 'en'>('id');
const status = ref<BlogPostStatus>('published');
const category = ref('Web Development');
const author = ref('Ekalliptus Digital');
const description = ref('');
const bodyHtml = ref('<p></p>');
const tagsText = ref('');
const imageKey = ref<string | null>(null);
const imagePreviewSrc = ref<string | null>(null);
const imageUrl = ref('');
const imageAlt = ref('');
const featured = ref(false);
const seoNoindex = ref(false);
const seoMetaTitle = ref('');
const seoMetaDescription = ref('');
const uploadingCover = ref(false);

interface BlogFormSnapshot {
  title: string;
  slug: string;
  slugLockedManual: boolean;
  category: string;
  description: string;
  bodyHtml: string;
  tagsText: string;
  imageKey: string | null;
  imagePreviewSrc: string | null;
  imageUrl: string;
  imageAlt: string;
  seoMetaTitle: string;
  seoMetaDescription: string;
}

const autofillBrief = ref('');
const autofillKeywords = ref('');
const autofillTone = ref('Informatif, Praktis & Bisnis');
const autofillMode = ref<'overwrite' | 'fill_empty'>('overwrite');
const autoGenerateCoverWithAi = ref(true);
const autofillFeedback = ref<{ kind: 'success' | 'error'; text: string } | null>(null);
const preAutofillSnapshot = ref<BlogFormSnapshot | null>(null);

const showCoverAiOptions = ref(false);
const coverAiPrompt = ref('');
const coverAiMode = ref<'auto' | 'raster' | 'studio'>('auto');
const coverAiTheme = ref<BlogStudioTheme>('dark');
const generatingCover = ref(false);
const coverAiFeedback = ref<{ kind: 'success' | 'info' | 'error'; text: string } | null>(null);

const batchRunning = ref(false);
const batchCancelRequested = ref(false);
const batchProgress = ref<{ done: number; total: number; currentTitle: string } | null>(null);

const blobUrlsToRevoke: string[] = [];
function trackBlobUrl(url: string): string {
  blobUrlsToRevoke.push(url);
  return url;
}
onUnmounted(() => {
  for (const url of blobUrlsToRevoke) {
    URL.revokeObjectURL(url);
  }
});

const blogQuery = useQuery({
  queryKey: ['blog-posts'],
  queryFn: () => erpApi.blog.list(),
  enabled: canView,
});

const items = computed(() => blogQuery.data.value?.items ?? []);

const missingCoverItems = computed(() =>
  items.value.filter((item) => !item.image_key),
);

const stats = computed(() => {
  let published = 0;
  let draft = 0;
  let featuredCount = 0;
  for (const item of items.value) {
    if (item.status === 'published') published += 1;
    else draft += 1;
    if (item.featured) featuredCount += 1;
  }
  return {
    total: items.value.length,
    published,
    draft,
    featured: featuredCount,
  };
});

const categories = computed(() => {
  const seen = new Set<string>(DEFAULT_CATEGORIES);
  for (const item of items.value) {
    if (item.category.trim()) seen.add(item.category.trim());
  }
  return Array.from(seen).sort((a, b) => a.localeCompare(b, 'id'));
});

const filteredItems = computed(() => {
  const q = searchQuery.value.trim().toLowerCase();
  return items.value.filter((item) => {
    if (statusFilter.value !== 'all' && item.status !== statusFilter.value) return false;
    if (categoryFilter.value !== 'all' && item.category !== categoryFilter.value) return false;
    if (!q) return true;
    const inTitle = item.title.toLowerCase().includes(q);
    const inSlug = item.slug.toLowerCase().includes(q);
    const inDesc = item.description.toLowerCase().includes(q);
    const inTags = (item.tags ?? []).some((t) => t.toLowerCase().includes(q));
    return inTitle || inSlug || inDesc || inTags;
  });
});

function resetFilters(): void {
  searchQuery.value = '';
  statusFilter.value = 'all';
  categoryFilter.value = 'all';
}

function resetForm(): void {
  editing.value = null;
  loadingDetail.value = false;
  slugLockedManual.value = false;
  formError.value = null;
  title.value = '';
  slug.value = '';
  locale.value = 'id';
  status.value = 'published';
  category.value = 'Web Development';
  author.value = me.value.employee?.full_name || 'Ekalliptus Digital';
  description.value = '';
  bodyHtml.value = '<p></p>';
  tagsText.value = '';
  imageKey.value = null;
  imagePreviewSrc.value = null;
  imageUrl.value = '/blog/placeholder.svg';
  imageAlt.value = '';
  featured.value = false;
  seoNoindex.value = false;
  seoMetaTitle.value = '';
  seoMetaDescription.value = '';
  autofillBrief.value = '';
  autofillKeywords.value = '';
  autofillFeedback.value = null;
  preAutofillSnapshot.value = null;
  showCoverAiOptions.value = false;
  coverAiPrompt.value = '';
  coverAiFeedback.value = null;
}

function openCreateDrawer(): void {
  resetForm();
  drawerOpen.value = true;
}

async function openEditDrawer(item: BlogPostRow): Promise<void> {
  resetForm();
  editing.value = item;
  slugLockedManual.value = true;
  title.value = item.title;
  slug.value = item.slug;
  locale.value = item.locale;
  status.value = item.status;
  category.value = item.category;
  author.value = item.author;
  description.value = item.description;
  bodyHtml.value = item.body_html || '<p></p>';
  tagsText.value = (item.tags ?? []).join(', ');
  imageKey.value = item.image_key;
  imagePreviewSrc.value = resolvePreviewUrl(item);
  imageUrl.value = item.image ?? '';
  imageAlt.value = item.image_alt ?? '';
  featured.value = item.featured;
  seoNoindex.value = item.seo_noindex;
  seoMetaTitle.value = item.seo_meta_title ?? '';
  seoMetaDescription.value = item.seo_meta_description ?? '';
  drawerOpen.value = true;

  loadingDetail.value = true;
  try {
    const res = await erpApi.blog.get(item.id);
    if (editing.value?.id === item.id) {
      editing.value = res.item;
      bodyHtml.value = res.item.body_html || '<p></p>';
      imagePreviewSrc.value = resolvePreviewUrl(res.item);
    }
  } catch (err) {
    formError.value = `Gagal memuat isi lengkap artikel: ${(err as Error).message}`;
  } finally {
    loadingDetail.value = false;
  }
}

function closeDrawer(): void {
  drawerOpen.value = false;
}

function handleTitleInput(): void {
  if (!editing.value && !slugLockedManual.value) {
    slug.value = toSlugPreview(title.value);
  }
}

function handleSlugInput(): void {
  slugLockedManual.value = true;
}

async function handleCoverUpload(event: Event): Promise<void> {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = '';
  if (!file) return;
  formError.value = null;
  uploadingCover.value = true;
  try {
    const key = await uploadFileViaPresign('blog', file);
    imageKey.value = key;
    imagePreviewSrc.value = trackBlobUrl(URL.createObjectURL(file));
    imageUrl.value = '';
  } catch (err) {
    formError.value = (err as Error).message;
  } finally {
    uploadingCover.value = false;
  }
}

function clearCoverUpload(): void {
  imageKey.value = null;
  imagePreviewSrc.value = imageUrl.value.trim()
    ? imageUrl.value.trim().startsWith('/')
      ? `${PUBLIC_WEB_ORIGIN}${imageUrl.value.trim()}`
      : imageUrl.value.trim()
    : null;
}

async function generateCoverAiForCurrentForm(overridePrompt?: string): Promise<void> {
  const cleanTitle = title.value.trim();
  const promptTrimmed = (overridePrompt ?? coverAiPrompt.value).trim();
  if (cleanTitle.length < 3 && promptTrimmed.length < 4) {
    coverAiFeedback.value = {
      kind: 'error',
      text: 'Isi judul artikel minimal 3 karakter atau tulis prompt cover AI.',
    };
    return;
  }

  generatingCover.value = true;
  coverAiFeedback.value = null;
  formError.value = null;
  const tags = tagsText.value
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean);

  try {
    const res = await erpApi.ai.blogCover({
      title: cleanTitle || undefined,
      slug: slug.value.trim() || undefined,
      category: category.value.trim() || 'Web Development',
      description: description.value.trim() || undefined,
      tags,
      custom_prompt: promptTrimmed || undefined,
      theme: coverAiTheme.value,
      mode: coverAiMode.value,
      apply_to_post: false,
    });

    if (res.mode === 'raster_ai' && res.image_key) {
      imageKey.value = res.image_key;
      imagePreviewSrc.value = res.image_preview_url;
      imageUrl.value = '';
      if (!imageAlt.value.trim() && res.image_alt) {
        imageAlt.value = res.image_alt;
      }
      coverAiFeedback.value = {
        kind: 'success',
        text: `Cover raster AI (${res.model}) berhasil dibuat dan disimpan ke Storage.`,
      };
      return;
    }

    const coverFile = await renderBlogStudioCover(
      res.art_direction,
      coverAiTheme.value,
      slug.value.trim() || cleanTitle || 'blog-cover-ai',
    );
    const uploadedKey = await uploadFileViaPresign('blog', coverFile);
    imageKey.value = uploadedKey;
    imagePreviewSrc.value = trackBlobUrl(URL.createObjectURL(coverFile));
    imageUrl.value = '';
    if (!imageAlt.value.trim() && res.image_alt) {
      imageAlt.value = res.image_alt;
    }
    coverAiFeedback.value = {
      kind: res.raster_notice ? 'info' : 'success',
      text: res.raster_notice
        ? `Cover Studio WebP selesai (${res.model}). ${res.raster_notice}`
        : `Cover Studio AI (${res.model}) berhasil dirender ke WebP dan disimpan.`,
    };
  } catch (err) {
    coverAiFeedback.value = {
      kind: 'error',
      text: (err as Error).message || 'Gagal membuat cover AI.',
    };
  } finally {
    generatingCover.value = false;
  }
}

const blogAutofillMut = useMutation({
  mutationFn: erpApi.ai.blogAutofill,
  onSuccess: async (res) => {
    preAutofillSnapshot.value = {
      title: title.value,
      slug: slug.value,
      slugLockedManual: slugLockedManual.value,
      category: category.value,
      description: description.value,
      bodyHtml: bodyHtml.value,
      tagsText: tagsText.value,
      imageKey: imageKey.value,
      imagePreviewSrc: imagePreviewSrc.value,
      imageUrl: imageUrl.value,
      imageAlt: imageAlt.value,
      seoMetaTitle: seoMetaTitle.value,
      seoMetaDescription: seoMetaDescription.value,
    };

    const d = res.draft;
    const overwrite = autofillMode.value === 'overwrite';

    const nextTitle = overwrite || !title.value.trim() ? d.title : title.value;
    title.value = nextTitle;
    if (overwrite || !slug.value.trim()) {
      slug.value = editing.value ? slug.value || d.slug : d.slug;
    }
    if (overwrite || !category.value.trim()) {
      category.value = d.category;
    }
    if (overwrite || !description.value.trim()) {
      description.value = d.description;
    }
    if (overwrite || !bodyHtml.value.trim() || bodyHtml.value.trim() === '<p></p>') {
      bodyHtml.value = d.body_html;
    }
    if (overwrite || !tagsText.value.trim()) {
      tagsText.value = d.tags.join(', ');
    }
    if (overwrite || !imageAlt.value.trim()) {
      imageAlt.value = d.image_alt;
    }
    if (overwrite || !seoMetaTitle.value.trim()) {
      seoMetaTitle.value = d.seo_meta_title;
    }
    if (overwrite || !seoMetaDescription.value.trim()) {
      seoMetaDescription.value = d.seo_meta_description;
    }
    if (d.cover_prompt && !coverAiPrompt.value.trim()) {
      coverAiPrompt.value = d.cover_prompt;
    }

    autofillFeedback.value = {
      kind: 'success',
      text: `Draf artikel & SEO disusun oleh ${res.meta.model} dalam ${(res.meta.latency_ms / 1000).toFixed(1)} dtk.`,
    };

    if (autoGenerateCoverWithAi.value && (overwrite || !imageKey.value)) {
      await generateCoverAiForCurrentForm(d.cover_prompt || undefined);
    }
  },
  onError: (err) => {
    autofillFeedback.value = { kind: 'error', text: (err as Error).message };
  },
});

function handleTriggerBlogAutofill(): void {
  autofillFeedback.value = null;
  blogAutofillMut.mutate({
    brief: autofillBrief.value.trim() || undefined,
    title: title.value.trim() || undefined,
    category: category.value.trim() || undefined,
    keywords_hint: autofillKeywords.value.trim() || undefined,
    tone: autofillTone.value.trim() || undefined,
    language: locale.value,
  });
}

function handleRestoreAutofillSnapshot(): void {
  const snap = preAutofillSnapshot.value;
  if (!snap) return;
  title.value = snap.title;
  slug.value = snap.slug;
  slugLockedManual.value = snap.slugLockedManual;
  category.value = snap.category;
  description.value = snap.description;
  bodyHtml.value = snap.bodyHtml;
  tagsText.value = snap.tagsText;
  imageKey.value = snap.imageKey;
  imagePreviewSrc.value = snap.imagePreviewSrc;
  imageUrl.value = snap.imageUrl;
  imageAlt.value = snap.imageAlt;
  seoMetaTitle.value = snap.seoMetaTitle;
  seoMetaDescription.value = snap.seoMetaDescription;
  preAutofillSnapshot.value = null;
  autofillFeedback.value = { kind: 'success', text: 'Isian formulir sebelum AI dipulihkan.' };
}

async function runBatchGenerateCovers(): Promise<void> {
  if (batchRunning.value || !canUpdate.value) return;
  const targets = missingCoverItems.value.length > 0 ? missingCoverItems.value : items.value;
  if (targets.length === 0) return;

  batchRunning.value = true;
  batchCancelRequested.value = false;
  let successCount = 0;
  let errorCount = 0;

  try {
    for (let i = 0; i < targets.length; i++) {
      if (batchCancelRequested.value) break;
      const post = targets[i];
      batchProgress.value = { done: i, total: targets.length, currentTitle: post.title };

      try {
        const res = await erpApi.ai.blogCover({
          post_id: post.id,
          title: post.title,
          slug: post.slug,
          category: post.category,
          description: post.description,
          tags: post.tags ?? [],
          theme: i % 4 === 3 ? 'light' : 'dark',
          mode: 'auto',
          apply_to_post: true,
        });

        if (res.mode === 'ai_studio') {
          const file = await renderBlogStudioCover(
            res.art_direction,
            i % 4 === 3 ? 'light' : 'dark',
            post.slug,
          );
          const key = await uploadFileViaPresign('blog', file);
          await erpApi.blog.update(post.id, {
            image_key: key,
            image_alt: post.image_alt || res.image_alt,
          });
        }
        successCount += 1;
      } catch {
        errorCount += 1;
      }
    }

    await queryClient.invalidateQueries({ queryKey: ['blog-posts'] });
    feedback.value = {
      kind: errorCount > 0 && successCount === 0 ? 'error' : 'success',
      text: batchCancelRequested.value
        ? `Pembuatan cover massal dihentikan (${successCount} selesai).`
        : `Selesai membuat ${successCount}/${targets.length} cover blog AI${errorCount > 0 ? ` (${errorCount} gagal)` : ''}.`,
    };
  } finally {
    batchRunning.value = false;
    batchProgress.value = null;
  }
}

const saveMut = useMutation({
  mutationFn: async () => {
    const cleanTitle = title.value.trim();
    if (!cleanTitle) throw new Error('Judul artikel wajib diisi.');
    if (!bodyHtml.value.trim() || bodyHtml.value.trim() === '<p></p>') {
      throw new Error('Konten artikel wajib diisi.');
    }

    const tags = tagsText.value
      .split(',')
      .map((s) => s.trim())
      .filter((s) => s.length > 0);

    const payload: BlogPostUpsertPayload = {
      title: cleanTitle,
      slug: slug.value.trim() || undefined,
      locale: locale.value,
      status: status.value,
      category: category.value.trim() || 'Web Development',
      author: author.value.trim() || 'Ekalliptus Digital',
      description: description.value.trim(),
      body_html: bodyHtml.value,
      tags,
      image_key: imageKey.value,
      image: imageKey.value ? null : imageUrl.value.trim() || null,
      image_alt: imageAlt.value.trim() || null,
      featured: featured.value,
      seo_noindex: seoNoindex.value,
      seo_meta_title: seoMetaTitle.value.trim() || null,
      seo_meta_description: seoMetaDescription.value.trim() || null,
    };

    if (editing.value) {
      return erpApi.blog.update(editing.value.id, payload);
    }
    return erpApi.blog.create(payload);
  },
  onSuccess: async (res) => {
    await queryClient.invalidateQueries({ queryKey: ['blog-posts'] });
    feedback.value = {
      kind: 'success',
      text: editing.value
        ? `Artikel "${res.item.title}" berhasil diperbarui.`
        : `Artikel "${res.item.title}" berhasil dibuat.`,
    };
    drawerOpen.value = false;
  },
  onError: (err) => {
    formError.value = (err as Error).message;
  },
});

const toggleFlagMut = useMutation({
  mutationFn: async (params: {
    id: string;
    patch: Partial<Pick<BlogPostUpsertPayload, 'status' | 'featured'>>;
  }) => erpApi.blog.update(params.id, params.patch),
  onSuccess: async () => {
    await queryClient.invalidateQueries({ queryKey: ['blog-posts'] });
  },
  onError: (err) => {
    feedback.value = { kind: 'error', text: (err as Error).message };
  },
});

const deleteMut = useMutation({
  mutationFn: async (id: string) => erpApi.blog.remove(id),
  onSuccess: async () => {
    confirmDeleteId.value = null;
    await queryClient.invalidateQueries({ queryKey: ['blog-posts'] });
    feedback.value = { kind: 'success', text: 'Artikel berhasil dihapus permanen.' };
  },
  onError: (err) => {
    feedback.value = { kind: 'error', text: (err as Error).message };
  },
});

function handleSubmit(): void {
  if (loadingDetail.value) return;
  formError.value = null;
  saveMut.mutate();
}

function handleCardImgError(event: Event): void {
  const img = event.target as HTMLImageElement | null;
  if (img && !img.src.endsWith('/blog/placeholder.svg')) {
    img.src = `${PUBLIC_WEB_ORIGIN}/blog/placeholder.svg`;
  }
}
</script>

<template>
  <EmptyState
    v-if="!canView"
    title="Akses Modul Blog Ditolak"
    description="Role Anda tidak memiliki izin melihat atau mengelola modul Blog & Artikel."
  />

  <ModulePageSkeleton v-else-if="blogQuery.isLoading.value" variant="blog" />

  <ErrorState
    v-else-if="blogQuery.isError.value"
    :message="(blogQuery.error.value as Error).message"
    @retry="() => void blogQuery.refetch()"
  />

  <div v-else class="space-y-6">
    <!-- Header -->
    <div class="flex flex-wrap items-center justify-between gap-4">
      <div class="min-w-0 space-y-1">
        <h2 class="font-display text-lg font-bold text-text-primary">
          Manajemen Blog & Artikel Web
        </h2>
        <p class="text-xs text-text-secondary">
          Kelola artikel SEO dan rich content untuk halaman
          <span class="font-mono font-semibold text-text-primary">ekalliptus.com/id/blog</span>
          serta RSS/Sitemap otomatis.
        </p>
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <button
          v-if="canUpdate && items.length > 0"
          type="button"
          :disabled="batchRunning"
          class="inline-flex min-h-[44px] cursor-pointer items-center gap-2 rounded-md border border-border-strong bg-surface px-3.5 py-2 text-xs font-semibold text-text-primary hover:bg-surface-subtle disabled:opacity-50"
          @click="runBatchGenerateCovers"
        >
          <Sparkles class="h-4 w-4 text-accent" aria-hidden="true" />
          <span>
            {{
              batchRunning && batchProgress
                ? `Memproses ${batchProgress.done}/${batchProgress.total}...`
                : missingCoverItems.length > 0
                  ? `Generate Cover AI (${missingCoverItems.length} Artikel)`
                  : 'Regenerate Cover AI Semua'
            }}
          </span>
        </button>
        <a
          href="https://ekalliptus.com/id/blog"
          target="_blank"
          rel="noopener noreferrer"
          class="inline-flex min-h-[44px] cursor-pointer items-center gap-2 rounded-md border border-border-strong bg-surface px-3.5 py-2 text-xs font-semibold text-text-primary hover:bg-surface-subtle focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
        >
          <ExternalLink class="h-4 w-4" aria-hidden="true" />
          <span>Lihat Blog Publik</span>
        </a>
        <button
          v-if="canCreate"
          type="button"
          class="inline-flex min-h-[44px] cursor-pointer items-center gap-2 rounded-md bg-accent px-4 py-2 text-xs font-semibold text-on-accent hover:bg-accent-hover focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
          @click="openCreateDrawer"
        >
          <Plus class="h-4 w-4" aria-hidden="true" />
          <span>Tulis Artikel</span>
        </button>
      </div>
    </div>

    <!-- Batch Cover Progress -->
    <div
      v-if="batchRunning && batchProgress"
      role="status"
      class="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-accent/40 bg-accent/10 px-4 py-3 text-xs font-medium text-text-primary"
    >
      <div class="min-w-0 flex-1 space-y-1">
        <p class="font-semibold">
          Membuat Cover AI ({{ batchProgress.done }}/{{ batchProgress.total }}):
          <span class="font-normal text-text-secondary">{{ batchProgress.currentTitle }}</span>
        </p>
      </div>
      <button
        type="button"
        class="min-h-[36px] cursor-pointer rounded border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:bg-canvas"
        @click="batchCancelRequested = true"
      >
        Hentikan
      </button>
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
        <p class="text-[11px] font-medium text-text-secondary">Total Artikel</p>
        <p class="mt-1 font-display text-2xl font-bold text-text-primary tabular-nums">
          {{ stats.total }}
        </p>
      </div>
      <div class="rounded-lg border border-border bg-surface p-4">
        <p class="text-[11px] font-medium text-text-secondary">Published</p>
        <p
          class="mt-1 font-display text-2xl font-bold text-[#15803D] tabular-nums dark:text-[#22C55E]"
        >
          {{ stats.published }}
        </p>
      </div>
      <div class="rounded-lg border border-border bg-surface p-4">
        <p class="text-[11px] font-medium text-text-secondary">Draft</p>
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
          Cari judul, slug, deskripsi, atau tag artikel
        </label>
        <input
          :id="`${baseId}-search`"
          v-model="searchQuery"
          type="search"
          placeholder="Cari judul, slug, atau tag..."
          class="h-11 w-full rounded-md border border-border bg-canvas pr-3 pl-9 text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
        />
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <label :for="`${baseId}-status-filter`" class="sr-only">Filter status artikel</label>
        <select
          :id="`${baseId}-status-filter`"
          v-model="statusFilter"
          class="h-11 cursor-pointer rounded-md border border-border bg-canvas px-3 text-xs font-medium text-text-primary focus:border-accent focus:outline-none"
        >
          <option value="all">Semua Status</option>
          <option value="published">Published</option>
          <option value="draft">Draft</option>
        </select>

        <label :for="`${baseId}-category-filter`" class="sr-only">Filter kategori artikel</label>
        <select
          :id="`${baseId}-category-filter`"
          v-model="categoryFilter"
          class="h-11 cursor-pointer rounded-md border border-border bg-canvas px-3 text-xs font-medium text-text-primary focus:border-accent focus:outline-none"
        >
          <option value="all">Semua Kategori</option>
          <option v-for="cat in categories" :key="cat" :value="cat">
            {{ cat }}
          </option>
        </select>
      </div>
    </div>

    <!-- Empty States & Cards -->
    <EmptyState
      v-if="items.length === 0"
      title="Belum Ada Artikel Blog"
      description="Tulis artikel pertama Anda di sini agar tayang di ekalliptus.com/id/blog dan terindeks Google."
      :action-label="canCreate ? 'Tulis Artikel Pertama' : undefined"
      @action="openCreateDrawer"
    />

    <EmptyState
      v-else-if="filteredItems.length === 0"
      title="Tidak Ada Artikel yang Cocok"
      description="Tidak ditemukan artikel sesuai kata kunci atau filter yang aktif."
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
          class="relative aspect-[16/9] w-full overflow-hidden border-b border-border bg-surface-subtle"
        >
          <img
            v-if="resolvePreviewUrl(item)"
            :src="resolvePreviewUrl(item)!"
            :alt="item.image_alt || item.title"
            width="640"
            height="360"
            loading="lazy"
            class="h-full w-full object-cover"
            @error="handleCardImgError"
          />
          <div
            v-else
            class="flex h-full w-full flex-col items-center justify-center gap-1.5 text-text-secondary"
          >
            <FileText class="h-7 w-7" aria-hidden="true" />
            <span class="text-[11px] font-medium">Tanpa gambar cover</span>
          </div>

          <div class="absolute top-2.5 left-2.5 flex flex-wrap gap-1.5">
            <StatusBadge
              :tone="item.status === 'published' ? 'success' : 'neutral'"
              :label="item.status === 'published' ? 'Published' : 'Draft'"
            />
            <StatusBadge v-if="item.featured" tone="accent" label="Unggulan" />
            <StatusBadge v-if="item.seo_noindex" tone="warning" label="Noindex" />
          </div>
        </div>

        <div class="flex flex-1 flex-col gap-3 p-4">
          <div class="flex items-center justify-between gap-2 text-[11px] text-text-secondary">
            <span class="rounded bg-surface-subtle px-2 py-0.5 font-semibold text-text-primary">
              {{ item.category }}
            </span>
            <span class="inline-flex items-center gap-1">
              <Calendar class="h-3 w-3" aria-hidden="true" />
              {{ formatDateTimeId(item.publish_date) }}
            </span>
          </div>

          <div class="space-y-1">
            <h3 class="line-clamp-2 font-display text-sm font-bold leading-snug text-text-primary">
              {{ item.title }}
            </h3>
            <p class="truncate font-mono text-[11px] text-text-secondary">
              /{{ item.locale }}/blog/{{ item.slug }}
            </p>
          </div>

          <p class="line-clamp-2 text-xs leading-relaxed text-text-secondary">
            {{ item.description || 'Belum ada ringkasan artikel.' }}
          </p>

          <div v-if="(item.tags ?? []).length > 0" class="flex flex-wrap gap-1">
            <span
              v-for="tag in item.tags.slice(0, 4)"
              :key="tag"
              class="rounded-full border border-border bg-canvas px-2 py-0.5 text-[10px] font-medium text-text-secondary"
            >
              #{{ tag }}
            </span>
            <span
              v-if="item.tags.length > 4"
              class="rounded-full border border-border bg-canvas px-2 py-0.5 text-[10px] font-medium text-text-secondary"
            >
              +{{ item.tags.length - 4 }}
            </span>
          </div>

          <div class="mt-auto space-y-2 border-t border-border pt-3">
            <div class="flex flex-wrap items-center gap-1.5">
              <button
                v-if="canUpdate"
                type="button"
                class="inline-flex min-h-[44px] flex-1 cursor-pointer items-center justify-center gap-1.5 rounded-md border border-border-strong bg-surface px-2.5 text-xs font-semibold text-text-primary hover:bg-surface-subtle"
                @click="
                  toggleFlagMut.mutate({
                    id: item.id,
                    patch: { status: item.status === 'published' ? 'draft' : 'published' },
                  })
                "
              >
                <EyeOff v-if="item.status === 'published'" class="h-3.5 w-3.5" aria-hidden="true" />
                <Eye v-else class="h-3.5 w-3.5" aria-hidden="true" />
                <span>{{ item.status === 'published' ? 'Jadikan Draft' : 'Publish' }}</span>
              </button>

              <button
                v-if="canUpdate"
                type="button"
                :aria-label="item.featured ? 'Hapus dari unggulan' : 'Tandai unggulan'"
                :class="[
                  'inline-flex min-h-[44px] min-w-[44px] cursor-pointer items-center justify-center rounded-md border px-2.5 text-xs font-semibold',
                  item.featured
                    ? 'border-accent bg-accent/10 text-accent'
                    : 'border-border-strong bg-surface text-text-secondary hover:bg-surface-subtle hover:text-text-primary',
                ]"
                @click="
                  toggleFlagMut.mutate({
                    id: item.id,
                    patch: { featured: !item.featured },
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
                v-if="item.status === 'published'"
                :href="item.public_url"
                target="_blank"
                rel="noopener noreferrer"
                :aria-label="`Buka ${item.title} di ekalliptus.com`"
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
                <span class="font-medium">Hapus permanen artikel ini?</span>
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
                <span>Hapus Artikel</span>
              </button>
            </template>
          </div>
        </div>
      </article>
    </div>

    <!-- SlideOver Create / Edit Form -->
    <SlideOver
      :open="drawerOpen"
      size="xl"
      :title="editing ? `Edit Artikel: ${editing.title}` : 'Tulis Artikel Blog Baru'"
      subtitle="Simpan dan publikasikan artikel ke ekalliptus.com/id/blog, RSS feed, dan sitemap SEO."
      @close="closeDrawer"
    >
      <form class="space-y-4 pb-6" @submit.prevent="handleSubmit">
        <div
          v-if="loadingDetail"
          class="rounded-md border border-border bg-surface-subtle p-3 text-xs font-medium text-text-secondary"
        >
          Memuat isi lengkap artikel...
        </div>

        <div
          v-if="formError"
          role="alert"
          class="rounded-md border border-[#FCA5A5] bg-danger-soft p-3 text-xs font-medium text-[#991B1B] dark:border-[#991B1B] dark:text-[#FCA5A5]"
        >
          {{ formError }}
        </div>

        <!-- Panel AI Auto-Fill Artikel & SEO -->
        <div
          v-if="canUseAi"
          class="space-y-3 rounded-lg border border-border-strong bg-surface-subtle p-3.5"
        >
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-2">
              <SlidersHorizontal class="h-4 w-4 text-accent" aria-hidden="true" />
              <span class="text-xs font-bold text-text-primary">
                Auto-Generate Artikel, SEO &amp; Cover (AI)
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

          <div class="space-y-2">
            <label
              :for="`${baseId}-autofill-brief`"
              class="block text-[11px] font-medium text-text-secondary"
            >
              Tulis topik atau brief artikel yang ingin dibuat; AI akan mengisi judul, slug, isi HTML lengkap, tag, dan metadata SEO.
            </label>
            <textarea
              :id="`${baseId}-autofill-brief`"
              v-model="autofillBrief"
              rows="2"
              maxlength="2000"
              placeholder="Contoh: Panduan lengkap memilih hosting & domain cepat untuk website company profile UMKM tahun 2026."
              class="w-full rounded-md border border-border bg-canvas px-3 py-2 text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
            />
            <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <input
                v-model="autofillKeywords"
                type="text"
                placeholder="Kata kunci opsional (mis. hosting, domain, SEO)"
                class="h-9 rounded-md border border-border bg-canvas px-3 text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
              />
              <input
                v-model="autofillTone"
                type="text"
                placeholder="Gaya bahasa artikel"
                class="h-9 rounded-md border border-border bg-canvas px-3 text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
              />
            </div>
          </div>

          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex flex-wrap items-center gap-3 text-[11px] text-text-primary">
              <label class="inline-flex min-h-[36px] cursor-pointer items-center gap-1.5 font-medium">
                <input
                  v-model="autofillMode"
                  type="radio"
                  :name="`${baseId}-autofill-mode`"
                  value="overwrite"
                  class="cursor-pointer accent-accent"
                />
                <span>Timpa semua draf</span>
              </label>
              <label class="inline-flex min-h-[36px] cursor-pointer items-center gap-1.5 font-medium">
                <input
                  v-model="autofillMode"
                  type="radio"
                  :name="`${baseId}-autofill-mode`"
                  value="fill_empty"
                  class="cursor-pointer accent-accent"
                />
                <span>Isi kolom kosong saja</span>
              </label>
              <label class="inline-flex min-h-[36px] cursor-pointer items-center gap-1.5 font-medium">
                <input
                  v-model="autoGenerateCoverWithAi"
                  type="checkbox"
                  class="h-4 w-4 cursor-pointer accent-accent"
                />
                <span>Sekalian buat Cover AI</span>
              </label>
            </div>

            <button
              type="button"
              :disabled="
                blogAutofillMut.isPending.value ||
                generatingCover ||
                (autofillBrief.trim().length < 4 && title.trim().length < 3)
              "
              class="inline-flex min-h-[40px] cursor-pointer items-center gap-1.5 rounded-md border border-border-strong bg-surface px-3.5 text-xs font-semibold text-text-primary hover:bg-canvas disabled:cursor-not-allowed disabled:opacity-50"
              @click="handleTriggerBlogAutofill"
            >
              <Sparkles class="h-3.5 w-3.5 text-accent" aria-hidden="true" />
              <span>
                {{
                  blogAutofillMut.isPending.value
                    ? 'Menyusun Artikel...'
                    : 'Generate Artikel AI'
                }}
              </span>
            </button>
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
            <button
              v-if="preAutofillSnapshot"
              type="button"
              class="inline-flex min-h-[32px] cursor-pointer items-center gap-1 rounded border border-current px-2 font-semibold"
              @click="handleRestoreAutofillSnapshot"
            >
              <RotateCcw class="h-3 w-3" aria-hidden="true" />
              <span>Batalkan AI</span>
            </button>
          </div>
        </div>

        <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <div class="space-y-1.5 sm:col-span-2">
            <label :for="`${baseId}-title`" class="block text-xs font-semibold text-text-primary">
              Judul Artikel *
            </label>
            <input
              :id="`${baseId}-title`"
              v-model="title"
              type="text"
              required
              placeholder="Contoh: Panduan Lengkap Optimasi Kecepatan Website 2026"
              class="h-10 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary focus:border-accent focus:outline-none"
              @input="handleTitleInput"
            />
          </div>

          <div class="space-y-1.5 sm:col-span-2">
            <label :for="`${baseId}-slug`" class="block text-xs font-semibold text-text-primary">
              Slug URL *
            </label>
            <input
              :id="`${baseId}-slug`"
              v-model="slug"
              type="text"
              placeholder="otomatis-dari-judul-artikel"
              class="h-10 w-full rounded-md border border-border bg-canvas px-3 font-mono text-xs text-text-primary focus:border-accent focus:outline-none"
              @input="handleSlugInput"
            />
          </div>

          <div class="space-y-1.5">
            <label :for="`${baseId}-category`" class="block text-xs font-semibold text-text-primary">
              Kategori
            </label>
            <select
              :id="`${baseId}-category`"
              v-model="category"
              class="h-10 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary focus:border-accent focus:outline-none"
            >
              <option v-for="cat in categories" :key="cat" :value="cat">{{ cat }}</option>
            </select>
          </div>

          <div class="space-y-1.5">
            <label :for="`${baseId}-status`" class="block text-xs font-semibold text-text-primary">
              Status Tayang
            </label>
            <select
              :id="`${baseId}-status`"
              v-model="status"
              class="h-10 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary focus:border-accent focus:outline-none"
            >
              <option value="published">Published (Tayang Publik)</option>
              <option value="draft">Draft (Internal)</option>
            </select>
          </div>

          <div class="space-y-1.5">
            <label :for="`${baseId}-locale`" class="block text-xs font-semibold text-text-primary">
              Bahasa / Locale
            </label>
            <select
              :id="`${baseId}-locale`"
              v-model="locale"
              class="h-10 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary focus:border-accent focus:outline-none"
            >
              <option value="id">Indonesia (id)</option>
              <option value="en">English (en)</option>
            </select>
          </div>

          <div class="space-y-1.5">
            <label :for="`${baseId}-author`" class="block text-xs font-semibold text-text-primary">
              Penulis
            </label>
            <input
              :id="`${baseId}-author`"
              v-model="author"
              type="text"
              placeholder="Ekalliptus Digital"
              class="h-10 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary focus:border-accent focus:outline-none"
            />
          </div>
        </div>

        <!-- Ringkasan & Tags -->
        <div class="space-y-1.5">
          <label :for="`${baseId}-desc`" class="block text-xs font-semibold text-text-primary">
            Ringkasan / Excerpt
          </label>
          <textarea
            :id="`${baseId}-desc`"
            v-model="description"
            rows="2"
            placeholder="Ringkasan singkat artikel yang tampil di kartu listing dan snippet meta."
            class="w-full rounded-md border border-border bg-canvas px-3 py-2 text-xs text-text-primary focus:border-accent focus:outline-none"
          />
        </div>

        <div class="space-y-1.5">
          <label :for="`${baseId}-tags`" class="block text-xs font-semibold text-text-primary">
            Tags (pisahkan dengan koma)
          </label>
          <input
            :id="`${baseId}-tags`"
            v-model="tagsText"
            type="text"
            placeholder="Website, SEO, Cloud, Maintenance"
            class="h-10 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary focus:border-accent focus:outline-none"
          />
        </div>

        <!-- Cover Image -->
        <div class="space-y-2.5 rounded-lg border border-border bg-surface-subtle p-3">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="flex items-center gap-1.5 text-xs font-semibold text-text-primary">
              <ImageIcon class="h-4 w-4 text-accent" aria-hidden="true" />
              Gambar Cover Artikel
            </span>
            <div class="flex flex-wrap items-center gap-2">
              <button
                v-if="canUseAi"
                type="button"
                :disabled="generatingCover || uploadingCover"
                class="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-md bg-accent px-2.5 text-[11px] font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50"
                @click="() => void generateCoverAiForCurrentForm()"
              >
                <Sparkles class="h-3.5 w-3.5" aria-hidden="true" />
                <span>{{ generatingCover ? 'Membuat Cover...' : 'Generate Cover AI' }}</span>
              </button>
              <button
                v-if="canUseAi"
                type="button"
                class="inline-flex h-8 cursor-pointer items-center gap-1 rounded-md border border-border bg-surface px-2 text-[11px] font-medium text-text-secondary hover:text-text-primary"
                @click="showCoverAiOptions = !showCoverAiOptions"
              >
                <span>{{ showCoverAiOptions ? 'Tutup Opsi AI' : 'Opsi AI' }}</span>
              </button>
              <label
                class="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-md border border-border-strong bg-surface px-2.5 text-[11px] font-semibold text-text-primary hover:bg-canvas"
              >
                <Upload class="h-3.5 w-3.5" aria-hidden="true" />
                <span>{{ uploadingCover ? 'Mengunggah...' : 'Upload Storage' }}</span>
                <input
                  type="file"
                  accept="image/webp,image/png,image/jpeg,image/avif"
                  class="sr-only"
                  :disabled="uploadingCover"
                  @change="handleCoverUpload"
                />
              </label>
              <button
                v-if="imageKey"
                type="button"
                class="inline-flex h-8 cursor-pointer items-center gap-1 rounded-md border border-border bg-surface px-2 text-[11px] text-text-secondary hover:text-text-primary"
                @click="clearCoverUpload"
              >
                <X class="h-3.5 w-3.5" aria-hidden="true" />
                <span>Reset Upload</span>
              </button>
            </div>
          </div>

          <div
            v-if="showCoverAiOptions && canUseAi"
            class="space-y-2 rounded-md border border-border bg-canvas p-2.5"
          >
            <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <div>
                <label class="mb-1 block text-[11px] font-medium text-text-secondary">
                  Mode Cover AI
                </label>
                <select
                  v-model="coverAiMode"
                  class="h-8 w-full rounded border border-border bg-surface px-2 text-xs text-text-primary"
                >
                  <option value="auto">Otomatis (Raster Image AI jika ada, fallback Studio WebP)</option>
                  <option value="raster">Khusus Image Generator Router</option>
                  <option value="studio">Studio Cover AI (16:9 WebP)</option>
                </select>
              </div>
              <div>
                <label class="mb-1 block text-[11px] font-medium text-text-secondary">
                  Tema Studio Cover
                </label>
                <select
                  v-model="coverAiTheme"
                  class="h-8 w-full rounded border border-border bg-surface px-2 text-xs text-text-primary"
                >
                  <option value="dark">Gelap Editorial (Dark Slate)</option>
                  <option value="light">Terang Editorial (Clean Paper)</option>
                </select>
              </div>
            </div>
            <div>
              <label class="mb-1 block text-[11px] font-medium text-text-secondary">
                Prompt Visual Tambahan (opsional)
              </label>
              <input
                v-model="coverAiPrompt"
                type="text"
                placeholder="Misal: Ilustrasi minimal server cloud modern dengan cahaya hijau emerald"
                class="h-8 w-full rounded border border-border bg-surface px-2.5 text-xs text-text-primary"
              />
            </div>
          </div>

          <div
            v-if="coverAiFeedback"
            role="status"
            :class="[
              'rounded-md border px-3 py-2 text-[11px] font-medium',
              coverAiFeedback.kind === 'success'
                ? 'border-[#86EFAC] bg-[#F0FDF4] text-[#166534] dark:border-[#166534] dark:bg-[#052E16] dark:text-[#86EFAC]'
                : coverAiFeedback.kind === 'info'
                  ? 'border-border bg-canvas text-text-primary'
                  : 'border-[#FCA5A5] bg-danger-soft text-[#991B1B] dark:border-[#991B1B] dark:text-[#FCA5A5]',
            ]"
          >
            {{ coverAiFeedback.text }}
          </div>

          <div
            v-if="imagePreviewSrc"
            class="overflow-hidden rounded-md border border-border bg-canvas"
          >
            <img
              :src="imagePreviewSrc"
              :alt="imageAlt || title || 'Preview cover'"
              class="max-h-44 w-full object-cover"
              @error="handleCardImgError"
            />
          </div>

          <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
            <div>
              <label :for="`${baseId}-img`" class="mb-1 block text-[11px] font-medium text-text-secondary">
                Path / URL Fallback ({{ imageKey ? 'Digantikan upload storage' : 'Opsional' }})
              </label>
              <input
                :id="`${baseId}-img`"
                v-model="imageUrl"
                type="text"
                :disabled="Boolean(imageKey)"
                placeholder="/blog/placeholder.svg atau https://..."
                class="h-9 w-full rounded border border-border bg-canvas px-2.5 text-xs text-text-primary disabled:opacity-50"
              />
            </div>
            <div>
              <label :for="`${baseId}-imgalt`" class="mb-1 block text-[11px] font-medium text-text-secondary">
                Alt Text Gambar
              </label>
              <input
                :id="`${baseId}-imgalt`"
                v-model="imageAlt"
                type="text"
                placeholder="Deskripsi gambar untuk SEO & aksesibilitas"
                class="h-9 w-full rounded border border-border bg-canvas px-2.5 text-xs text-text-primary"
              />
            </div>
          </div>
        </div>

        <!-- Konten Artikel Rich HTML -->
        <div class="space-y-1.5">
          <span class="block text-xs font-semibold text-text-primary">
            Isi Konten Artikel (Visual / HTML) *
          </span>
          <BlogRichEditor v-model="bodyHtml" :disabled="loadingDetail" />
        </div>

        <!-- Opsi Unggulan & SEO -->
        <div class="space-y-3 rounded-lg border border-border bg-surface-subtle p-3">
          <div class="flex flex-wrap gap-4">
            <label class="inline-flex cursor-pointer items-center gap-2 text-xs font-medium text-text-primary">
              <input v-model="featured" type="checkbox" class="h-4 w-4 accent-accent" />
              <span>Jadikan Artikel Unggulan (Featured)</span>
            </label>
            <label class="inline-flex cursor-pointer items-center gap-2 text-xs font-medium text-text-primary">
              <input v-model="seoNoindex" type="checkbox" class="h-4 w-4 accent-accent" />
              <span>SEO Noindex (sembunyikan dari feed & sitemap)</span>
            </label>
          </div>

          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div class="space-y-1">
              <label :for="`${baseId}-seotitle`" class="block text-[11px] font-medium text-text-secondary">
                SEO Meta Title (opsional)
              </label>
              <input
                :id="`${baseId}-seotitle`"
                v-model="seoMetaTitle"
                type="text"
                placeholder="Kosongkan untuk pakai judul utama"
                class="h-9 w-full rounded border border-border bg-canvas px-2.5 text-xs text-text-primary"
              />
            </div>
            <div class="space-y-1">
              <label :for="`${baseId}-seodesc`" class="block text-[11px] font-medium text-text-secondary">
                SEO Meta Description (opsional)
              </label>
              <input
                :id="`${baseId}-seodesc`"
                v-model="seoMetaDescription"
                type="text"
                placeholder="Kosongkan untuk pakai ringkasan artikel"
                class="h-9 w-full rounded border border-border bg-canvas px-2.5 text-xs text-text-primary"
              />
            </div>
          </div>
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
            :disabled="saveMut.isPending.value || loadingDetail || uploadingCover"
            class="min-h-[44px] cursor-pointer rounded-md bg-accent px-5 text-xs font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50"
          >
            {{
              saveMut.isPending.value
                ? 'Menyimpan...'
                : editing
                  ? 'Simpan Perubahan'
                  : 'Terbitkan Artikel'
            }}
          </button>
        </div>
      </form>
    </SlideOver>
  </div>
</template>
