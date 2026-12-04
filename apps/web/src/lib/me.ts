import { inject, type ComputedRef, type InjectionKey } from 'vue';
import type { MeResponse } from './api.ts';

export const ME_KEY: InjectionKey<ComputedRef<MeResponse>> = Symbol('erp-me');

export function useCurrentMe(): ComputedRef<MeResponse> {
  const me = inject(ME_KEY);
  if (!me) {
    throw new Error('useCurrentMe harus dipanggil di dalam root terautentikasi.');
  }
  return me;
}
