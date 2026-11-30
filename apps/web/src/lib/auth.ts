import { createClient, type Session, type User } from '@supabase/supabase-js';
import { useSyncExternalStore } from 'react';

const supabaseUrl = (import.meta.env.VITE_SUPABASE_URL || '').trim();
const supabaseAnonKey = (import.meta.env.VITE_SUPABASE_ANON_KEY || '').trim();

if (!supabaseUrl || !supabaseAnonKey) {
  throw new Error('VITE_SUPABASE_URL dan VITE_SUPABASE_ANON_KEY belum dikonfigurasi pada environment.');
}

export const supabase = createClient(supabaseUrl, supabaseAnonKey, {
  auth: {
    persistSession: true,
    autoRefreshToken: true,
    detectSessionInUrl: false,
  },
});

interface SessionStoreSnapshot {
  data: { user: User; session: Session } | null;
  isPending: boolean;
}

let storeSnapshot: SessionStoreSnapshot = {
  data: null,
  isPending: true,
};
const listeners = new Set<() => void>();
let initStarted = false;

function emitSnapshot(session: Session | null, isPending: boolean) {
  storeSnapshot = {
    data: session?.user ? { user: session.user, session } : null,
    isPending,
  };
  for (const listener of listeners) {
    listener();
  }
}

let cachedToken: string | null = null;
let cachedExpMs = 0;

function syncTokenCache(session: Session | null): void {
  if (!session?.access_token) {
    cachedToken = null;
    cachedExpMs = 0;
    return;
  }
  cachedToken = session.access_token;
  cachedExpMs = typeof session.expires_at === 'number' ? session.expires_at * 1000 : Date.now() + 10 * 60_000;
}

function ensureAuthSubscription(): void {
  if (initStarted) return;
  initStarted = true;

  void supabase.auth
    .getSession()
    .then(({ data }) => {
      syncTokenCache(data.session ?? null);
      emitSnapshot(data.session ?? null, false);
    })
    .catch(() => {
      emitSnapshot(null, false);
    });

  supabase.auth.onAuthStateChange((_event, session) => {
    syncTokenCache(session ?? null);
    emitSnapshot(session ?? null, false);
  });
}

async function refetchSession(): Promise<void> {
  const { data } = await supabase.auth.getSession();
  syncTokenCache(data.session ?? null);
  emitSnapshot(data.session ?? null, false);
}

function subscribeSession(listener: () => void): () => void {
  ensureAuthSubscription();
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function getSessionSnapshot(): SessionStoreSnapshot {
  ensureAuthSubscription();
  return storeSnapshot;
}

export function clearAccessTokenCache(): void {
  cachedToken = null;
  cachedExpMs = 0;
}

export async function getAccessToken(forceRefresh = false): Promise<string | null> {
  const now = Date.now();
  if (!forceRefresh && cachedToken && cachedExpMs - now > 60_000) {
    return cachedToken;
  }

  if (forceRefresh) {
    const { data, error } = await supabase.auth.refreshSession();
    if (!error && data.session?.access_token) {
      syncTokenCache(data.session);
      emitSnapshot(data.session, false);
      return data.session.access_token;
    }
  }

  const { data } = await supabase.auth.getSession();
  const session = data.session;
  if (session?.access_token) {
    const expMs = typeof session.expires_at === 'number' ? session.expires_at * 1000 : 0;
    if (!expMs || expMs - now > 60_000) {
      syncTokenCache(session);
      return session.access_token;
    }
    const refreshed = await supabase.auth.refreshSession();
    if (!refreshed.error && refreshed.data.session?.access_token) {
      syncTokenCache(refreshed.data.session);
      emitSnapshot(refreshed.data.session, false);
      return refreshed.data.session.access_token;
    }
  }

  clearAccessTokenCache();
  return null;
}

export async function updateUserPassword(newPassword: string): Promise<{ error: string | null }> {
  const { error } = await supabase.auth.updateUser({ password: newPassword });
  return { error: error ? error.message : null };
}

export const authClient = {
  useSession() {
    const snap = useSyncExternalStore(subscribeSession, getSessionSnapshot, getSessionSnapshot);
    return {
      data: snap.data,
      isPending: snap.isPending,
      refetch: refetchSession,
    };
  },
  signIn: {
    async email(params: { email: string; password: string }) {
      const { data, error } = await supabase.auth.signInWithPassword({
        email: params.email.trim().toLowerCase(),
        password: params.password,
      });
      if (data.session) {
        syncTokenCache(data.session);
        emitSnapshot(data.session, false);
      }
      return {
        data: data.session ? { user: data.user, session: data.session } : null,
        error: error ? { message: error.message } : null,
      };
    },
  },
  async signOut() {
    try {
      await supabase.auth.signOut();
    } finally {
      clearAccessTokenCache();
      emitSnapshot(null, false);
    }
  },
};
