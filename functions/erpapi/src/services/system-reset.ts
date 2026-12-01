import type { PlatformKind, RoleCode } from '@ekalliptus/contracts';
import {
  ai_feature_configs,
  app_releases,
  attendances,
  employees,
  finance_accounts,
  finance_transactions,
  inventory_items,
  payroll_items,
  portfolio_projects,
  print_devices,
  print_jobs,
  type FunctionDb,
} from '@ekalliptus/db';
import { ne, sql } from 'drizzle-orm';
import { emitErpEvent, writeAuditLog } from '../middleware/audit.js';
import { deleteObject } from './storage.js';

export const OPERATIONAL_RESET_TABLES = [
  'print_wa_outbox',
  'print_jobs',
  'pos_sale_items',
  'pos_sales',
  'payroll_items',
  'payroll_runs',
  'finance_transactions',
  'finance_obligations',
  'stock_movements',
  'purchase_orders',
  'inventory_stocks',
  'inventory_items',
  'suppliers',
  'attendances',
  'ai_usage_logs',
  'notifications',
  'erp_events',
  'audit_logs',
] as const;

export type OperationalResetTable = (typeof OPERATIONAL_RESET_TABLES)[number];

export const PRESERVED_MASTER_TABLES = [
  'roles',
  'permissions',
  'role_permissions',
  'employees',
  'device_tokens',
  'finance_accounts',
  'finance_categories',
  'warehouses',
  'office_locations',
  'portfolio_projects',
  'app_releases',
  'ai_feature_configs',
  'print_devices',
  'print_pricing_rules',
] as const;

const TRANSACTIONAL_OBJECT_PREFIXES = [
  'receipt/',
  'selfie/',
  'slips/',
  'print-jobs/',
  'product/',
  'invoices/',
] as const;

const PROTECTED_OBJECT_PREFIXES = [
  'portfolio/',
  'releases/',
  'avatar/',
  'print-signals/',
] as const;

export function isOwnerAllowedForSystemReset(roleCode: RoleCode | string): boolean {
  return roleCode === 'owner';
}

export function filterOperationalStorageKeysToDelete(
  candidates: Array<string | null | undefined>,
  protectedKeys: Iterable<string | null | undefined>,
): string[] {
  const protectedSet = new Set<string>();
  for (const raw of protectedKeys) {
    if (typeof raw === 'string') {
      const trimmed = raw.trim();
      if (trimmed.length > 0) protectedSet.add(trimmed);
    }
  }

  const out: string[] = [];
  const seen = new Set<string>();
  for (const raw of candidates) {
    if (typeof raw !== 'string') continue;
    const key = raw.trim();
    if (!key || seen.has(key) || protectedSet.has(key)) continue;
    if (key.includes('..') || key.startsWith('/') || key.includes('\\')) continue;
    if (PROTECTED_OBJECT_PREFIXES.some((prefix) => key.startsWith(prefix))) continue;
    if (!TRANSACTIONAL_OBJECT_PREFIXES.some((prefix) => key.startsWith(prefix))) continue;
    seen.add(key);
    out.push(key);
  }
  return out;
}

export interface SystemResetPreview {
  counts: Record<OperationalResetTable, number>;
  total_rows: number;
  accounts_to_zero: number;
  preserved_summary: {
    portfolio_projects: number;
    app_releases: number;
    employees: number;
    ai_feature_configs: number;
    print_devices: number;
  };
}

export interface SystemResetResult {
  ok: true;
  deleted_counts: Record<OperationalResetTable, number>;
  total_deleted: number;
  accounts_zeroed: number;
  storage_objects_deleted: number;
}

async function countTableRows(db: FunctionDb, table: string): Promise<number> {
  const res = await db.execute(sql.raw(`SELECT count(*)::int AS c FROM public."${table}"`));
  const row = (res as { rows?: Array<{ c?: number }> }).rows?.[0];
  return Number(row?.c ?? 0);
}

export async function getSystemResetPreview(db: FunctionDb): Promise<SystemResetPreview> {
  const counts = {} as Record<OperationalResetTable, number>;
  let totalRows = 0;

  for (const table of OPERATIONAL_RESET_TABLES) {
    const c = await countTableRows(db, table);
    counts[table] = c;
    totalRows += c;
  }

  const [
    [zeroRow],
    [portfolioRow],
    [releaseRow],
    [empRow],
    [aiCfgRow],
    [printerRow],
  ] = await Promise.all([
    db
      .select({ count: sql<number>`count(*)::int` })
      .from(finance_accounts)
      .where(ne(finance_accounts.balance, 0n)),
    db.select({ count: sql<number>`count(*)::int` }).from(portfolio_projects),
    db.select({ count: sql<number>`count(*)::int` }).from(app_releases),
    db.select({ count: sql<number>`count(*)::int` }).from(employees),
    db.select({ count: sql<number>`count(*)::int` }).from(ai_feature_configs),
    db.select({ count: sql<number>`count(*)::int` }).from(print_devices),
  ]);

  return {
    counts,
    total_rows: totalRows,
    accounts_to_zero: zeroRow?.count ?? 0,
    preserved_summary: {
      portfolio_projects: portfolioRow?.count ?? 0,
      app_releases: releaseRow?.count ?? 0,
      employees: empRow?.count ?? 0,
      ai_feature_configs: aiCfgRow?.count ?? 0,
      print_devices: printerRow?.count ?? 0,
    },
  };
}

