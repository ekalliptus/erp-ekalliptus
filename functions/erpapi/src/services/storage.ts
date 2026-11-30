function getInternalBaseUrl(): string {
  const raw = (
    process.env.SUPABASE_INTERNAL_URL ||
    process.env.SUPABASE_PUBLIC_URL ||
    ''
  ).replace(/\/+$/, '');
  if (!raw) {
    throw new Error('SUPABASE_INTERNAL_URL or SUPABASE_PUBLIC_URL is required for storage.');
  }
  return raw;
}

function getPublicBaseUrl(): string {
  const raw = (
    process.env.SUPABASE_PUBLIC_URL ||
    process.env.SUPABASE_INTERNAL_URL ||
    ''
  ).replace(/\/+$/, '');
  if (!raw) {
    throw new Error('SUPABASE_PUBLIC_URL is required for storage signed URLs.');
  }
  return raw;
}

function getServiceRoleKey(): string {
  const key = (process.env.SUPABASE_SERVICE_ROLE_KEY || '').trim();
  if (!key) {
    throw new Error('SUPABASE_SERVICE_ROLE_KEY is required for storage.');
  }
  return key;
}

export function getBucketName(): string {
  return process.env.STORAGE_BUCKET || 'assets';
}

export function encodeStorageObjectPath(key: string): string {
  return key
    .split('/')
    .filter((seg) => seg.length > 0)
    .map((seg) => encodeURIComponent(seg))
    .join('/');
}

