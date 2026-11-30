/** Resolve public HTTPS API origin even when Node runs behind a TLS-terminating reverse proxy. */
export function resolvePublicOrigin(
  c: { req: { url: string; header(name: string): string | undefined } },
  overrideBaseUrl?: string,
): string {
  const configured = (overrideBaseUrl ?? process.env.PUBLIC_API_BASE_URL ?? '').trim().replace(/\/+$/, '');
  if (configured) {
    return configured;
  }

  const forwardedHost = (c.req.header('x-forwarded-host') || c.req.header('host') || '')
    .split(',')[0]
    ?.trim();
  if (forwardedHost) {
    const rawProto = (c.req.header('x-forwarded-proto') || '').split(',')[0]?.trim().toLowerCase();
    const isLocalHost =
      forwardedHost.startsWith('localhost') ||
      forwardedHost.startsWith('127.0.0.1') ||
      forwardedHost.startsWith('[::1]');
    const proto = rawProto === 'http' || rawProto === 'https' ? rawProto : isLocalHost ? 'http' : 'https';
    return `${proto}://${forwardedHost}`;
  }

  try {
    return new URL(c.req.url).origin;
  } catch {
    return '';
  }
}
