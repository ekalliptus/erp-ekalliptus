import { SYSTEM_RESET_CONFIRM_PHRASE } from '@ekalliptus/contracts';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { AlertTriangle, CheckCircle2, Loader2, RotateCcw, ShieldAlert, X } from 'lucide-react';
import { useEffect, useId, useRef, useState, type FormEvent } from 'react';
import {
  erpApi,
  type MeResponse,
  type SystemResetResultResponse,
} from '../lib/api.ts';

function sumCounts(counts: Record<string, number> | undefined, keys: string[]): number {
  if (!counts) return 0;
  return keys.reduce((total, key) => total + (Number(counts[key]) || 0), 0);
}

export function ResetAllDataControl({
  me,
  variant = 'button',
  onCompleted,
}: {
  me: MeResponse;
  variant?: 'card' | 'button';
  onCompleted?: (result: SystemResetResultResponse) => void;
}) {
  if (me.role !== 'owner') {
    return null;
  }

  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [confirmInput, setConfirmInput] = useState('');
  const [errorText, setErrorText] = useState<string | null>(null);
  const titleId = useId();
  const inputId = useId();
  const inputRef = useRef<HTMLInputElement | null>(null);

  const previewQuery = useQuery({
    queryKey: ['rbac', 'system-reset-preview'],
    queryFn: erpApi.rbac.resetDataPreview,
    enabled: open,
    staleTime: 0,
  });

  useEffect(() => {
    if (!open) return;
    setConfirmInput('');
    setErrorText(null);
    const timer = setTimeout(() => inputRef.current?.focus(), 20);
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        setOpen(false);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => {
      clearTimeout(timer);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [open]);

  const resetMut = useMutation({
    mutationFn: (phrase: string) => erpApi.rbac.resetAllData(phrase),
    onSuccess: async (res) => {
      await queryClient.invalidateQueries();
      setOpen(false);
      setConfirmInput('');
      setErrorText(null);
      onCompleted?.(res);
    },
    onError: (err) => {
      setErrorText(err instanceof Error ? err.message : 'Gagal mereset data operasional.');
    },
  });

  const normalizedInput = confirmInput.trim().toUpperCase();
  const canConfirm = normalizedInput === SYSTEM_RESET_CONFIRM_PHRASE && !resetMut.isPending;

  function handleSubmit(e: FormEvent) {
    e.preventDefault();
    if (!canConfirm) return;
    setErrorText(null);
    resetMut.mutate(normalizedInput);
  }

  const preview = previewQuery.data;
  const financePosRows = sumCounts(preview?.counts, [
    'finance_transactions',
    'finance_obligations',
    'pos_sales',
    'pos_sale_items',
  ]);
  const inventoryRows = sumCounts(preview?.counts, [
    'inventory_items',
    'inventory_stocks',
    'stock_movements',
    'suppliers',
    'purchase_orders',
  ]);
  const hrRows = sumCounts(preview?.counts, [
    'attendances',
    'payroll_runs',
    'payroll_items',
  ]);
  const printerRows = sumCounts(preview?.counts, ['print_jobs', 'print_wa_outbox']);
  const logRows = sumCounts(preview?.counts, [
    'ai_usage_logs',
    'notifications',
    'erp_events',
    'audit_logs',
  ]);

  return (
    <>
      {variant === 'card' ? (
        <div
          data-testid="owner-reset-card"
          className="rounded-lg border border-[#FECACA] bg-danger-soft/45 p-4 dark:border-[#7F1D1D] dark:bg-danger-soft/20"
        >
          <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
            <div className="space-y-1">
              <div className="flex items-center gap-2">
                <ShieldAlert
                  className="h-4 w-4 shrink-0 text-[#991B1B] dark:text-[#FCA5A5]"
                  aria-hidden="true"
                />
                <h4 className="font-display text-sm font-bold text-[#991B1B] dark:text-[#FCA5A5]">
                  Zona Bahaya Owner: Reset Data Operasional
                </h4>
              </div>
              <p className="text-xs leading-relaxed text-text-secondary">
                Mengosongkan transaksi keuangan/POS, saldo kas menjadi Rp 0, inventaris, absensi,
                payroll, antrean cetak, serta log aktivitas. Akun karyawan, RBAC, portofolio web,
                rilis APK, konfigurasi AI, dan perangkat printer tetap dipertahankan.
              </p>
            </div>
            <button
              type="button"
              data-testid="open-reset-modal-btn"
              onClick={() => setOpen(true)}
              className="inline-flex h-9 shrink-0 cursor-pointer items-center justify-center gap-1.5 rounded-md border border-[#FECACA] bg-surface px-3.5 text-xs font-semibold text-[#991B1B] hover:bg-danger-soft dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
            >
              <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
              Reset Semua Data
            </button>
          </div>
        </div>
      ) : (
        <button
          type="button"
          data-testid="open-reset-modal-btn"
          onClick={() => setOpen(true)}
          className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-md border border-[#FECACA] bg-danger-soft px-3 text-xs font-semibold text-[#991B1B] hover:opacity-90 dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
        >
          <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
          Reset Semua Data
        </button>
      )}

      {open ? (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
          <div
            className="fixed inset-0 bg-black/55"
            aria-hidden="true"
            onClick={() => !resetMut.isPending && setOpen(false)}
          />
          <div
            role="dialog"
            aria-modal="true"
            aria-labelledby={titleId}
            className="relative z-10 w-full max-w-lg rounded-xl border border-border bg-surface p-5 text-text-primary shadow-xl"
          >
            <div className="flex items-start justify-between gap-3 border-b border-border pb-3">
              <div className="flex items-start gap-2.5">
                <div className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-danger-soft text-[#991B1B] dark:text-[#FCA5A5]">
                  <AlertTriangle className="h-4 w-4" aria-hidden="true" />
                </div>
                <div>
                  <h3 id={titleId} className="font-display text-base font-bold text-text-primary">
                    Reset Semua Data Operasional
                  </h3>
                  <p className="mt-0.5 text-xs text-text-secondary">
                    Khusus role Owner. Tindakan ini menghapus permanen seluruh data transaksi aktif.
                  </p>
                </div>
              </div>
              <button
                type="button"
                disabled={resetMut.isPending}
                onClick={() => setOpen(false)}
                aria-label="Tutup dialog reset"
                className="inline-flex h-8 w-8 shrink-0 cursor-pointer items-center justify-center rounded-md border border-border bg-surface-subtle text-text-primary hover:border-border-strong disabled:opacity-50"
              >
                <X className="h-4 w-4" aria-hidden="true" />
              </button>
            </div>

            <form onSubmit={handleSubmit} className="mt-4 space-y-4">
              {previewQuery.isLoading ? (
                <div className="flex items-center gap-2 rounded-lg border border-border bg-surface-subtle px-3.5 py-3 text-xs text-text-secondary">
                  <Loader2 className="h-4 w-4 animate-spin text-accent" aria-hidden="true" />
                  <span>Menghitung ringkasan data operasional di database...</span>
                </div>
              ) : previewQuery.isError ? (
                <div className="rounded-lg border border-[#FECACA] bg-danger-soft px-3.5 py-2.5 text-xs text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]">
                  Gagal memuat pratinjau data:{' '}
                  {previewQuery.error instanceof Error
                    ? previewQuery.error.message
                    : 'Kesalahan jaringan'}
                </div>
              ) : preview ? (
                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <div className="rounded-lg border border-[#FECACA] bg-danger-soft/50 p-3 text-xs dark:border-[#7F1D1D] dark:bg-danger-soft/20">
                    <p className="font-bold text-[#991B1B] dark:text-[#FCA5A5]">
                      Akan Dihapus / Di-nol-kan ({preview.total_rows} baris)
                    </p>
                    <ul className="mt-2 space-y-1 text-text-secondary">
                      <li className="flex justify-between gap-2">
                        <span>Keuangan &amp; POS</span>
                        <span className="font-mono font-semibold text-text-primary">{financePosRows}</span>
                      </li>
                      <li className="flex justify-between gap-2">
                        <span>Saldo Kas -&gt; Rp 0</span>
                        <span className="font-mono font-semibold text-text-primary">
                          {preview.accounts_to_zero} akun
                        </span>
                      </li>
                      <li className="flex justify-between gap-2">
                        <span>Inventaris &amp; PO</span>
                        <span className="font-mono font-semibold text-text-primary">{inventoryRows}</span>
                      </li>
                      <li className="flex justify-between gap-2">
                        <span>Absensi &amp; Payroll</span>
                        <span className="font-mono font-semibold text-text-primary">{hrRows}</span>
                      </li>
                      <li className="flex justify-between gap-2">
                        <span>Print Jobs &amp; Outbox</span>
                        <span className="font-mono font-semibold text-text-primary">{printerRows}</span>
                      </li>
                      <li className="flex justify-between gap-2">
                        <span>Log AI, Notif &amp; Audit</span>
                        <span className="font-mono font-semibold text-text-primary">{logRows}</span>
                      </li>
                    </ul>
                  </div>

                  <div className="rounded-lg border border-[#86EFAC] bg-success-soft/50 p-3 text-xs dark:border-[#065F46] dark:bg-success-soft/20">
                    <p className="flex items-center gap-1 font-bold text-[#115E59] dark:text-[#34D399]">
                      <CheckCircle2 className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                      Tetap Dipertahankan
                    </p>
                    <ul className="mt-2 space-y-1 text-text-secondary">
                      <li className="flex justify-between gap-2">
                        <span>Karyawan &amp; RBAC</span>
                        <span className="font-mono font-semibold text-text-primary">
                          {preview.preserved_summary.employees} akun
                        </span>
                      </li>
                      <li className="flex justify-between gap-2">
                        <span>Portofolio Web</span>
                        <span className="font-mono font-semibold text-text-primary">
                          {preview.preserved_summary.portfolio_projects} project
                        </span>
                      </li>
                      <li className="flex justify-between gap-2">
                        <span>Rilis APK Android</span>
                        <span className="font-mono font-semibold text-text-primary">
                          {preview.preserved_summary.app_releases} rilis
                        </span>
                      </li>
                      <li className="flex justify-between gap-2">
                        <span>Konfigurasi AI</span>
                        <span className="font-mono font-semibold text-text-primary">
                          {preview.preserved_summary.ai_feature_configs} fitur
                        </span>
                      </li>
                      <li className="flex justify-between gap-2">
                        <span>Perangkat Printer</span>
                        <span className="font-mono font-semibold text-text-primary">
                          {preview.preserved_summary.print_devices} device
                        </span>
                      </li>
                    </ul>
                  </div>
                </div>
              ) : null}

              <div className="space-y-1.5">
                <label htmlFor={inputId} className="block text-xs font-semibold text-text-primary">
                  Ketik <span className="font-mono text-[#991B1B] dark:text-[#FCA5A5]">{SYSTEM_RESET_CONFIRM_PHRASE}</span> untuk melanjutkan:
                </label>
                <input
                  ref={inputRef}
                  id={inputId}
                  data-testid="reset-confirm-input"
                  type="text"
                  autoComplete="off"
                  spellCheck={false}
                  value={confirmInput}
                  onChange={(e) => setConfirmInput(e.target.value)}
                  placeholder={SYSTEM_RESET_CONFIRM_PHRASE}
                  className="h-10 w-full rounded-md border border-border-strong bg-canvas px-3 font-mono text-sm uppercase text-text-primary focus:border-danger"
                />
              </div>

              {errorText ? (
                <div
                  role="alert"
                  className="rounded-md border border-[#FECACA] bg-danger-soft px-3 py-2 text-xs font-medium text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
                >
                  {errorText}
                </div>
              ) : null}

              <div className="flex flex-wrap justify-end gap-2 pt-1">
                <button
                  type="button"
                  disabled={resetMut.isPending}
                  onClick={() => setOpen(false)}
                  className="h-9 cursor-pointer rounded-md border border-border-strong bg-surface px-3.5 text-xs font-semibold text-text-primary hover:bg-surface-subtle disabled:opacity-50"
                >
                  Batal
                </button>
                <button
                  type="submit"
                  data-testid="reset-confirm-submit"
                  disabled={!canConfirm}
                  className="inline-flex h-9 cursor-pointer items-center justify-center gap-1.5 rounded-md bg-danger px-4 text-xs font-semibold text-white hover:opacity-90 disabled:cursor-not-allowed disabled:opacity-50"
                >
                  {resetMut.isPending ? (
                    <>
                      <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                      Mereset Data...
                    </>
                  ) : (
                    'Ya, Reset Semua Data'
                  )}
                </button>
              </div>
            </form>
          </div>
        </div>
      ) : null}
    </>
  );
}
