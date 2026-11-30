import crypto from 'node:crypto';
import fs from 'node:fs/promises';
import path from 'node:path';
import {
  GetObjectCommand,
  ListObjectsV2Command,
  S3Client,
} from '@aws-sdk/client-s3';
import pg from 'pg';
import { decryptApiKey, encryptApiKey } from '../functions/erpapi/src/services/ai-crypto.js';
import { encodeStorageObjectPath } from '../functions/erpapi/src/services/storage.js';

const TABLES_IN_ORDER = [
  'roles',
  'permissions',
  'role_permissions',
  'employees',
  'finance_accounts',
  'finance_categories',
  'finance_transactions',
  'finance_obligations',
  'warehouses',
  'inventory_items',
  'inventory_stocks',
  'stock_movements',
  'suppliers',
  'purchase_orders',
  'office_locations',
  'attendances',
  'payroll_runs',
  'payroll_items',
  'audit_logs',
  'erp_events',
  'device_tokens',
  'notifications',
  'app_releases',
  'pos_sales',
  'pos_sale_items',
  'portfolio_projects',
  'ai_feature_configs',
  'ai_usage_logs',
  'print_devices',
  'print_pricing_rules',
  'print_jobs',
  'print_wa_outbox',
] as const;

function requireEnv(name: string): string {
  const val = (process.env[name] || '').trim();
  if (!val) {
    throw new Error(`Missing required env var: ${name}`);
  }
  return val;
}

function normalizeConn(raw: string): string {
  return raw.includes('sslmode=require') ? raw.replace('sslmode=require', 'sslmode=verify-full') : raw;
}

function generateStrongPassword(): string {
  return `Ek!${crypto.randomBytes(15).toString('base64url')}`;
}

function inferMimeType(key: string, headerType?: string): string {
  if (headerType && headerType !== 'binary/octet-stream') return headerType;
  const ext = path.extname(key).toLowerCase();
  if (ext === '.apk') return 'application/vnd.android.package-archive';
  if (ext === '.webp') return 'image/webp';
  if (ext === '.png') return 'image/png';
  if (ext === '.jpg' || ext === '.jpeg') return 'image/jpeg';
  if (ext === '.avif') return 'image/avif';
  if (ext === '.pdf') return 'application/pdf';
  if (ext === '.json') return 'application/json';
  return 'application/octet-stream';
}

async function listAllSupabaseUsers(baseUrl: string, serviceRoleKey: string) {
  const users = new Map<string, { id: string; email: string }>();
  for (let page = 1; page <= 10; page += 1) {
    const res = await fetch(`${baseUrl}/auth/v1/admin/users?page=${page}&per_page=200`, {
      method: 'GET',
      headers: {
        apikey: serviceRoleKey,
        Authorization: `Bearer ${serviceRoleKey}`,
      },
      signal: AbortSignal.timeout(15_000),
    });
    if (!res.ok) {
      throw new Error(`Failed to list Supabase users (HTTP ${res.status})`);
    }
    const body = (await res.json()) as { users?: Array<{ id?: string; email?: string }> };
    const batch = Array.isArray(body.users) ? body.users : [];
    for (const u of batch) {
      if (u.id && u.email) {
        users.set(u.email.trim().toLowerCase(), { id: u.id, email: u.email.trim().toLowerCase() });
      }
    }
    if (batch.length < 200) break;
  }
  return users;
}

async function createSupabaseUser(
  baseUrl: string,
  serviceRoleKey: string,
  emp: { email: string; full_name: string; employee_code: string },
  password: string,
): Promise<string> {
  const res = await fetch(`${baseUrl}/auth/v1/admin/users`, {
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      apikey: serviceRoleKey,
      Authorization: `Bearer ${serviceRoleKey}`,
    },
    body: JSON.stringify({
      email: emp.email.trim().toLowerCase(),
      password,
      email_confirm: true,
      user_metadata: {
        full_name: emp.full_name,
        employee_code: emp.employee_code,
      },
    }),
    signal: AbortSignal.timeout(15_000),
  });
  const body = (await res.json().catch(() => null)) as {
    id?: string;
    user?: { id?: string };
    msg?: string;
    message?: string;
  } | null;
  if (!res.ok) {
    throw new Error(
      `Failed to create Supabase user for ${emp.email} (HTTP ${res.status}): ${body?.msg || body?.message || 'unknown'}`,
    );
  }
  const id = body?.user?.id ?? body?.id;
  if (!id) throw new Error(`Missing user id in Supabase Admin response for ${emp.email}`);
  return id;
}

