import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  resetSystemDataSchema,
  SYSTEM_RESET_CONFIRM_PHRASE,
  type RoleCode,
} from '@ekalliptus/contracts';
import { Hono } from 'hono';
import { rbacPlugin } from '../modules/rbac.js';
import {
  filterOperationalStorageKeysToDelete,
  isOwnerAllowedForSystemReset,
  OPERATIONAL_RESET_TABLES,
  PRESERVED_MASTER_TABLES,
} from '../services/system-reset.js';
import type { AppEnv, AuthContext } from '../types.js';

function createTestAuthContext(roleCode: RoleCode, id: string, email: string): AuthContext {
  return {
    authUserId: `sub-${roleCode}`,
    roleCode,
    roleName: roleCode,
    roleDescription: '',
    platform: 'web',
    permissions: new Set(['rbac:view', 'rbac:delete']),
    employee: {
      id,
      auth_user_id: `sub-${roleCode}`,
      role_id: `role-${roleCode}`,
      employee_code: roleCode === 'owner' ? 'EK-001' : 'EK-010',
      full_name: `${roleCode} tester`,
      email,
      username: `${roleCode}test`,
      phone: null,
      base_salary: 0n,
      is_active: true,
      avatar_object_key: null,
      created_at: new Date(),
    },
  };
}

describe('System Reset contracts & Owner-only guards', () => {
  it('accepts exact confirmation phrase case-insensitively and rejects wrong phrases', () => {
    const valid = resetSystemDataSchema.safeParse({ confirm_phrase: '  reset semua data  ' });
    assert.equal(valid.success, true);
    if (valid.success) {
      assert.equal(valid.data.confirm_phrase, SYSTEM_RESET_CONFIRM_PHRASE);
    }

    for (const bad of ['', 'RESET', 'hapus semua', 'RESET SEMUA']) {
      const res = resetSystemDataSchema.safeParse({ confirm_phrase: bad });
      assert.equal(res.success, false, `Expected "${bad}" to fail validation`);
    }
  });

  it('allows ONLY owner role to invoke operational data reset', () => {
    assert.equal(isOwnerAllowedForSystemReset('owner'), true);
    for (const role of ['finance', 'warehouse', 'hr', 'staff'] satisfies RoleCode[]) {
      assert.equal(isOwnerAllowedForSystemReset(role), false);
    }
  });

  it('filters only transactional storage keys and never deletes protected assets', () => {
    const candidates = [
      'receipt/emp-1/nota-1.jpg',
      'receipt/emp-1/nota-1.jpg',
      'selfie/emp-2/att-in.jpg',
      'selfie/emp-2/enrolled-ref.jpg',
      'slips/run-1/EK-002.pdf',
      'print-jobs/2026/12/doc.pdf',
      'product/item-1/box.png',
      'portfolio/emp-1/cover.jpg',
      'releases/android/app.apk',
      'avatar/emp-1/me.webp',
      'print-signals/wakeup.json',
      'selfie/../escape.jpg',
      null,
    ];
    const protectedKeys = [
      'avatar/emp-1/me.webp',
      'selfie/emp-2/enrolled-ref.jpg',
    ];

    assert.deepEqual(filterOperationalStorageKeysToDelete(candidates, protectedKeys), [
      'receipt/emp-1/nota-1.jpg',
      'selfie/emp-2/att-in.jpg',
      'slips/run-1/EK-002.pdf',
      'print-jobs/2026/12/doc.pdf',
      'product/item-1/box.png',
    ]);
  });

  it('keeps master and public tables strictly separated from reset tables', () => {
    const resetSet = new Set<string>(OPERATIONAL_RESET_TABLES);
    for (const master of PRESERVED_MASTER_TABLES) {
      assert.equal(resetSet.has(master), false, `${master} must never be deleted during reset`);
    }
  });

  it('returns 403 on HTTP reset routes when authenticated non-owner has rbac:delete', async () => {
    const app = new Hono<AppEnv>();
    app.use('*', async (c, next) => {
      c.set('auth', createTestAuthContext('hr', 'emp-hr', 'hr@ekalliptus.com'));
      await next();
    });
    app.route('/api/rbac', rbacPlugin.router);

    const prevRes = await app.request('/api/rbac/system/reset-preview');
    assert.equal(prevRes.status, 403);

    const execRes = await app.request('/api/rbac/system/reset-data', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ confirm_phrase: SYSTEM_RESET_CONFIRM_PHRASE }),
    });
    assert.equal(execRes.status, 403);
  });

  it('returns 400 when owner submits invalid confirm_phrase', async () => {
    const app = new Hono<AppEnv>();
    app.use('*', async (c, next) => {
      c.set('auth', createTestAuthContext('owner', 'emp-owner', 'alul@ekalliptus.com'));
      await next();
    });
    app.route('/api/rbac', rbacPlugin.router);

    const res = await app.request('/api/rbac/system/reset-data', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ confirm_phrase: 'SALAH' }),
    });
    assert.equal(res.status, 400);
  });
});
