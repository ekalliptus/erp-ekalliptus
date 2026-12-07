<script setup lang="ts">
import {
  AI_PROVIDERS,
  hasPermission,
  type AiFeatureKey,
  type AiProvider,
} from '@ekalliptus/contracts';
import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query';
import type { ColumnDef } from '@tanstack/vue-table';
import {
  Activity,
  AlertCircle,
  Check,
  Cpu,
  Eye,
  EyeOff,
  FileText,
  Image as ImageIcon,
  KeyRound,
  MessageSquare,
  Play,
  RefreshCw,
  SlidersHorizontal,
  Trash2,
} from 'lucide-vue-next';
import { computed, h, ref, useId, watch } from 'vue';
import DataTable from '../components/DataTable.vue';
import { ModulePageSkeleton } from '../components/Skeleton.ts';
import { EmptyState, ErrorState } from '../components/StateViews.ts';
import { StatusBadge, type BadgeTone } from '../components/statusBadge.ts';
import {
  erpApi,
  type AiFeatureConfigView,
  type AiProviderPresetView,
  type AiRouterModelsResponse,
  type AiUsageLogRow,
  type BlogAutofillDraft,
  type BlogCoverArtDirection,
  type MeResponse,
  type PortfolioAutofillDraft,
} from '../lib/api.ts';
import { formatDateTimeId } from '../lib/format.ts';
import { useCurrentMe } from '../lib/me.ts';

type ActiveTab = AiFeatureKey | 'logs';

interface FeatureFormState {
  isEnabled: boolean;
  provider: AiProvider;
  customEndpoint: string;
  model: string;
  apiKeyInput: string;
  clearApiKey: boolean;
  useSharedKey: boolean;
  systemPrompt: string;
  temperature: string;
  maxTokens: string;
  assistantName: string;
  greetingMessage: string;
  handoffPhrasesText: string;
  fallbackMessagesText: string;
  extraInstructions: string;
}

function configToFormState(cfg: AiFeatureConfigView): FeatureFormState {
  return {
    isEnabled: cfg.is_enabled,
    provider: cfg.provider,
    customEndpoint: cfg.custom_endpoint ?? '',
    model: cfg.model,
    apiKeyInput: '',
    clearApiKey: false,
    useSharedKey: cfg.use_shared_key,
    systemPrompt: cfg.system_prompt,
    temperature: String(cfg.temperature),
    maxTokens: String(cfg.max_tokens),
    assistantName: cfg.assistant_name || 'eBot',
    greetingMessage: cfg.greeting_message,
    handoffPhrasesText: cfg.handoff_phrases.join('\n'),
    fallbackMessagesText: cfg.fallback_messages.join('\n'),
    extraInstructions: cfg.extra_instructions,
  };
}

function splitLines(raw: string): string[] {
  return raw
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
}

const LOG_STATUS_META: Record<string, { label: string; tone: BadgeTone }> = {
  ok: { label: 'Sukses', tone: 'success' },
  handoff: { label: 'Handoff WA', tone: 'info' },
  fallback: { label: 'Fallback', tone: 'warning' },
  error: { label: 'Gagal', tone: 'danger' },
};

const TABS = [
  {
    id: 'consult' as const,
    label: 'AI Konsultasi Web',
    icon: MessageSquare,
  },
  {
    id: 'portfolio_autofill' as const,
    label: 'Auto-Fill Portofolio',
    icon: SlidersHorizontal,
  },
  {
    id: 'blog_autofill' as const,
    label: 'Auto-Fill Blog',
    icon: FileText,
  },
  {
    id: 'blog_cover' as const,
    label: 'AI Cover Blog',
    icon: ImageIcon,
  },
  {
    id: 'logs' as const,
    label: 'Riwayat & Kesehatan AI',
    icon: Activity,
  },
];

const LOG_FEATURE_FILTERS = [
  { id: 'all' as const, label: 'Semua Fitur' },
  { id: 'consult' as const, label: 'AI Konsultasi' },
  { id: 'portfolio_autofill' as const, label: 'Auto-Fill Portofolio' },
  { id: 'blog_autofill' as const, label: 'Auto-Fill Blog' },
  { id: 'blog_cover' as const, label: 'AI Cover Blog' },
];

const FEATURE_LABELS: Record<AiFeatureKey, { tabTitle: string; tabDesc: string; logLabel: string; saveMsg: string; testTitle: string; testLabel: string }> = {
  consult: {
    tabTitle: 'Pengaturan Widget AI Konsultasi Publik',
    tabDesc: 'Mengontrol API, model, prompt, dan tombol aktif/nonaktif untuk widget konsultasi di ekalliptus.com.',
    logLabel: 'AI Konsultasi',
    saveMsg: 'Konfigurasi AI Konsultasi ekalliptus.com berhasil disimpan.',
    testTitle: 'Uji Koneksi & Balasan AI Konsultasi',
    testLabel: 'Contoh Pesan Pengunjung',
  },
  portfolio_autofill: {
    tabTitle: 'Pengaturan Auto-Generate Filled Form Portofolio',
    tabDesc: 'Dipakai tombol Auto-Generate Isian Form saat Anda mengunggah atau mengedit project di menu Portofolio Web.',
    logLabel: 'Auto-Fill Portofolio',
    saveMsg: 'Konfigurasi Auto-Fill AI Portofolio berhasil disimpan.',
    testTitle: 'Uji Generate Portofolio',
    testLabel: 'Contoh Catatan Singkat Project',
  },
  blog_autofill: {
    tabTitle: 'Pengaturan AI Auto-Fill Artikel & SEO Blog',
    tabDesc: 'Dipakai menu Blog & Artikel untuk menyusun draf HTML artikel, slug, ringkasan, tag, dan metadata SEO otomatis.',
    logLabel: 'Auto-Fill Blog',
    saveMsg: 'Konfigurasi AI Auto-Fill Blog berhasil disimpan.',
    testTitle: 'Uji Generate Artikel Blog',
    testLabel: 'Contoh Topik / Brief Artikel',
  },
  blog_cover: {
    tabTitle: 'Pengaturan AI Cover Generator Artikel Blog',
    tabDesc: 'Membuat cover artikel otomatis via model image router atau Studio Cover AI saat menulis artikel baru maupun generate massal.',
    logLabel: 'AI Cover Blog',
    saveMsg: 'Konfigurasi AI Cover Blog berhasil disimpan.',
    testTitle: 'Uji Arahan Visual Cover Blog',
    testLabel: 'Contoh Judul Artikel Blog',
  },
};