/** Normalize Supabase Storage relative/internal signed URLs to public HTTPS URLs. */
export function normalizeSupabaseSignedUrl(
  rawUrl: string,
  publicBaseUrl: string,
  downloadFilename?: string,
): string {
  const base = publicBaseUrl.replace(/\/+$/, '');
  let resolved: URL;

  if (rawUrl.startsWith('http://') || rawUrl.startsWith('https://')) {
    const parsed = new URL(rawUrl);
    const publicParsed = new URL(base);
    if (
      parsed.hostname === 'supabase-envoy' ||
      parsed.hostname === '127.0.0.1' ||
      parsed.hostname === 'localhost'
    ) {
      parsed.protocol = publicParsed.protocol;
      parsed.host = publicParsed.host;
      parsed.port = publicParsed.port;
    }
    if (parsed.pathname.startsWith('/object/')) {
      parsed.pathname = `/storage/v1${parsed.pathname}`;
    }
    resolved = parsed;
  } else {
    const cleanPath = rawUrl.startsWith('/') ? rawUrl : `/${rawUrl}`;
    const prefixedPath = cleanPath.startsWith('/storage/v1/')
      ? cleanPath
      : `/storage/v1${cleanPath}`;
    resolved = new URL(`${base}${prefixedPath}`);
  }

  if (downloadFilename) {
    resolved.searchParams.set('download', downloadFilename.replace(/"/g, ''));
  }

  return resolved.toString();
}

function storageHeaders(contentType?: string, extra?: Record<string, string>): Record<string, string> {
  const serviceKey = getServiceRoleKey();
  return {
    apikey: serviceKey,
    Authorization: `Bearer ${serviceKey}`,
    ...(contentType ? { 'Content-Type': contentType } : {}),
    ...extra,
  };
}

let bucketChecked = false;

export async function ensureStorageBucket(bucketName = getBucketName()): Promise<void> {
  if (bucketChecked) return;
  const internal = getInternalBaseUrl();
  const checkRes = await fetch(`${internal}/storage/v1/bucket/${encodeURIComponent(bucketName)}`, {
    method: 'GET',
    headers: storageHeaders(),
    signal: AbortSignal.timeout(10_000),
  });
  if (checkRes.ok) {
    bucketChecked = true;
    return;
  }

  const createRes = await fetch(`${internal}/storage/v1/bucket`, {
    method: 'POST',
    headers: storageHeaders('application/json'),
    body: JSON.stringify({
      id: bucketName,
      name: bucketName,
      public: false,
      file_size_limit: 52_428_800,
    }),
    signal: AbortSignal.timeout(10_000),
  });
  if (!createRes.ok && createRes.status !== 409) {
    const errText = await createRes.text().catch(() => '');
    throw new Error(`Gagal menyiapkan bucket Supabase "${bucketName}" (HTTP ${createRes.status}): ${errText}`);
  }
  bucketChecked = true;
}

export async function createPresignedUploadUrl(params: {
  key: string;
  contentType: string;
  expiresIn?: number;
}): Promise<string> {
  await ensureStorageBucket();
  const internal = getInternalBaseUrl();
  const publicBase = getPublicBaseUrl();
  const bucket = encodeURIComponent(getBucketName());
  const objectPath = encodeStorageObjectPath(params.key);

  const res = await fetch(`${internal}/storage/v1/object/upload/sign/${bucket}/${objectPath}`, {
    method: 'POST',
    headers: storageHeaders('application/json', { 'x-upsert': 'true' }),
    body: JSON.stringify({}),
    signal: AbortSignal.timeout(10_000),
  });
  if (!res.ok) {
    const text = await res.text().catch(() => '');
    throw new Error(`Gagal membuat URL upload Supabase Storage (HTTP ${res.status}): ${text}`);
  }
  const data = (await res.json()) as { url?: string; signedURL?: string };
  const rawUrl = data.url || data.signedURL;
  if (!rawUrl) {
    throw new Error('Respons upload sign URL dari Supabase Storage kosong.');
  }
  return normalizeSupabaseSignedUrl(rawUrl, publicBase);
}

export async function createPresignedDownloadUrl(params: {
  key: string;
  expiresIn?: number;
  filename?: string;
  contentType?: string;
}): Promise<string> {
  const internal = getInternalBaseUrl();
  const publicBase = getPublicBaseUrl();
  const bucket = encodeURIComponent(getBucketName());
  const objectPath = encodeStorageObjectPath(params.key);

  const res = await fetch(`${internal}/storage/v1/object/sign/${bucket}/${objectPath}`, {
    method: 'POST',
    headers: storageHeaders('application/json'),
    body: JSON.stringify({ expiresIn: params.expiresIn ?? 3600 }),
    signal: AbortSignal.timeout(10_000),
  });
  if (!res.ok) {
    const text = await res.text().catch(() => '');
    throw new Error(`Gagal membuat URL unduh Supabase Storage (HTTP ${res.status}): ${text}`);
  }
  const data = (await res.json()) as { signedURL?: string; signedUrl?: string };
  const rawUrl = data.signedURL || data.signedUrl;
  if (!rawUrl) {
    throw new Error('Respons signedURL dari Supabase Storage kosong.');
  }
  return normalizeSupabaseSignedUrl(rawUrl, publicBase, params.filename);
}

export async function uploadObject(params: {
  key: string;
  body: Uint8Array | Buffer | string;
  contentType: string;
}): Promise<void> {
  await ensureStorageBucket();
  const internal = getInternalBaseUrl();
  const bucket = encodeURIComponent(getBucketName());
  const objectPath = encodeStorageObjectPath(params.key);
  const bodyPayload: BodyInit =
    typeof params.body === 'string'
      ? params.body
      : new Uint8Array(params.body.buffer, params.body.byteOffset, params.body.byteLength) as unknown as BodyInit;

  const res = await fetch(`${internal}/storage/v1/object/${bucket}/${objectPath}`, {
    method: 'POST',
    headers: storageHeaders(params.contentType, { 'x-upsert': 'true' }),
    body: bodyPayload,
    signal: AbortSignal.timeout(30_000),
  });
  if (!res.ok) {
    const text = await res.text().catch(() => '');
    throw new Error(`Gagal mengunggah objek "${params.key}" ke Supabase Storage (HTTP ${res.status}): ${text}`);
  }
}

export async function downloadObjectBytes(key: string): Promise<Uint8Array> {
  const internal = getInternalBaseUrl();
  const bucket = encodeURIComponent(getBucketName());
  const objectPath = encodeStorageObjectPath(key);

  const res = await fetch(`${internal}/storage/v1/object/authenticated/${bucket}/${objectPath}`, {
    method: 'GET',
    headers: storageHeaders(),
    signal: AbortSignal.timeout(30_000),
  });
  if (!res.ok) {
    throw new Error(`Gagal mengunduh objek "${key}" dari Supabase Storage (HTTP ${res.status})`);
  }
  return new Uint8Array(await res.arrayBuffer());
}

export async function objectExists(key: string): Promise<boolean> {
  try {
    const internal = getInternalBaseUrl();
    const bucket = encodeURIComponent(getBucketName());
    const objectPath = encodeStorageObjectPath(key);
    const res = await fetch(`${internal}/storage/v1/object/authenticated/${bucket}/${objectPath}`, {
      method: 'HEAD',
      headers: storageHeaders(),
      signal: AbortSignal.timeout(8_000),
    });
    return res.ok;
  } catch {
    return false;
  }
}

export async function deleteObject(key: string): Promise<void> {
  const internal = getInternalBaseUrl();
  const bucket = encodeURIComponent(getBucketName());
  const res = await fetch(`${internal}/storage/v1/object/${bucket}`, {
    method: 'DELETE',
    headers: storageHeaders('application/json'),
    body: JSON.stringify({ prefixes: [key] }),
    signal: AbortSignal.timeout(10_000),
  });
  if (!res.ok && res.status !== 404) {
    const text = await res.text().catch(() => '');
    throw new Error(`Gagal menghapus objek "${key}" dari Supabase Storage (HTTP ${res.status}): ${text}`);
  }
}
