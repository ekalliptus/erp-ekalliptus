import assert from 'node:assert/strict';
import { it } from 'node:test';
import {
  MAINTENANCE_ACTION_LABELS,
  MAINTENANCE_GROUPS,
  MAINTENANCE_STATUS_LABELS,
  createRequestOptions,
  disabledReason,
  formatMaintenanceTime,
  nextMaintenanceStep,
} from './printerMaintenance';

const ALL_ACTIONS = Object.keys(MAINTENANCE_ACTION_LABELS);

it('gives every action an Indonesian label and puts each one in exactly one group', () => {
  assert.equal(ALL_ACTIONS.length, 9);
  const grouped = MAINTENANCE_GROUPS.flatMap((group) => group.actions);
  assert.deepEqual([...grouped].sort(), [...ALL_ACTIONS].sort());
});

it('explains why an action cannot run instead of showing a dead button', () => {
  const base = { available: true, busy: false, supported: true, canMaintain: true };

  assert.equal(disabledReason(base), null);
  assert.equal(
    disabledReason({ ...base, canMaintain: false }),
    'Anda tidak memiliki izin untuk menjalankan perawatan.',
  );
  assert.equal(
    disabledReason({ ...base, supported: false }),
    'Printer ini tidak mendukung perawatan tersebut.',
  );
  assert.equal(
    disabledReason({ ...base, busy: true }),
    'Masih ada perawatan yang berjalan. Tunggu sampai selesai.',
  );
  assert.equal(
    disabledReason({ ...base, available: false }),
    'Printer sedang offline atau sedang mencetak. Nyalakan printer dan pastikan bridge tersambung.',
  );
  // Not having permission wins over every other reason: the user cannot act on the others anyway.
  assert.equal(
    disabledReason({ available: false, busy: true, supported: false, canMaintain: false }),
    'Anda tidak memiliki izin untuk menjalankan perawatan.',
  );
});

it('never moves on to a heavier cleaning step by itself', () => {
  const done = { clean_1: 'succeeded' } as const;
  // After cleaning, the useful next step is to look at the result.
  assert.equal(nextMaintenanceStep('clean_1', done), 'verify_page');
  assert.equal(nextMaintenanceStep('clean_3', { clean_3: 'succeeded' }), 'verify_page');
  // What the verification page shows decides whether a deeper clean is needed, and only the user can see it.
  assert.equal(nextMaintenanceStep('verify_page', { verify_page: 'succeeded' }), null);
  assert.equal(nextMaintenanceStep('align', { align: 'needs_scan' }), null);
  // Nothing is suggested for a run that did not finish.
  assert.equal(nextMaintenanceStep('clean_1', { clean_1: 'failed' }), null);
  assert.equal(nextMaintenanceStep('clean_1', { clean_1: 'unknown' }), null);
});

it('names each status in Indonesian, including the one that is not a success', () => {
  assert.equal(MAINTENANCE_STATUS_LABELS.succeeded, 'Selesai');
  assert.equal(MAINTENANCE_STATUS_LABELS.needs_scan, 'Menunggu pindai');
  assert.equal(MAINTENANCE_STATUS_LABELS.unknown, 'Tidak diketahui');
  assert.equal(Object.keys(MAINTENANCE_STATUS_LABELS).length, 6);
});

it('keeps the same request id for a retry of the same action, and a new one otherwise', () => {
  const first = createRequestOptions('clean_1');
  assert.equal(first.action, 'clean_1');
  assert.match(String(first.request_id), /^[0-9a-f-]{36}$/);

  // Retrying after a lost answer must reuse the id, so the printer is not cleaned twice.
  assert.equal(createRequestOptions('clean_1', first).request_id, first.request_id);
  assert.notEqual(createRequestOptions('clean_2', first).request_id, first.request_id);
});

it('shows the request time in Indonesian for Asia/Jakarta', () => {
  assert.equal(
    formatMaintenanceTime('2026-12-11T13:57:53.530Z', 'id-ID'),
    new Intl.DateTimeFormat('id-ID', {
      dateStyle: 'medium',
      timeStyle: 'short',
      timeZone: 'Asia/Jakarta',
    }).format(new Date('2026-12-11T13:57:53.530Z')),
  );
  assert.equal(formatMaintenanceTime(null, 'id-ID'), '-');
});
