import { nextTick, readonly, ref } from 'vue';

export type ThemeMode = 'light' | 'dark';

export interface ThemeOrigin {
  x: number;
  y: number;
}

interface ViewTransitionHandle {
  ready: Promise<void>;
  finished: Promise<void>;
}

interface ViewTransitionDoc {
  startViewTransition?: (updateCallback: () => void | Promise<void>) => ViewTransitionHandle;
}

function readInitialTheme(): ThemeMode {
  if (typeof document !== 'undefined' && document.documentElement.classList.contains('dark')) {
    return 'dark';
  }
  return 'light';
}

function applyDomThemeClass(next: ThemeMode): void {
  document.documentElement.classList.toggle('dark', next === 'dark');
}

function persistTheme(next: ThemeMode): void {
  try {
    localStorage.setItem('ep-theme', next);
  } catch {
    // Ignore storage failures in private browsing.
  }
}

const theme = ref<ThemeMode>(readInitialTheme());
let pendingPersist: ThemeMode | null = null;
let activeAnimation: Animation | null = null;
let fallbackTimer: number | null = null;
let transitionSeq = 0;
let listenersInstalled = false;

function flushPendingPersist(): void {
  if (pendingPersist !== null) {
    persistTheme(pendingPersist);
    pendingPersist = null;
  }
}

export function initTheme(): void {
  if (typeof window === 'undefined' || listenersInstalled) return;
  listenersInstalled = true;
  theme.value = readInitialTheme();
  window.addEventListener('pagehide', flushPendingPersist);
}

function commitThemeWithTransition(next: ThemeMode, origin?: ThemeOrigin): void {
  if (next === theme.value) return;

  if (typeof document === 'undefined') {
    theme.value = next;
    return;
  }

  const root = document.documentElement;
  const seq = ++transitionSeq;
  const doc = document as Document & ViewTransitionDoc;

  const vw = Math.max(window.innerWidth, document.documentElement.clientWidth);
  const vh = Math.max(
    window.innerHeight,
    document.documentElement.clientHeight,
    window.visualViewport?.height ?? 0,
  );
  const x = Math.round(origin?.x ?? vw - 40);
  const y = Math.round(origin?.y ?? 32);
  const baseRadius = Math.hypot(Math.max(x, vw - x), Math.max(y, vh - y));
  const maxRadius = Math.ceil(baseRadius * 1.1 + 48);

  if (typeof doc.startViewTransition === 'function') {
    try {
      try {
        activeAnimation?.cancel();
      } catch {
        // Ignore animation cancellation errors on aborted transitions.
      }
      activeAnimation = null;
      pendingPersist = next;

      const transition = doc.startViewTransition(async () => {
        root.classList.add('ep-theme-switching');
        applyDomThemeClass(next);
        theme.value = next;
        await nextTick();
      });

      void transition.ready
        .then(() => {
          if (transitionSeq !== seq) return;
          activeAnimation = document.documentElement.animate(
            {
              clipPath: [
                `circle(0px at ${x}px ${y}px)`,
                `circle(${maxRadius}px at ${x}px ${y}px)`,
              ],
            },
            {
              duration: 420,
              easing: 'cubic-bezier(0.32, 0, 0.68, 1)',
              fill: 'both',
              pseudoElement: '::view-transition-new(root)',
            },
          );
        })
        .catch(() => {
          // Ignore aborted view transitions on rapid repeated clicks.
        });

      void transition.finished
        .catch(() => {
          // Ignore aborted view transitions on rapid repeated clicks.
        })
        .finally(() => {
          if (transitionSeq === seq) {
            root.classList.remove('ep-theme-switching');
            activeAnimation = null;
            flushPendingPersist();
          }
        });
      return;
    } catch {
      if (transitionSeq === seq) {
        root.classList.remove('ep-theme-switching');
        activeAnimation = null;
      }
    }
  }

  root.classList.remove('ep-theme-switching');
  if (fallbackTimer !== null) {
    window.clearTimeout(fallbackTimer);
  }
  root.classList.add('ep-theme-fallback');
  applyDomThemeClass(next);
  persistTheme(next);
  pendingPersist = null;
  theme.value = next;
  fallbackTimer = window.setTimeout(() => {
    root.classList.remove('ep-theme-fallback');
    fallbackTimer = null;
  }, 280);
}

export function useTheme() {
  initTheme();
  return {
    theme: readonly(theme),
    setTheme(next: ThemeMode, origin?: ThemeOrigin) {
      commitThemeWithTransition(next, origin);
    },
    toggleTheme(origin?: ThemeOrigin) {
      const next: ThemeMode = theme.value === 'dark' ? 'light' : 'dark';
      commitThemeWithTransition(next, origin);
    },
  };
}