const props = defineProps<{
  me?: MeResponse;
}>();

const fallbackMe = props.me ? undefined : useCurrentMe();
const currentMe = computed(() => props.me ?? fallbackMe!.value);

const queryClient = useQueryClient();
const baseId = useId();

const canView = computed(() => hasPermission(currentMe.value.permissions, 'ai', 'view'));
const canUpdate = computed(() => hasPermission(currentMe.value.permissions, 'ai', 'update'));

const activeTab = ref<ActiveTab>('consult');
const logFilter = ref<'all' | AiFeatureKey>('all');
const showKey = ref(false);

const consultForm = ref<FeatureFormState | null>(null);
const autofillForm = ref<FeatureFormState | null>(null);
const blogAutofillForm = ref<FeatureFormState | null>(null);
const blogCoverForm = ref<FeatureFormState | null>(null);

const routerModels = ref<AiRouterModelsResponse | null>(null);
const routerModelsError = ref<string | null>(null);
const loadingRouterModels = ref(false);

const saveNotice = ref<{ kind: 'success' | 'error'; text: string } | null>(null);

const testPrompts = ref<Record<AiFeatureKey, string>>({
  consult: 'Halo, berapa kisaran harga pembuatan website company profile di Ekalliptus?',
  portfolio_autofill:
    'Website + aplikasi kasir UMKM multi cabang dengan laporan keuangan harian, Laravel + Flutter, siap 7 hari kerja.',
  blog_autofill: 'Strategi optimasi kecepatan website company profile dan SEO lokal untuk UMKM tahun 2026.',
  blog_cover: 'Panduan Lengkap Keamanan Website Bisnis dan Proteksi SSL 2026',
});

const testResult = ref<{
  feature: AiFeatureKey;
  ok: boolean;
  latency_ms: number;
  provider: string;
  model: string;
  reply?: string;
  parsed_preview?: PortfolioAutofillDraft | BlogAutofillDraft | BlogCoverArtDirection | null;
  total_tokens?: number | null;
  error?: string;
} | null>(null);

const configQuery = useQuery({
  queryKey: ['ai', 'config'],
  queryFn: erpApi.ai.getConfig,
  enabled: canView,
});

const logsQuery = useQuery({
  queryKey: computed(() => ['ai', 'logs', logFilter.value]),
  queryFn: () => erpApi.ai.logs({ feature: logFilter.value, limit: 50 }),
  enabled: canView,
});

watch(
  () => configQuery.data.value,
  (data) => {
    if (!data) return;
    if (data.configs.consult) {
      consultForm.value = configToFormState(data.configs.consult);
    }
    if (data.configs.portfolio_autofill) {
      autofillForm.value = configToFormState(data.configs.portfolio_autofill);
    }
    if (data.configs.blog_autofill) {
      blogAutofillForm.value = configToFormState(data.configs.blog_autofill);
    }
    if (data.configs.blog_cover) {
      blogCoverForm.value = configToFormState(data.configs.blog_cover);
    }
  },
  { immediate: true },
);

const updateMut = useMutation({
  mutationFn: erpApi.ai.updateConfig,
  onSuccess: async (res) => {
    await queryClient.invalidateQueries({ queryKey: ['ai', 'config'] });
    const nextState = configToFormState(res.config);
    if (res.config.feature_key === 'consult') consultForm.value = nextState;
    else if (res.config.feature_key === 'portfolio_autofill') autofillForm.value = nextState;
    else if (res.config.feature_key === 'blog_autofill') blogAutofillForm.value = nextState;
    else if (res.config.feature_key === 'blog_cover') blogCoverForm.value = nextState;

    saveNotice.value = {
      kind: 'success',
      text: FEATURE_LABELS[res.config.feature_key]?.saveMsg ?? 'Konfigurasi AI berhasil disimpan.',
    };
  },
  onError: (err) => {
    saveNotice.value = { kind: 'error', text: (err as Error).message };
  },
});

const testMut = useMutation({
  mutationFn: erpApi.ai.test,
  onSuccess: async (res, vars) => {
    await queryClient.invalidateQueries({ queryKey: ['ai', 'logs'] });
    testResult.value = {
      feature: vars.feature_key,
      ok: res.ok,
      latency_ms: res.latency_ms,
      provider: res.provider,
      model: res.model,
      reply: res.reply,
      parsed_preview: res.parsed_preview,
      total_tokens: res.usage?.total_tokens ?? null,
      error: res.error,
    };
  },
  onError: async (err, vars) => {
    await queryClient.invalidateQueries({ queryKey: ['ai', 'logs'] });
    testResult.value = {
      feature: vars.feature_key,
      ok: false,
      latency_ms: 0,
      provider: '',
      model: '',
      error: (err as Error).message,
    };
  },
});

const presets = computed(
  () => configQuery.data.value?.presets ?? ({} as Record<AiProvider, AiProviderPresetView>),
);
const consultSaved = computed(() => configQuery.data.value?.configs.consult ?? null);
const autofillSaved = computed(() => configQuery.data.value?.configs.portfolio_autofill ?? null);

const currentFeatureKey = computed<AiFeatureKey>(() =>
  activeTab.value === 'logs' ? 'consult' : activeTab.value,
);
const isConsultTab = computed(() => currentFeatureKey.value === 'consult');

const currentForm = computed(() => {
  if (currentFeatureKey.value === 'consult') return consultForm.value;
  if (currentFeatureKey.value === 'portfolio_autofill') return autofillForm.value;
  if (currentFeatureKey.value === 'blog_autofill') return blogAutofillForm.value;
  return blogCoverForm.value;
});

const savedRow = computed(() => configQuery.data.value?.configs[currentFeatureKey.value] ?? null);

const currentPreset = computed<AiProviderPresetView | undefined>(() =>
  currentForm.value ? presets.value[currentForm.value.provider] : undefined,
);
const inheritsConsultKey = computed(
  () => currentFeatureKey.value !== 'consult' && Boolean(currentForm.value?.useSharedKey),
);

const effectiveProvider = computed<AiProvider | null>(() => {
  if (!currentForm.value) return null;
  return inheritsConsultKey.value && consultForm.value
    ? consultForm.value.provider
    : currentForm.value.provider;
});

const suggestedModels = computed(() =>
  effectiveProvider.value ? presets.value[effectiveProvider.value]?.suggestedModels ?? [] : [],
);

const effectiveProviderLabel = computed(() =>
  effectiveProvider.value
    ? presets.value[effectiveProvider.value]?.label ?? effectiveProvider.value
    : '',
);

