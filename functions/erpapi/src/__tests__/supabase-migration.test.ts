import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { SignJWT } from 'jose';
import { verifyAuthToken } from '../middleware/auth.js';
import { resolvePublicOrigin } from '../services/public-origin.js';
import { encodeStorageObjectPath, normalizeSupabaseSignedUrl } from '../services/storage.js';

describe('Supabase HS256 JWT verification', () => {
  const secret = 'test-supabase-hs256-jwt-secret-min-32-chars';
  const issuer = 'https://supabase.ekalliptus.com/auth/v1';

  it('verifies a valid HS256 token with matching issuer and audience', async () => {
    const token = await new SignJWT({
      email: 'ALUL@EKALLIPTUS.COM',
      role: 'authenticated',
    })
      .setProtectedHeader({ alg: 'HS256' })
      .setSubject('user-uuid-001')
      .setIssuer(issuer)
      .setAudience('authenticated')
      .setIssuedAt()
      .setExpirationTime('10m')
      .sign(new TextEncoder().encode(secret));

    const verified = await verifyAuthToken(token, { jwtSecret: secret, issuer });
    assert.deepEqual(verified, {
      sub: 'user-uuid-001',
      email: 'alul@ekalliptus.com',
    });
  });

  it('rejects tokens signed with a different secret or wrong issuer', async () => {
    const wrongSecretTok = await new SignJWT({ email: 'alul@ekalliptus.com' })
      .setProtectedHeader({ alg: 'HS256' })
      .setSubject('user-uuid-001')
      .setIssuer(issuer)
      .setAudience('authenticated')
      .setExpirationTime('10m')
      .sign(new TextEncoder().encode('wrong-secret-000000000000000000000000'));

    assert.equal(await verifyAuthToken(wrongSecretTok, { jwtSecret: secret, issuer }), null);

    const wrongIssuerTok = await new SignJWT({ email: 'alul@ekalliptus.com' })
      .setProtectedHeader({ alg: 'HS256' })
      .setSubject('user-uuid-001')
      .setIssuer('https://other.example.com/auth/v1')
      .setAudience('authenticated')
      .setExpirationTime('10m')
      .sign(new TextEncoder().encode(secret));

    assert.equal(await verifyAuthToken(wrongIssuerTok, { jwtSecret: secret, issuer }), null);
  });
});

describe('Supabase Storage URL normalization & path encoding', () => {
  it('encodes each path segment safely while keeping folder slashes', () => {
    assert.equal(
      encodeStorageObjectPath('print-jobs/2026/12/file name (1).pdf'),
      'print-jobs/2026/12/file%20name%20(1).pdf',
    );
  });

  it('normalizes relative signed download and upload URLs with /storage/v1 prefix', () => {
    const dl = normalizeSupabaseSignedUrl(
      '/object/sign/assets/releases/app.apk?token=abc',
      'https://supabase.ekalliptus.com',
      'MyEkalliptus-v1.apk',
    );
    assert.equal(
      dl,
      'https://supabase.ekalliptus.com/storage/v1/object/sign/assets/releases/app.apk?token=abc&download=MyEkalliptus-v1.apk',
    );

    const up = normalizeSupabaseSignedUrl(
      '/storage/v1/object/upload/sign/assets/portfolio/cover.webp?token=xyz',
      'https://supabase.ekalliptus.com',
    );
    assert.equal(
      up,
      'https://supabase.ekalliptus.com/storage/v1/object/upload/sign/assets/portfolio/cover.webp?token=xyz',
    );

    const internalRewrite = normalizeSupabaseSignedUrl(
      'http://supabase-envoy:8000/storage/v1/object/sign/assets/a.png?token=123',
      'https://supabase.ekalliptus.com',
    );
    assert.equal(
      internalRewrite,
      'https://supabase.ekalliptus.com/storage/v1/object/sign/assets/a.png?token=123',
    );
  });
});

describe('resolvePublicOrigin behind TLS reverse proxy', () => {
  it('prefers PUBLIC_API_BASE_URL when configured', () => {
    const origin = resolvePublicOrigin(
      {
        req: {
          url: 'http://127.0.0.1:4100/api/public/portfolio',
          header: () => undefined,
        },
      },
      'https://erp-api.ekalliptus.com/',
    );
    assert.equal(origin, 'https://erp-api.ekalliptus.com');
  });

  it('uses x-forwarded-proto and host headers when override is absent', () => {
    const headers: Record<string, string> = {
      'x-forwarded-proto': 'https',
      host: 'erp-api.ekalliptus.com',
    };
    const origin = resolvePublicOrigin(
      {
        req: {
          url: 'http://erp-api.ekalliptus.com/api/public/portfolio',
          header: (name) => headers[name.toLowerCase()],
        },
      },
      '',
    );
    assert.equal(origin, 'https://erp-api.ekalliptus.com');
  });
});