async function ensureTargetBucket(baseUrl: string, serviceRoleKey: string, bucket: string) {
  const check = await fetch(`${baseUrl}/storage/v1/bucket/${encodeURIComponent(bucket)}`, {
    method: 'GET',
    headers: {
      apikey: serviceRoleKey,
      Authorization: `Bearer ${serviceRoleKey}`,
    },
    signal: AbortSignal.timeout(10_000),
  });
  if (check.ok) return;

  const create = await fetch(`${baseUrl}/storage/v1/bucket`, {
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      apikey: serviceRoleKey,
      Authorization: `Bearer ${serviceRoleKey}`,
    },
    body: JSON.stringify({
      id: bucket,
      name: bucket,
      public: false,
      file_size_limit: 52_428_800,
    }),
    signal: AbortSignal.timeout(10_000),
  });
  if (!create.ok && create.status !== 409) {
    throw new Error(`Failed creating Supabase storage bucket "${bucket}" (HTTP ${create.status})`);
  }
}

async function main() {
  const sourceDbUrl = normalizeConn(requireEnv('SOURCE_DATABASE_URL'));
  const targetDbUrl = normalizeConn(requireEnv('TARGET_DATABASE_URL'));
  const targetSupabaseUrl = requireEnv('TARGET_SUPABASE_URL').replace(/\/+$/, '');
  const targetServiceRoleKey = requireEnv('TARGET_SUPABASE_SERVICE_ROLE_KEY');
  const targetAiKey = requireEnv('TARGET_AI_ENCRYPTION_KEY');
  const bucket = (process.env.STORAGE_BUCKET || 'assets').trim();
  const initialPasswordsOut = (
    process.env.INITIAL_PASSWORDS_OUT || '.secrets/supabase-initial-passwords.txt'
  ).trim();

  const sourcePool = new pg.Pool({ connectionString: sourceDbUrl, max: 3 });
  const targetPool = new pg.Pool({ connectionString: targetDbUrl, max: 3 });

  const s3Endpoint = (process.env.SOURCE_AWS_ENDPOINT_URL_S3 || '').trim();
  const s3KeyId = (process.env.SOURCE_AWS_ACCESS_KEY_ID || '').trim();
  const s3Secret = (process.env.SOURCE_AWS_SECRET_ACCESS_KEY || '').trim();
  const s3Region = (process.env.SOURCE_AWS_REGION || 'ap-southeast-1').trim();

  if (!s3Endpoint || !s3KeyId || !s3Secret) {
    throw new Error('SOURCE_AWS_ENDPOINT_URL_S3, SOURCE_AWS_ACCESS_KEY_ID, and SOURCE_AWS_SECRET_ACCESS_KEY are required.');
  }

  const s3 = new S3Client({
    region: s3Region,
    endpoint: s3Endpoint,
    forcePathStyle: true,
    credentials: { accessKeyId: s3KeyId, secretAccessKey: s3Secret },
  });

  try {
    // 1. Apply RLS lockdown SQL and reload PostgREST schema cache
    const rlsSqlPath = path.resolve('packages/db/drizzle/0003_supabase_rls_lockdown.sql');
    const rlsSql = await fs.readFile(rlsSqlPath, 'utf8');
    await targetPool.query(rlsSql);
    await targetPool.query(`NOTIFY pgrst, 'reload schema'`);
    console.log('[1/4] Applied RLS lockdown on all 32 public tables');

    // 2. Migrate Supabase Auth users for linked employees
    const sourceEmployeesRes = await sourcePool.query<{
      id: string;
      employee_code: string;
      full_name: string;
      email: string;
      username: string | null;
      auth_user_id: string | null;
      is_active: boolean;
    }>(
      'SELECT id, employee_code, full_name, email, username, auth_user_id, is_active FROM public.employees ORDER BY employee_code',
    );

    const existingAuthUsers = await listAllSupabaseUsers(targetSupabaseUrl, targetServiceRoleKey);
    const authUserIdMap = new Map<string, string>();
    const createdCredentials: Array<{
      employee_code: string;
      email: string;
      username: string;
      password: string;
    }> = [];

    for (const emp of sourceEmployeesRes.rows) {
      if (!emp.auth_user_id) continue;
      const emailLower = emp.email.trim().toLowerCase();
      if (emailLower.startsWith('e2e-')) {
        authUserIdMap.set(emp.auth_user_id, emp.auth_user_id);
        continue;
      }
      const existing = existingAuthUsers.get(emailLower);
      if (existing) {
        authUserIdMap.set(emp.auth_user_id, existing.id);
        continue;
      }
      const password = generateStrongPassword();
      const newUserId = await createSupabaseUser(
        targetSupabaseUrl,
        targetServiceRoleKey,
        emp,
        password,
      );
      authUserIdMap.set(emp.auth_user_id, newUserId);
      existingAuthUsers.set(emailLower, { id: newUserId, email: emailLower });
      createdCredentials.push({
        employee_code: emp.employee_code,
        email: emailLower,
        username: emp.username || '-',
        password,
      });
    }
    console.log(
      `[2/4] Auth users mapped: ${authUserIdMap.size} (${createdCredentials.length} newly created)`,
    );

    // 3. Copy all 32 tables in strict FK order + verify row-count parity
    const colsRes = await targetPool.query<{
      table_name: string;
      column_name: string;
      data_type: string;
      is_generated: string;
    }>(
      `SELECT table_name, column_name, data_type, is_generated
       FROM information_schema.columns
       WHERE table_schema = 'public'
       ORDER BY ordinal_position`,
    );

    const tableColsMap = new Map<
      string,
      Array<{ name: string; dataType: string; isGenerated: boolean }>
    >();
    for (const row of colsRes.rows) {
      const list = tableColsMap.get(row.table_name) ?? [];
      list.push({
        name: row.column_name,
        dataType: row.data_type,
        isGenerated: row.is_generated !== 'NEVER',
      });
      tableColsMap.set(row.table_name, list);
    }

    const aiSourceSecrets = [
      process.env.SOURCE_AI_ENCRYPTION_SECRET,
      process.env.SOURCE_NEON_REALTIME_SECRET,
      process.env.SOURCE_DATABASE_URL,
    ].filter((s): s is string => Boolean(s && s.trim().length > 0));

    const parityRows: Array<{ table: string; source: number; target: number }> = [];

    for (const table of TABLES_IN_ORDER) {
      const colMeta = (tableColsMap.get(table) ?? []).filter((c) => !c.isGenerated);
      if (colMeta.length === 0) {
        throw new Error(`Target table public.${table} has no writable columns (schema missing?)`);
      }

      const colNames = colMeta.map((c) => `"${c.name}"`).join(', ');
      const srcRows = await sourcePool.query<Record<string, unknown>>(
        `SELECT ${colNames} FROM public."${table}"`,
      );

      for (const row of srcRows.rows) {
        const transformed = { ...row };
        if (table === 'employees' && typeof transformed.auth_user_id === 'string') {
          transformed.auth_user_id =
            authUserIdMap.get(transformed.auth_user_id) ?? transformed.auth_user_id;
        }
        if (table === 'device_tokens' && typeof transformed.auth_user_id === 'string') {
          transformed.auth_user_id =
            authUserIdMap.get(transformed.auth_user_id) ?? transformed.auth_user_id;
        }
        if (table === 'notifications' && typeof transformed.recipient_auth_user_id === 'string') {
          transformed.recipient_auth_user_id =
            authUserIdMap.get(transformed.recipient_auth_user_id) ??
            transformed.recipient_auth_user_id;
        }
        if (
          table === 'ai_feature_configs' &&
          typeof transformed.api_key_encrypted === 'string' &&
          transformed.api_key_encrypted.startsWith('v1:')
        ) {
          let decrypted: string | null = null;
          for (const candidate of aiSourceSecrets) {
            decrypted = decryptApiKey(transformed.api_key_encrypted, candidate);
            if (decrypted) break;
          }
          if (!decrypted) {
            throw new Error(
              `Unable to decrypt ai_feature_configs (${String(transformed.feature_key ?? transformed.id)}).`,
            );
          }
          transformed.api_key_encrypted = encryptApiKey(decrypted, targetAiKey);
        }

        const values = colMeta.map((meta) => {
          const val = transformed[meta.name];
          if (val === null || val === undefined) return null;
          if (meta.dataType === 'jsonb' || meta.dataType === 'json') {
            return typeof val === 'string' ? val : JSON.stringify(val);
          }
          return val;
        });

        const placeholders = colMeta.map((_, idx) => `$${idx + 1}`).join(', ');
        await targetPool.query(
          `INSERT INTO public."${table}" (${colNames}) VALUES (${placeholders}) ON CONFLICT DO NOTHING`,
          values,
        );
      }

      const targetCountRes = await targetPool.query<{ c: number }>(
        `SELECT count(*)::int AS c FROM public."${table}"`,
      );
      const targetCount = targetCountRes.rows[0]?.c ?? 0;
      const sourceCount = srcRows.rows.length;
      parityRows.push({ table, source: sourceCount, target: targetCount });
      if (targetCount !== sourceCount) {
        throw new Error(
          `Row count mismatch for ${table}: source=${sourceCount}, target=${targetCount}`,
        );
      }
    }

    // Sync bigserial sequence for erp_events
    const maxEventRes = await targetPool.query<{ max_id: string }>(
      `SELECT coalesce(max(id), 0)::text AS max_id FROM public.erp_events`,
    );
    const maxEventId = BigInt(maxEventRes.rows[0]?.max_id || '0');
    if (maxEventId > 0n) {
      await targetPool.query(
        `SELECT setval(pg_get_serial_sequence('public.erp_events', 'id'), $1::bigint, true)`,
        [maxEventId.toString()],
      );
    } else {
      await targetPool.query(
        `SELECT setval(pg_get_serial_sequence('public.erp_events', 'id'), 1, false)`,
      );
    }
    console.log(`[3/4] Verified 32/32 tables row-count parity (${parityRows.reduce((s, r) => s + r.target, 0)} rows total)`);

    // 4. Migrate S3 assets bucket -> Supabase Storage
    await ensureTargetBucket(targetSupabaseUrl, targetServiceRoleKey, bucket);
    const keys: string[] = [];
    let continuationToken: string | undefined;
    do {
      const listRes = await s3.send(
        new ListObjectsV2Command({
          Bucket: bucket,
          ContinuationToken: continuationToken,
        }),
      );
      for (const obj of listRes.Contents ?? []) {
        if (obj.Key) keys.push(obj.Key);
      }
      continuationToken = listRes.IsTruncated ? listRes.NextContinuationToken : undefined;
    } while (continuationToken);

    let verifiedCount = 0;
    for (const key of keys) {
      const objRes = await s3.send(new GetObjectCommand({ Bucket: bucket, Key: key }));
      if (!objRes.Body) {
        throw new Error(`Empty S3 body for ${key}`);
      }
      const bytes = await objRes.Body.transformToByteArray();
      const contentType = inferMimeType(key, objRes.ContentType);
      const encodedPath = encodeStorageObjectPath(key);

      const uploadRes = await fetch(
        `${targetSupabaseUrl}/storage/v1/object/${encodeURIComponent(bucket)}/${encodedPath}`,
        {
          method: 'POST',
          headers: {
            apikey: targetServiceRoleKey,
            Authorization: `Bearer ${targetServiceRoleKey}`,
            'Content-Type': contentType,
            'x-upsert': 'true',
          },
          body: new Uint8Array(bytes.buffer, bytes.byteOffset, bytes.byteLength) as unknown as BodyInit,
          signal: AbortSignal.timeout(60_000),
        },
      );
      if (!uploadRes.ok) {
        const errText = await uploadRes.text().catch(() => '');
        throw new Error(
          `Failed uploading "${key}" to Supabase Storage (HTTP ${uploadRes.status}): ${errText}`,
        );
      }

      const headRes = await fetch(
        `${targetSupabaseUrl}/storage/v1/object/authenticated/${encodeURIComponent(bucket)}/${encodedPath}`,
        {
          method: 'HEAD',
          headers: {
            apikey: targetServiceRoleKey,
            Authorization: `Bearer ${targetServiceRoleKey}`,
          },
          signal: AbortSignal.timeout(15_000),
        },
      );
      if (!headRes.ok) {
        throw new Error(`HEAD verification failed for "${key}" (HTTP ${headRes.status})`);
      }
      verifiedCount += 1;
    }
    console.log(`[4/4] Migrated and verified ${verifiedCount}/${keys.length} storage objects`);

    if (createdCredentials.length > 0) {
      await fs.mkdir(path.dirname(initialPasswordsOut), { recursive: true });
      const lines = [
        '# Ekalliptus Self-Hosted Supabase Initial Account Credentials',
        '# Change passwords immediately via Profil -> Ubah Kata Sandi, then delete this file.',
        ...createdCredentials.map(
          (c) => `${c.employee_code} | ${c.email} | @${c.username} | ${c.password}`,
        ),
        '',
      ];
      await fs.writeFile(initialPasswordsOut, lines.join('\n'), { mode: 0o600 });
      console.log(`Initial credentials written for ${createdCredentials.length} users -> ${initialPasswordsOut}`);
    }
  } finally {
    s3.destroy();
    await sourcePool.end();
    await targetPool.end();
  }
}

main().catch((err) => {
  console.error('[migration failed]', err);
  process.exit(1);
});