const showConsultPrefixHint = computed(() => {
  if (!inheritsConsultKey.value || !consultForm.value || !currentForm.value) return false;
  return (
    consultForm.value.model.includes('/') &&
    currentForm.value.model.trim().length > 0 &&
    !currentForm.value.model.includes('/')
  );
});

const configErrorMessage = computed(() =>
  configQuery.error.value instanceof Error
    ? configQuery.error.value.message
    : 'Gagal memuat konfigurasi AI Management.',
);

const logsErrorMessage = computed(() =>
  logsQuery.error.value instanceof Error
    ? logsQuery.error.value.message
    : 'Gagal memuat riwayat pemakaian AI.',
);

const activeTestPrompt = computed({
  get: () => testPrompts.value[currentFeatureKey.value],
  set: (value: string) => {
    testPrompts.value[currentFeatureKey.value] = value;
  },
});

const logColumns: Array<ColumnDef<AiUsageLogRow, any>> = [
  {
    accessorKey: 'status',
    header: 'Status',
    cell: ({ row }) => {
      const meta = LOG_STATUS_META[row.original.status] ?? {
        label: row.original.status,
        tone: 'neutral' as BadgeTone,
      };
      return h('div', { class: 'space-y-1' }, [
        h(StatusBadge, { tone: meta.tone, label: meta.label }),
        row.original.error_message
          ? h(
              'p',
              {
                class:
                  'max-w-[220px] truncate text-[11px] text-[#991B1B] dark:text-[#FCA5A5]',
                title: row.original.error_message,
              },
              row.original.error_message,
            )
          : null,
      ]);
    },
  },
  {
    accessorKey: 'feature_key',
    header: 'Fitur',
    cell: ({ row }) =>
      h(
        'span',
        { class: 'font-medium text-text-primary' },
        FEATURE_LABELS[row.original.feature_key]?.logLabel ?? row.original.feature_key,
      ),
  },
  {
    accessorKey: 'provider',
    header: 'Provider / Model',
    cell: ({ row }) =>
      h(
        'span',
        { class: 'font-mono text-[11px] text-text-secondary' },
        `${row.original.provider} / ${row.original.model}`,
      ),
  },
  {
    accessorKey: 'latency_ms',
    header: 'Latensi & Token',
    cell: ({ row }) =>
      h(
        'span',
        { class: 'font-mono text-[11px] text-text-primary tabular-nums' },
        `${row.original.latency_ms} ms${
          row.original.total_tokens !== null ? ` (${row.original.total_tokens} tok)` : ''
        }`,
      ),
  },
  {
    accessorKey: 'source',
    header: 'Sumber',
    cell: ({ row }) => h('span', { class: 'text-xs text-text-secondary' }, row.original.source),
  },
  {
    accessorKey: 'created_at',
    header: 'Waktu',
    cell: ({ row }) =>
      h(
        'span',
        { class: 'text-xs text-text-secondary tabular-nums' },
        formatDateTimeId(row.original.created_at),
      ),
  },
];

function patchCurrent(patch: Partial<FeatureFormState>): void {
  saveNotice.value = null;
  const fk = currentFeatureKey.value;
  if (fk === 'consult' && consultForm.value) {
    consultForm.value = { ...consultForm.value, ...patch };
  } else if (fk === 'portfolio_autofill' && autofillForm.value) {
    autofillForm.value = { ...autofillForm.value, ...patch };
  } else if (fk === 'blog_autofill' && blogAutofillForm.value) {
    blogAutofillForm.value = { ...blogAutofillForm.value, ...patch };
  } else if (fk === 'blog_cover' && blogCoverForm.value) {
    blogCoverForm.value = { ...blogCoverForm.value, ...patch };
  }
}

async function fetchRouterModelCatalog(): Promise<void> {
  routerModelsError.value = null;
  loadingRouterModels.value = true;
  try {
    routerModels.value = await erpApi.ai.models(currentFeatureKey.value);
  } catch (err) {
    routerModelsError.value = (err as Error).message;
  } finally {
    loadingRouterModels.value = false;
  }
}

function handleProviderChange(nextProvider: AiProvider): void {
  const form = currentForm.value;
  if (!form) return;
  const nextPreset = presets.value[nextProvider];
  const currentPresetDefaults = new Set(
    Object.values(presets.value)
      .map((p) => p.defaultModel)
      .filter(Boolean),
  );
  const shouldSwapModel =
    !form.model.trim() || currentPresetDefaults.has(form.model.trim());

  patchCurrent({
    provider: nextProvider,
    model:
      nextProvider === 'custom'
        ? form.model
        : shouldSwapModel
          ? nextPreset?.defaultModel ?? form.model
          : form.model,
  });
}

function handleSaveConfig(): void {
  const form = currentForm.value;
  if (!canUpdate.value || !form) return;
  saveNotice.value = null;

  const temp = Number.parseFloat(form.temperature);
  const maxTok = Number.parseInt(form.maxTokens, 10);

  updateMut.mutate({
    feature_key: currentFeatureKey.value,
    is_enabled: form.isEnabled,
    provider: form.provider,
    custom_endpoint: form.provider === 'custom' ? form.customEndpoint.trim() : null,
    model: form.model.trim(),
    api_key:
      form.clearApiKey || !form.apiKeyInput.trim() ? undefined : form.apiKeyInput.trim(),
    clear_api_key: form.clearApiKey,
    use_shared_key: currentFeatureKey.value !== 'consult' ? form.useSharedKey : false,
    system_prompt: form.systemPrompt.trim(),
    temperature: Number.isFinite(temp) ? Math.min(Math.max(temp, 0), 2) : 0.7,
    max_tokens: Number.isFinite(maxTok) ? Math.min(Math.max(maxTok, 64), 8192) : 512,
    ...(currentFeatureKey.value === 'consult'
      ? {
          assistant_name: form.assistantName.trim() || 'eBot',
          greeting_message: form.greetingMessage.trim(),
          handoff_phrases: splitLines(form.handoffPhrasesText),
          fallback_messages: splitLines(form.fallbackMessagesText),
        }
      : {}),
    extra_instructions: form.extraInstructions.trim(),
  });
}

