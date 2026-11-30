function getSupabaseAdminConfig() {
  const baseUrl = (
    process.env.SUPABASE_INTERNAL_URL ||
    process.env.SUPABASE_PUBLIC_URL ||
    ''
  ).replace(/\/+$/, '');
  const serviceRoleKey = (process.env.SUPABASE_SERVICE_ROLE_KEY || '').trim();
  if (!baseUrl || !serviceRoleKey) {
    throw new Error('SUPABASE_INTERNAL_URL/SUPABASE_PUBLIC_URL and SUPABASE_SERVICE_ROLE_KEY are required.');
  }
  return { baseUrl, serviceRoleKey };
}

function buildAdminHeaders(serviceRoleKey: string): Record<string, string> {
  return {
    apikey: serviceRoleKey,
    Authorization: `Bearer ${serviceRoleKey}`,
    'Content-Type': 'application/json',
  };
}

interface GoTrueUserPayload {
  id?: string;
  email?: string;
  user?: {
    id?: string;
    email?: string;
  };
}

function extractUserRecord(payload: GoTrueUserPayload | null): { id: string; email: string } | null {
  const id = payload?.user?.id ?? payload?.id;
  const email = payload?.user?.email ?? payload?.email;
  if (!id || !email) return null;
  return { id, email: email.trim().toLowerCase() };
}

async function findSupabaseUserByEmail(
  baseUrl: string,
  serviceRoleKey: string,
  normalizedEmail: string,
): Promise<{ id: string; email: string } | null> {
  for (let page = 1; page <= 5; page += 1) {
    const res = await fetch(`${baseUrl}/auth/v1/admin/users?page=${page}&per_page=200`, {
      method: 'GET',
      headers: buildAdminHeaders(serviceRoleKey),
      signal: AbortSignal.timeout(10_000),
    });
    if (!res.ok) {
      return null;
    }
    const data = (await res.json().catch(() => null)) as {
      users?: Array<{ id?: string; email?: string }>;
    } | null;
    const users = Array.isArray(data?.users) ? data.users : [];
    const matched = users.find(
      (u) => typeof u.email === 'string' && u.email.trim().toLowerCase() === normalizedEmail,
    );
    if (matched?.id && matched.email) {
      return { id: matched.id, email: matched.email.trim().toLowerCase() };
    }
    if (users.length < 200) break;
  }
  return null;
}

/** Create or update a confirmed user in Supabase GoTrue Admin API for pre-verified employee onboarding. */
export async function ensureConfirmedSupabaseUser(input: {
  email: string;
  password: string;
  fullName: string;
  employeeCode: string;
}): Promise<{ id: string; email: string }> {
  const { baseUrl, serviceRoleKey } = getSupabaseAdminConfig();
  const normalizedEmail = input.email.trim().toLowerCase();
  const payload = {
    email: normalizedEmail,
    password: input.password,
    email_confirm: true,
    user_metadata: {
      full_name: input.fullName,
      employee_code: input.employeeCode,
    },
  };

  const createRes = await fetch(`${baseUrl}/auth/v1/admin/users`, {
    method: 'POST',
    headers: buildAdminHeaders(serviceRoleKey),
    body: JSON.stringify(payload),
    signal: AbortSignal.timeout(12_000),
  });

  if (createRes.ok) {
    const createdJson = (await createRes.json().catch(() => null)) as GoTrueUserPayload | null;
    const user = extractUserRecord(createdJson);
    if (user) return user;
    throw new Error('Supabase Auth Admin returned an invalid user response.');
  }

  const errBody = (await createRes.json().catch(() => null)) as {
    msg?: string;
    message?: string;
    error_description?: string;
  } | null;

  if (createRes.status === 422 || /already|exists|registered/i.test(JSON.stringify(errBody ?? {}))) {
    const existing = await findSupabaseUserByEmail(baseUrl, serviceRoleKey, normalizedEmail);
    if (existing) {
      const updateRes = await fetch(`${baseUrl}/auth/v1/admin/users/${existing.id}`, {
        method: 'PUT',
        headers: buildAdminHeaders(serviceRoleKey),
        body: JSON.stringify(payload),
        signal: AbortSignal.timeout(12_000),
      });
      if (updateRes.ok) {
        const updatedJson = (await updateRes.json().catch(() => null)) as GoTrueUserPayload | null;
        return extractUserRecord(updatedJson) ?? existing;
      }
    }
  }

  const msg =
    errBody?.msg ||
    errBody?.message ||
    errBody?.error_description ||
    `Gagal mendaftarkan akun auth (HTTP ${createRes.status}).`;
  throw new Error(msg);
}
