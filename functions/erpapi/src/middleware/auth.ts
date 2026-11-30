import type { PlatformKind, RoleCode } from '@ekalliptus/contracts';
import { employees, permissions, role_permissions, roles } from '@ekalliptus/db';
import { eq } from 'drizzle-orm';
import type { Context, Next } from 'hono';
import { createRemoteJWKSet, jwtVerify } from 'jose';
import { getDb } from '../db.js';
import type { AppEnv } from '../types.js';

let jwksClient: ReturnType<typeof createRemoteJWKSet> | null = null;
let cachedJwksUrl: string | null = null;

export interface JwtVerificationOverrides {
  jwtSecret?: string;
  issuer?: string;
  jwksUrl?: string;
}

function resolveIssuer(overrideIssuer?: string): string {
  const raw =
    overrideIssuer ||
    process.env.SUPABASE_JWT_ISSUER ||
    (process.env.SUPABASE_PUBLIC_URL
      ? `${process.env.SUPABASE_PUBLIC_URL.replace(/\/+$/, '')}/auth/v1`
      : '') ||
    process.env.NEON_AUTH_BASE_URL ||
    '';
  return raw.replace(/\/+$/, '');
}

function getJwksClient(jwksUrl: string) {
  if (!jwksClient || cachedJwksUrl !== jwksUrl) {
    jwksClient = createRemoteJWKSet(new URL(jwksUrl));
    cachedJwksUrl = jwksUrl;
  }
  return jwksClient;
}

function parsePlatform(headerValue: string | undefined): PlatformKind {
  if (headerValue === 'flutter' || headerValue === 'web' || headerValue === 'system') {
    return headerValue;
  }
  return 'web';
}

export function extractBearerToken(c: Context, allowQueryToken = false): string | null {
  const authHeader = c.req.header('authorization');
  if (authHeader && authHeader.toLowerCase().startsWith('bearer ')) {
    const token = authHeader.slice(7).trim();
    if (token.length > 0) return token;
  }
  if (allowQueryToken) {
    const q = c.req.query('token')?.trim();
    if (q) return q;
  }
  return null;
}

/** Verifikasi JWT Supabase Auth (HS256 via SUPABASE_JWT_SECRET atau fallback JWKS). */
export async function verifyAuthToken(
  token: string,
  overrides?: JwtVerificationOverrides,
): Promise<{ sub: string; email?: string } | null> {
  const jwtSecret = (overrides?.jwtSecret ?? process.env.SUPABASE_JWT_SECRET ?? '').trim();
  const issuer = resolveIssuer(overrides?.issuer);
  const jwksUrl = (overrides?.jwksUrl ?? process.env.SUPABASE_JWKS_URL ?? process.env.NEON_AUTH_JWKS_URL ?? '').trim();

  if (!jwtSecret && !jwksUrl) {
    throw new Error('SUPABASE_JWT_SECRET is required to verify session tokens.');
  }
  if (!issuer) {
    throw new Error('SUPABASE_JWT_ISSUER or SUPABASE_PUBLIC_URL is required to verify session tokens.');
  }

  try {
    if (jwtSecret) {
      const secretKey = new TextEncoder().encode(jwtSecret);
      const { payload } = await jwtVerify(token, secretKey, {
        algorithms: ['HS256'],
        issuer,
        audience: 'authenticated',
      });
      if (!payload.sub) return null;
      return {
        sub: payload.sub,
        email: typeof payload.email === 'string' ? payload.email.trim().toLowerCase() : undefined,
      };
    }

    const jwks = getJwksClient(jwksUrl);
    const { payload } = await jwtVerify(token, jwks, { issuer });
    if (!payload.sub) return null;
    return {
      sub: payload.sub,
      email: typeof payload.email === 'string' ? payload.email.trim().toLowerCase() : undefined,
    };
  } catch {
    return null;
  }
}

export function createAuthMiddleware(allowQueryToken = false) {
  return async (c: Context<AppEnv>, next: Next) => {
    const token = extractBearerToken(c, allowQueryToken);
    if (!token) {
      return c.json({ error: 'Unauthorized: missing Bearer token.' }, 401);
    }

    let verified: { sub: string; email?: string } | null = null;
    try {
      verified = await verifyAuthToken(token);
    } catch (err) {
      console.error('[auth config]', err);
      return c.json({ error: 'Authentication service is not configured.' }, 500);
    }

    if (!verified?.sub) {
      return c.json({ error: 'Unauthorized: invalid or expired session token.' }, 401);
    }

    const sub = verified.sub;
    const db = getDb();

    // Penautan akun auth ke karyawan HANYA lewat kode aktivasi
    // (POST /api/auth/activate-account atau POST /api/auth/claim). Tidak ada auto-link email.
    const [emp] = await db
      .select()
      .from(employees)
      .where(eq(employees.auth_user_id, sub))
      .limit(1);

    if (!emp) {
      return c.json(
        { error: 'Forbidden: belum ada karyawan yang terklaim untuk akun ini. Gunakan kode aktivasi.' },
        403,
      );
    }

    if (!emp.is_active) {
      return c.json({ error: 'Forbidden: employee account is deactivated.' }, 403);
    }

    const [roleRow] = await db
      .select()
      .from(roles)
      .where(eq(roles.id, emp.role_id))
      .limit(1);

    if (!roleRow) {
      return c.json({ error: 'Forbidden: employee role is missing.' }, 403);
    }

    const permRows = await db
      .select({
        module: permissions.module,
        action: permissions.action,
      })
      .from(role_permissions)
      .innerJoin(permissions, eq(permissions.id, role_permissions.permission_id))
      .where(eq(role_permissions.role_id, roleRow.id));

    const permissionSet = new Set(permRows.map((p) => `${p.module}:${p.action}`));
    if (roleRow.code === 'owner') {
      for (const mod of ['portfolio', 'ai', 'printer'] as const) {
        for (const action of ['view', 'create', 'update', 'delete', 'approve', 'export'] as const) {
          permissionSet.add(`${mod}:${action}`);
        }
      }
    }

    c.set('auth', {
      authUserId: sub,
      employee: emp,
      roleCode: roleRow.code as RoleCode,
      roleName: roleRow.name,
      roleDescription: roleRow.description ?? '',
      permissions: permissionSet,
      platform: parsePlatform(c.req.header('x-platform')),
    });

    await next();
  };
}