function handleTabKeyDown(e: KeyboardEvent, idx: number): void {
  const order: ActiveTab[] = [
    'consult',
    'portfolio_autofill',
    'blog_autofill',
    'blog_cover',
    'logs',
  ];
  if (e.key === 'ArrowRight') {
    e.preventDefault();
    activeTab.value = order[(idx + 1) % order.length];
    saveNotice.value = null;
  } else if (e.key === 'ArrowLeft') {
    e.preventDefault();
    activeTab.value = order[(idx - 1 + order.length) % order.length];
    saveNotice.value = null;
  }
}

function runTest(): void {
  if (!canUpdate.value || testMut.isPending.value) return;
  testMut.mutate({
    feature_key: currentFeatureKey.value,
    prompt: activeTestPrompt.value.trim(),
  });
}
</script>

<template>
  <EmptyState
    v-if="!canView"
    title="Akses AI Management Dibatasi"
    description="Akun Anda belum memiliki izin ai:view untuk mengelola provider, API key, dan prompt AI."
  />

  <ModulePageSkeleton
    v-else-if="configQuery.isLoading.value || !consultForm || !autofillForm"
    variant="ai"
    label="Memuat konfigurasi AI Management..."
  />

  <ErrorState
    v-else-if="configQuery.isError.value || !configQuery.data.value"
    :message="configErrorMessage"
    @retry="() => void configQuery.refetch()"
  />

  <div v-else class="space-y-6">
    <!-- Masthead -->
    <div class="flex flex-wrap items-start justify-between gap-4">
      <div class="space-y-1">
        <h2 class="font-display text-lg font-bold text-text-primary">
          AI Management &amp; Kontrol Asisten
        </h2>
        <p class="text-xs text-text-secondary">
          Pusat pengaturan provider, API key terenkripsi, model, serta prompt untuk widget AI
          Konsultasi
          <span class="font-mono font-semibold text-text-primary">ekalliptus.com</span>
          dan Auto-Fill form Portofolio.
        </p>
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <StatusBadge
          :tone="consultSaved?.is_enabled && consultSaved?.has_api_key ? 'success' : 'warning'"
          :label="
            consultSaved?.is_enabled
              ? consultSaved?.has_api_key
                ? `Konsultasi Web: Aktif (${consultSaved.provider})`
                : 'Konsultasi Web: Key Belum Diisi'
              : 'Konsultasi Web: Nonaktif (WhatsApp Saja)'
          "
        />
        <StatusBadge
          :tone="
            autofillSaved?.is_enabled &&
            (autofillSaved?.has_api_key ||
              (autofillSaved?.use_shared_key && consultSaved?.has_api_key))
              ? 'success'
              : 'neutral'
          "
          :label="
            autofillSaved?.is_enabled
              ? 'Auto-Fill Portofolio: Aktif'
              : 'Auto-Fill Portofolio: Nonaktif'
          "
        />
      </div>
    </div>

    <!-- Tabs -->
    <div
      role="tablist"
      aria-label="Bagian AI Management"
      class="flex flex-wrap gap-2 border-b border-border pb-3"
    >
      <button
        v-for="(tab, idx) in TABS"
        :id="`${baseId}-tab-${tab.id}`"
        :key="tab.id"
        role="tab"
        type="button"
        :aria-selected="activeTab === tab.id"
        :class="[
          'inline-flex min-h-[44px] cursor-pointer items-center gap-2 rounded-md border px-4 py-2 text-xs font-semibold transition-colors focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
          activeTab === tab.id
            ? 'border-accent bg-accent-soft text-[#115E59] dark:text-[#34D399]'
            : 'border-border bg-surface text-text-secondary hover:bg-surface-subtle hover:text-text-primary',
        ]"
        @click="
          activeTab = tab.id;
          saveNotice = null;
        "
        @keydown="handleTabKeyDown($event, idx)"
      >
        <component :is="tab.icon" class="h-4 w-4 shrink-0" aria-hidden="true" />
        <span>{{ tab.label }}</span>
      </button>
    </div>

    <div
      v-if="saveNotice"
      role="status"
      :class="[
        'flex items-center justify-between gap-3 rounded-lg border px-4 py-3 text-xs font-medium',
        saveNotice.kind === 'success'
          ? 'border-[#86EFAC] bg-[#F0FDF4] text-[#166534] dark:border-[#166534] dark:bg-[#052E16] dark:text-[#86EFAC]'
          : 'border-[#FCA5A5] bg-danger-soft text-[#991B1B] dark:border-[#991B1B] dark:text-[#FCA5A5]',
      ]"
    >
      <span class="flex items-center gap-2">
        <Check v-if="saveNotice.kind === 'success'" class="h-4 w-4 shrink-0" aria-hidden="true" />
        <AlertCircle v-else class="h-4 w-4 shrink-0" aria-hidden="true" />
        <span>{{ saveNotice.text }}</span>
      </span>
      <button
        type="button"
        class="min-h-[36px] cursor-pointer rounded px-2 font-semibold underline"
        @click="saveNotice = null"
      >
        Tutup
      </button>
    </div>

    <div v-if="activeTab !== 'logs' && currentForm" class="grid grid-cols-1 gap-6 xl:grid-cols-12">
      <!-- Config Form -->
      <form
        class="space-y-5 rounded-xl border border-border bg-surface p-5 xl:col-span-7"
        @submit.prevent="handleSaveConfig"
      >
        <div class="flex flex-wrap items-start justify-between gap-3 border-b border-border pb-4">
          <div class="space-y-1">
            <h3 class="font-display text-sm font-bold text-text-primary">
              {{ FEATURE_LABELS[currentFeatureKey].tabTitle }}
            </h3>
            <p class="text-xs text-text-secondary">
              {{ FEATURE_LABELS[currentFeatureKey].tabDesc }}
            </p>
          </div>

          <label class="inline-flex min-h-[44px] cursor-pointer items-center gap-2.5 rounded-md border border-border-strong bg-canvas px-3 py-2 text-xs font-semibold text-text-primary">
            <input
              type="checkbox"
              :checked="currentForm.isEnabled"
              :disabled="!canUpdate"
              class="h-4 w-4 cursor-pointer accent-accent disabled:cursor-not-allowed"
              @change="patchCurrent({ isEnabled: ($event.target as HTMLInputElement).checked })"
            />
            <span>{{ currentForm.isEnabled ? 'Fitur Aktif' : 'Fitur Nonaktif' }}</span>
          </label>
        </div>

        <div
          v-if="isConsultTab && !currentForm.isEnabled"
          class="rounded-lg border border-border bg-surface-subtle p-3 text-xs text-text-secondary"
        >
          Saat dimatikan, dialog konsultasi di
          <span class="font-mono">ekalliptus.com</span>
          otomatis hanya menampilkan tab Form WhatsApp tanpa memanggil API AI.
        </div>

        <div v-if="!isConsultTab" class="space-y-2.5">
          <label class="flex min-h-[44px] cursor-pointer items-center gap-2.5 rounded-lg border border-border bg-surface-subtle/60 px-3.5 py-2.5 text-xs font-medium text-text-primary">
            <input
              type="checkbox"
              :checked="currentForm.useSharedKey"
              :disabled="!canUpdate"
              class="h-4 w-4 cursor-pointer accent-accent disabled:cursor-not-allowed"
              @change="patchCurrent({ useSharedKey: ($event.target as HTMLInputElement).checked })"
            />
            <span>
              Gunakan Provider, Endpoint &amp; API Key yang sama dengan AI Konsultasi{{
                consultSaved?.has_api_key
                  ? ` (${presets[consultSaved.provider]?.label ?? consultSaved.provider}: ${consultSaved.api_key_masked})`
                  : ' (API key Konsultasi belum diisi)'
              }}
            </span>
          </label>

          <div
            v-if="inheritsConsultKey && consultSaved"
            class="rounded-lg border border-border bg-canvas px-3.5 py-2.5 text-[11px] text-text-secondary"
          >
            <p>
              Provider aktif:
              <span class="font-semibold text-text-primary">
                {{ presets[consultSaved.provider]?.label ?? consultSaved.provider }}
              </span>
              <template v-if="consultSaved.custom_endpoint">
                {{ ' ' }}| Endpoint:
                <span class="font-mono text-text-primary">{{ consultSaved.custom_endpoint }}</span>
              </template>
              | Model Konsultasi:
              <span class="font-mono text-text-primary">{{ consultSaved.model }}</span>
            </p>
          </div>
        </div>

        <div
          v-if="!inheritsConsultKey"
          class="space-y-4 rounded-lg border border-border bg-canvas/50 p-4"
        >
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <label
                :for="`${baseId}-provider`"
                class="block text-xs font-semibold text-text-primary"
              >
                Provider AI
              </label>
              <select
                :id="`${baseId}-provider`"
                :value="currentForm.provider"
                :disabled="!canUpdate"
                class="h-11 w-full cursor-pointer rounded-md border border-border bg-surface px-3 text-xs text-text-primary focus:border-accent focus:outline-none disabled:cursor-not-allowed"
                @change="handleProviderChange(($event.target as HTMLSelectElement).value as AiProvider)"
              >
                <option v-for="p in AI_PROVIDERS" :key="p" :value="p">
                  {{ presets[p]?.label ?? p }}
                </option>
              </select>
            </div>

            <div class="space-y-1.5">
              <label
                :for="`${baseId}-apikey`"
                class="block text-xs font-semibold text-text-primary"
              >
                API Key {{ savedRow?.has_api_key ? '(Tersimpan Terenkripsi)' : '(Belum Diisi)' }}
              </label>
              <div class="flex items-center gap-2">
                <div class="relative flex-1">
                  <KeyRound
                    class="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-text-secondary"
                    aria-hidden="true"
                  />
                  <input
                    :id="`${baseId}-apikey`"
                    :type="showKey ? 'text' : 'password'"
                    autocomplete="off"
                    :disabled="!canUpdate || currentForm.clearApiKey"
                    :value="currentForm.apiKeyInput"
                    :placeholder="
                      currentForm.clearApiKey
                        ? 'Akan dihapus saat disimpan'
                        : savedRow?.api_key_masked
                          ? `Tersimpan (${savedRow.api_key_masked})`
                          : 'Tempel API key provider...'
                    "
                    class="h-11 w-full rounded-md border border-border bg-surface pr-10 pl-9 font-mono text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none disabled:opacity-60"
                    @input="
                      patchCurrent({
                        apiKeyInput: ($event.target as HTMLInputElement).value,
                        clearApiKey: false,
                      })
                    "
                  />
                  <button
                    type="button"
                    :aria-label="showKey ? 'Sembunyikan API key' : 'Tampilkan API key'"
                    class="absolute top-1/2 right-1 inline-flex h-9 w-9 -translate-y-1/2 cursor-pointer items-center justify-center rounded text-text-secondary hover:text-text-primary"
                    @click="showKey = !showKey"
                  >
                    <EyeOff v-if="showKey" class="h-4 w-4" aria-hidden="true" />
                    <Eye v-else class="h-4 w-4" aria-hidden="true" />
                  </button>
                </div>

                <button
                  v-if="savedRow?.has_api_key && canUpdate"
                  type="button"
                  aria-label="Hapus API key tersimpan"
                  :class="[
                    'inline-flex min-h-[44px] min-w-[44px] cursor-pointer items-center justify-center rounded-md border px-2.5 text-xs font-semibold',
                    currentForm.clearApiKey
                      ? 'border-[#FCA5A5] bg-danger-soft text-[#991B1B] dark:text-[#FCA5A5]'
                      : 'border-border bg-surface text-text-secondary hover:text-[#991B1B]',
                  ]"
                  @click="
                    patchCurrent({
                      clearApiKey: !currentForm.clearApiKey,
                      apiKeyInput: '',
                    })
                  "
                >
                  <Trash2 class="h-4 w-4" aria-hidden="true" />
                </button>
              </div>
            </div>
          </div>

          <div v-if="currentForm.provider === 'custom'" class="space-y-1.5">
            <label
              :for="`${baseId}-endpoint`"
              class="block text-xs font-semibold text-text-primary"
            >
              Endpoint Chat Completions (HTTPS)
            </label>
            <input
              :id="`${baseId}-endpoint`"
              type="url"
              required
              :disabled="!canUpdate"
              :value="currentForm.customEndpoint"
              placeholder="https://router.ekalliptus.com/v1 atau .../v1/chat/completions"
              class="h-11 w-full rounded-md border border-border bg-surface px-3 font-mono text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none"
              @input="patchCurrent({ customEndpoint: ($event.target as HTMLInputElement).value })"
            />
            <p class="text-[11px] text-text-secondary">
              Base URL OpenAI-compatible seperti
              <span class="font-mono">/v1</span> otomatis diarahkan ke
              <span class="font-mono">/chat/completions</span>.
            </p>
          </div>
          <p v-else class="text-[11px] text-text-secondary">
            Endpoint: <span class="font-mono">{{ currentPreset?.endpoint }}</span>
          </p>
        </div>

        <!-- Model + Hyperparams -->
        <div class="space-y-3">
          <div class="grid grid-cols-1 gap-3 sm:grid-cols-3">
            <div class="space-y-1.5 sm:col-span-1">
              <label
                :for="`${baseId}-model`"
                class="block text-xs font-semibold text-text-primary"
              >
                Model ID {{ inheritsConsultKey ? '(Opsional, ikuti Konsultasi)' : '*' }}
              </label>
              <input
                :id="`${baseId}-model`"
                type="text"
                :required="!inheritsConsultKey"
                :disabled="!canUpdate"
                :value="currentForm.model"
                :placeholder="
                  inheritsConsultKey && consultForm?.model
                    ? `Default: ${consultForm.model}`
                    : 'glm-4.5-air'
                "
                class="h-11 w-full rounded-md border border-border bg-canvas px-3 font-mono text-xs text-text-primary focus:border-accent focus:outline-none"
                @input="patchCurrent({ model: ($event.target as HTMLInputElement).value })"
              />
              <div
                v-if="showConsultPrefixHint && consultForm"
                class="space-y-1 text-[11px] text-[#B45309] dark:text-[#FBBF24]"
              >
                <p>
                  Router konsultasi memakai prefix provider (contoh:
                  <span class="font-mono">{{ consultForm.model }}</span
                  >). Tanpa prefix, router dapat menolak model atau gunakan tombol di bawah.
                </p>
                <button
                  v-if="canUpdate"
                  type="button"
                  class="cursor-pointer font-semibold underline hover:text-accent"
                  @click="patchCurrent({ model: consultForm.model })"
                >
                  Pakai Model Konsultasi ({{ consultForm.model }})
                </button>
              </div>
            </div>

            <div class="space-y-1.5">
              <label
                :for="`${baseId}-temp`"
                class="block text-xs font-semibold text-text-primary"
              >
                Temperature (0 - 2)
              </label>
              <input
                :id="`${baseId}-temp`"
                type="number"
                step="0.1"
                :min="0"
                :max="2"
                :disabled="!canUpdate"
                :value="currentForm.temperature"
                class="h-11 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary tabular-nums focus:border-accent focus:outline-none"
                @input="patchCurrent({ temperature: ($event.target as HTMLInputElement).value })"
              />
            </div>

            <div class="space-y-1.5">
              <label
                :for="`${baseId}-tokens`"
                class="block text-xs font-semibold text-text-primary"
              >
                Max Tokens (64 - 8192)
              </label>
              <input
                :id="`${baseId}-tokens`"
                type="number"
                :min="64"
                :max="8192"
                :disabled="!canUpdate"
                :value="currentForm.maxTokens"
                class="h-11 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary tabular-nums focus:border-accent focus:outline-none"
                @input="patchCurrent({ maxTokens: ($event.target as HTMLInputElement).value })"
              />
            </div>
          </div>

          <!-- Cek Daftar Model dari Router Aktif -->
          <div class="space-y-2 rounded-lg border border-border bg-canvas/60 p-3">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <span class="text-[11px] font-medium text-text-secondary">
                Ambil daftar model langsung dari endpoint aktif (termasuk model gambar router):
              </span>
              <button
                type="button"
                :disabled="loadingRouterModels"
                class="inline-flex min-h-[36px] cursor-pointer items-center gap-1.5 rounded border border-border-strong bg-surface px-2.5 text-[11px] font-semibold text-text-primary hover:bg-surface-subtle disabled:opacity-50"
                @click="fetchRouterModelCatalog"
              >
                <RefreshCw
                  :class="['h-3.5 w-3.5', loadingRouterModels ? 'animate-spin' : '']"
                  aria-hidden="true"
                />
                <span>{{ loadingRouterModels ? 'Memuat...' : 'Cek Model Router' }}</span>
              </button>
            </div>
            <p v-if="routerModelsError" class="text-[11px] text-[#991B1B] dark:text-[#FCA5A5]">
              {{ routerModelsError }}
            </p>
            <div v-if="routerModels" class="space-y-1.5">
              <p v-if="routerModels.image_models.length === 0" class="text-[11px] text-text-secondary">
                Tidak ada model gambar khusus di router; AI Cover otomatis memakai Studio Cover berbasis model teks aktif.
              </p>
              <div class="flex flex-wrap gap-1.5">
                <button
                  v-for="m in routerModels.models.slice(0, 24)"
                  :key="m.id"
                  type="button"
                  :disabled="!canUpdate"
                  :class="[
                    'min-h-[30px] cursor-pointer rounded border px-2 py-0.5 font-mono text-[11px] transition-colors',
                    currentForm.model.trim() === m.id
                      ? 'border-accent bg-accent-soft font-semibold text-[#115E59] dark:text-[#34D399]'
                      : m.is_image_capable
                        ? 'border-[#F59E0B]/50 bg-[#FEF3C7]/40 text-text-primary dark:bg-[#78350F]/30'
                        : 'border-border bg-surface text-text-secondary hover:text-text-primary',
                  ]"
                  @click="patchCurrent({ model: m.id })"
                >
                  {{ m.is_image_capable ? '[IMG] ' : '' }}{{ m.id }}
                </button>
              </div>
            </div>
          </div>

          <div v-if="suggestedModels.length > 0" class="flex flex-wrap items-center gap-1.5">
            <span class="text-[11px] font-medium text-text-secondary">
              Rekomendasi model ({{ effectiveProviderLabel }}):
            </span>
            <button
              v-for="modelName in suggestedModels"
              :key="modelName"
              type="button"
              :disabled="!canUpdate"
              :class="[
                'min-h-[32px] cursor-pointer rounded border px-2 py-0.5 font-mono text-[11px] transition-colors',
                currentForm.model.trim() === modelName
                  ? 'border-accent bg-accent-soft font-semibold text-[#115E59] dark:text-[#34D399]'
                  : 'border-border bg-surface-subtle text-text-secondary hover:text-text-primary',
              ]"
              @click="patchCurrent({ model: modelName })"
            >
              {{ modelName }}
            </button>
          </div>
        </div>

        <div v-if="isConsultTab" class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div class="space-y-1.5">
            <label
              :for="`${baseId}-assistant-name`"
              class="block text-xs font-semibold text-text-primary"
            >
              Nama Asisten di Widget Web
            </label>
            <input
              :id="`${baseId}-assistant-name`"
              type="text"
              :maxlength="60"
              :disabled="!canUpdate"
              :value="currentForm.assistantName"
              placeholder="eBot"
              class="h-11 w-full rounded-md border border-border bg-canvas px-3 text-xs text-text-primary focus:border-accent focus:outline-none"
              @input="patchCurrent({ assistantName: ($event.target as HTMLInputElement).value })"
            />
          </div>

          <div class="space-y-1.5 sm:col-span-2">
            <label
              :for="`${baseId}-greeting`"
              class="block text-xs font-semibold text-text-primary"
            >
              Sapaan Awal Widget AI (`ekalliptus.com`)
            </label>
            <textarea
              :id="`${baseId}-greeting`"
              rows="2"
              :maxlength="1000"
              :disabled="!canUpdate"
              :value="currentForm.greetingMessage"
              class="w-full rounded-md border border-border bg-canvas px-3 py-2 text-xs text-text-primary focus:border-accent focus:outline-none"
              @input="patchCurrent({ greetingMessage: ($event.target as HTMLTextAreaElement).value })"
            />
          </div>
        </div>

        <div class="space-y-1.5">
          <label
            :for="`${baseId}-sysprompt`"
            class="block text-xs font-semibold text-text-primary"
          >
            System Prompt
          </label>
          <textarea
            :id="`${baseId}-sysprompt`"
            rows="4"
            :maxlength="8000"
            :disabled="!canUpdate"
            :value="currentForm.systemPrompt"
            class="w-full rounded-md border border-border bg-canvas px-3 py-2 text-xs leading-relaxed text-text-primary focus:border-accent focus:outline-none"
            @input="patchCurrent({ systemPrompt: ($event.target as HTMLTextAreaElement).value })"
          />
        </div>

        <div v-if="isConsultTab" class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div class="space-y-1.5">
            <label
              :for="`${baseId}-handoff`"
              class="block text-xs font-semibold text-text-primary"
            >
              Frasa Handoff ke WhatsApp Admin (1 per baris)
            </label>
            <textarea
              :id="`${baseId}-handoff`"
              rows="4"
              :disabled="!canUpdate"
              :value="currentForm.handoffPhrasesText"
              class="w-full rounded-md border border-border bg-canvas px-3 py-2 font-mono text-xs text-text-primary focus:border-accent focus:outline-none"
              @input="
                patchCurrent({ handoffPhrasesText: ($event.target as HTMLTextAreaElement).value })
              "
            />
          </div>

          <div class="space-y-1.5">
            <label
              :for="`${baseId}-fallbacks`"
              class="block text-xs font-semibold text-text-primary"
            >
              Pesan Fallback Saat AI Gangguan (1 per baris)
            </label>
            <textarea
              :id="`${baseId}-fallbacks`"
              rows="4"
              :disabled="!canUpdate"
              :value="currentForm.fallbackMessagesText"
              class="w-full rounded-md border border-border bg-canvas px-3 py-2 text-xs text-text-primary focus:border-accent focus:outline-none"
              @input="
                patchCurrent({
                  fallbackMessagesText: ($event.target as HTMLTextAreaElement).value,
                })
              "
            />
          </div>
        </div>

        <div v-else class="space-y-1.5">
          <label
            :for="`${baseId}-extrainstr`"
            class="block text-xs font-semibold text-text-primary"
          >
            Instruksi Tambahan Gaya Penulisan (Opsional)
          </label>
          <textarea
            :id="`${baseId}-extrainstr`"
            rows="2"
            :maxlength="2000"
            :disabled="!canUpdate"
            :value="currentForm.extraInstructions"
            placeholder="Contoh: Utamakan paket siap deploy 3-5 hari kerja untuk UMKM retail."
            class="w-full rounded-md border border-border bg-canvas px-3 py-2 text-xs text-text-primary focus:border-accent focus:outline-none"
            @input="
              patchCurrent({ extraInstructions: ($event.target as HTMLTextAreaElement).value })
            "
          />
        </div>

        <div class="flex flex-wrap items-center justify-between gap-3 border-t border-border pt-4">
          <p class="text-[11px] text-text-secondary">
            Pembaruan terakhir: {{ savedRow ? formatDateTimeId(savedRow.updated_at) : '-' }}
          </p>

          <button
            v-if="canUpdate"
            type="submit"
            :disabled="updateMut.isPending.value"
            class="inline-flex min-h-[44px] cursor-pointer items-center gap-2 rounded-md bg-accent px-5 text-xs font-semibold text-on-accent hover:bg-accent-hover disabled:cursor-not-allowed disabled:opacity-50"
          >
            <Check class="h-4 w-4" aria-hidden="true" />
            <span>{{ updateMut.isPending.value ? 'Menyimpan...' : 'Simpan Pengaturan' }}</span>
          </button>
        </div>
      </form>

      <!-- Test Sandbox -->
      <div class="space-y-4 rounded-xl border border-border bg-surface p-5 xl:col-span-5">
        <div class="space-y-1 border-b border-border pb-3">
          <h3 class="flex items-center gap-2 font-display text-sm font-bold text-text-primary">
            <Cpu class="h-4 w-4 text-accent" aria-hidden="true" />
            <span>{{ FEATURE_LABELS[currentFeatureKey].testTitle }}</span>
          </h3>
          <p class="text-xs text-text-secondary">
            Simpan perubahan di sebelah kiri terlebih dahulu sebelum menguji agar backend memakai
            konfigurasi terbaru.
          </p>
        </div>

        <div class="space-y-1.5">
          <label
            :for="`${baseId}-test-prompt`"
            class="block text-xs font-semibold text-text-primary"
          >
            {{ FEATURE_LABELS[currentFeatureKey].testLabel }}
          </label>
          <textarea
            :id="`${baseId}-test-prompt`"
            v-model="activeTestPrompt"
            rows="4"
            class="w-full rounded-md border border-border bg-canvas px-3 py-2 text-xs text-text-primary focus:border-accent focus:outline-none"
          />
        </div>

        <button
          type="button"
          :disabled="!canUpdate || testMut.isPending.value"
          class="inline-flex min-h-[44px] w-full cursor-pointer items-center justify-center gap-2 rounded-md border border-border-strong bg-surface-subtle px-4 text-xs font-semibold text-text-primary hover:bg-canvas disabled:cursor-not-allowed disabled:opacity-50"
          @click="runTest"
        >
          <Play class="h-4 w-4 text-accent" aria-hidden="true" />
          <span>{{ testMut.isPending.value ? 'Menghubungi Provider...' : 'Jalankan Uji Coba' }}</span>
        </button>

        <div
          v-if="testResult && testResult.feature === currentFeatureKey"
          class="space-y-3 rounded-lg border border-border bg-canvas p-4"
        >
          <div class="flex flex-wrap items-center justify-between gap-2">
            <StatusBadge
              :tone="testResult.ok ? 'success' : 'danger'"
              :label="testResult.ok ? 'Koneksi Berhasil' : 'Gagal'"
            />
            <span class="font-mono text-[11px] text-text-secondary tabular-nums">
              {{ testResult.latency_ms }} ms{{
                testResult.total_tokens !== null && testResult.total_tokens !== undefined
                  ? ` | ${testResult.total_tokens} token`
                  : ''
              }}
            </span>
          </div>

          <p
            v-if="testResult.error"
            class="text-xs leading-relaxed text-[#991B1B] dark:text-[#FCA5A5]"
          >
            {{ testResult.error }}
          </p>

          <div v-if="testResult.parsed_preview" class="space-y-1.5 text-xs">
            <template v-if="'title' in testResult.parsed_preview">
              <p class="font-semibold text-text-primary">
                {{ testResult.parsed_preview.title }}
              </p>
              <p class="text-text-secondary">
                {{
                  'tagline' in testResult.parsed_preview
                    ? testResult.parsed_preview.tagline
                    : testResult.parsed_preview.description
                }}
              </p>
              <p class="font-mono text-[11px] text-text-secondary tabular-nums">
                Kategori: {{ testResult.parsed_preview.category }}
              </p>
            </template>
            <template v-else>
              <p class="font-semibold text-text-primary">
                {{ testResult.parsed_preview.headline }}
              </p>
              <p class="text-text-secondary">{{ testResult.parsed_preview.subtitle }}</p>
              <p class="font-mono text-[11px] text-text-secondary">
                Motif: {{ testResult.parsed_preview.motif }} | Palette:
                {{ testResult.parsed_preview.palette }}
              </p>
            </template>
          </div>
          <p
            v-else-if="testResult.reply"
            class="whitespace-pre-wrap text-xs leading-relaxed text-text-primary"
          >
            {{ testResult.reply }}
          </p>
        </div>
      </div>
    </div>

    <!-- Tab 3: Logs & Health -->
    <div v-else class="space-y-5">
      <div class="grid grid-cols-2 gap-3 sm:grid-cols-5">
        <div class="rounded-lg border border-border bg-surface p-4">
          <p class="text-[11px] font-medium text-text-secondary">Total Request (7h)</p>
          <p class="mt-1 font-display text-2xl font-bold text-text-primary tabular-nums">
            {{ logsQuery.data.value?.summary_7d.total ?? 0 }}
          </p>
        </div>
        <div class="rounded-lg border border-border bg-surface p-4">
          <p class="text-[11px] font-medium text-text-secondary">Sukses / Handoff</p>
          <p class="mt-1 font-display text-2xl font-bold text-[#15803D] tabular-nums dark:text-[#22C55E]">
            {{ logsQuery.data.value?.summary_7d.success ?? 0 }}
          </p>
        </div>
        <div class="rounded-lg border border-border bg-surface p-4">
          <p class="text-[11px] font-medium text-text-secondary">Gagal / Fallback</p>
          <p class="mt-1 font-display text-2xl font-bold text-[#991B1B] tabular-nums dark:text-[#FCA5A5]">
            {{ logsQuery.data.value?.summary_7d.failed ?? 0 }}
          </p>
        </div>
        <div class="rounded-lg border border-border bg-surface p-4">
          <p class="text-[11px] font-medium text-text-secondary">Rata-rata Latensi</p>
          <p class="mt-1 font-display text-2xl font-bold text-text-primary tabular-nums">
            {{ logsQuery.data.value?.summary_7d.avg_latency_ms ?? 0 }} ms
          </p>
        </div>
        <div class="rounded-lg border border-border bg-surface p-4">
          <p class="text-[11px] font-medium text-text-secondary">Total Token (7h)</p>
          <p class="mt-1 font-display text-2xl font-bold text-text-primary tabular-nums">
            {{ logsQuery.data.value?.summary_7d.total_tokens ?? 0 }}
          </p>
        </div>
      </div>

      <div class="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border bg-surface p-3">
        <div class="flex flex-wrap items-center gap-2">
          <button
            v-for="f in LOG_FEATURE_FILTERS"
            :key="f.id"
            type="button"
            :class="[
              'min-h-[40px] cursor-pointer rounded-md border px-3 text-xs font-semibold',
              logFilter === f.id
                ? 'border-accent bg-accent-soft text-[#115E59] dark:text-[#34D399]'
                : 'border-border bg-canvas text-text-secondary hover:text-text-primary',
            ]"
            @click="logFilter = f.id"
          >
            {{ f.label }}
          </button>
        </div>

        <button
          type="button"
          class="inline-flex min-h-[40px] cursor-pointer items-center gap-2 rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle"
          @click="() => void logsQuery.refetch()"
        >
          <RefreshCw class="h-3.5 w-3.5" aria-hidden="true" />
          <span>Muat Ulang</span>
        </button>
      </div>

      <ModulePageSkeleton
        v-if="logsQuery.isLoading.value"
        variant="ai"
        label="Memuat riwayat pemakaian AI..."
      />

      <ErrorState
        v-else-if="logsQuery.isError.value"
        :message="logsErrorMessage"
        @retry="() => void logsQuery.refetch()"
      />

      <DataTable
        v-else
        :data="logsQuery.data.value?.logs ?? []"
        :columns="logColumns"
        search-placeholder="Cari provider, model, status, atau sumber..."
        :search-keys="['provider', 'model', 'status', 'source', 'error_message']"
        filter-label="Fitur"
        :filter-value="logFilter"
        :filter-options="[
          { label: 'Semua Fitur', value: 'all' },
          { label: 'AI Konsultasi', value: 'consult' },
          { label: 'Auto-Fill Portofolio', value: 'portfolio_autofill' },
          { label: 'Auto-Fill Blog', value: 'blog_autofill' },
          { label: 'AI Cover Blog', value: 'blog_cover' },
        ]"
        @filter-change="(v) => (logFilter = v as 'all' | AiFeatureKey)"
      >
        <template #empty>
          <EmptyState
            title="Belum Ada Riwayat Pemakaian AI"
            description="Jalankan Uji Coba di tab AI Konsultasi / Auto-Fill Portofolio atau gunakan fitur Auto-Generate di form Portofolio untuk mulai merekam metrik nyata."
          />
        </template>
      </DataTable>
    </div>
  </div>
</template>