export async function executeOperationalSystemReset(
  db: FunctionDb,
  actor: { employeeId: string; platform: PlatformKind },
): Promise<SystemResetResult> {
  const { deletedCounts, totalDeleted, accountsZeroed, keysToDelete } = await db.transaction(
    async (tx) => {
      const [
        empKeys,
        txReceiptKeys,
        attSelfieKeys,
        slipKeys,
        printKeys,
        itemImageKeys,
      ] = await Promise.all([
        tx
          .select({
            avatar: employees.avatar_object_key,
            faceRef: employees.face_reference_selfie_key,
          })
          .from(employees),
        tx
          .select({ key: finance_transactions.receipt_object_key })
          .from(finance_transactions),
        tx
          .select({
            inKey: attendances.clock_in_selfie_key,
            outKey: attendances.clock_out_selfie_key,
          })
          .from(attendances),
        tx.select({ key: payroll_items.slip_pdf_object_key }).from(payroll_items),
        tx.select({ key: print_jobs.file_object_key }).from(print_jobs),
        tx.select({ key: inventory_items.image_object_key }).from(inventory_items),
      ]);

      const protectedKeys: Array<string | null> = [];
      for (const row of empKeys) {
        protectedKeys.push(row.avatar, row.faceRef);
      }

      const candidateKeys: Array<string | null> = [];
      for (const r of txReceiptKeys) candidateKeys.push(r.key);
      for (const a of attSelfieKeys) candidateKeys.push(a.inKey, a.outKey);
      for (const s of slipKeys) candidateKeys.push(s.key);
      for (const p of printKeys) candidateKeys.push(p.key);
      for (const i of itemImageKeys) candidateKeys.push(i.key);

      const filteredKeys = filterOperationalStorageKeysToDelete(candidateKeys, protectedKeys);

      const counts = {} as Record<OperationalResetTable, number>;
      let total = 0;

      for (const table of OPERATIONAL_RESET_TABLES) {
        const res = await tx.execute(sql.raw(`DELETE FROM public."${table}"`));
        const deleted = Number((res as { rowCount?: number | null }).rowCount ?? 0);
        counts[table] = deleted;
        total += deleted;
      }

      await tx.execute(
        sql`SELECT setval(pg_get_serial_sequence('public.erp_events', 'id'), 1, false)`,
      );

      const zeroRes = await tx.execute(
        sql`UPDATE public.finance_accounts SET balance = 0 WHERE balance <> 0`,
      );
      const zeroed = Number((zeroRes as { rowCount?: number | null }).rowCount ?? 0);

      await writeAuditLog(tx, {
        actorId: actor.employeeId,
        platform: actor.platform,
        module: 'rbac',
        action: 'reset_all_operational_data',
        entityId: 'system',
        afterData: {
          deleted_counts: counts,
          total_deleted: total,
          accounts_zeroed: zeroed,
          storage_keys_queued: filteredKeys.length,
        },
      });

      const eventPayload = {
        actor_id: actor.employeeId,
        total_deleted: total,
        accounts_zeroed: zeroed,
      };
      for (const channel of [
        'erp:finance',
        'erp:inventory',
        'erp:attendance',
        'erp:printer',
      ] as const) {
        await emitErpEvent(tx, channel, 'system_data_reset', eventPayload);
      }

      return {
        deletedCounts: counts,
        totalDeleted: total,
        accountsZeroed: zeroed,
        keysToDelete: filteredKeys,
      };
    },
  );

  let storageObjectsDeleted = 0;
  for (const key of keysToDelete) {
    try {
      await deleteObject(key);
      storageObjectsDeleted += 1;
    } catch (err) {
      console.warn('[system-reset] Gagal menghapus objek storage:', key, err);
    }
  }

  return {
    ok: true,
    deleted_counts: deletedCounts,
    total_deleted: totalDeleted,
    accounts_zeroed: accountsZeroed,
    storage_objects_deleted: storageObjectsDeleted,
  };
}
