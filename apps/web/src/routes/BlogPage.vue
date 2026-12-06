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
  Search,
  Star,
  Trash2,
  Upload,
  X,
} from 'lucide-vue-next';
import { computed, onUnmounted, ref, useId } from 'vue';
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
        <div class="space-y-2 rounded-lg border border-border bg-surface-subtle p-3">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="flex items-center gap-1.5 text-xs font-semibold text-text-primary">
              <ImageIcon class="h-4 w-4 text-accent" aria-hidden="true" />
              Gambar Cover Artikel
            </span>
            <div class="flex items-center gap-2">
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
