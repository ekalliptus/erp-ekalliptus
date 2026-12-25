export type ScanPhase = 'scanning' | 'verifying' | 'success' | 'error';

export type FaceFrameMissReason = 'no_face' | 'multiple_faces' | 'too_far' | 'off_center';

export type VerificationStage =
  | 'verifying_face'
  | 'downloading_reference'
  | 'extracting_reference'
  | 'comparing_reference'
  | 'enrolling_bridge'
  | 'verified'
  | 'mismatch'
  | 'error'
  | 'cancelled';

export type EnrollmentStage =
  | 'preparing'
  | 'uploading_selfie'
  | 'saving_enrollment'
  | 'saved'
  | 'error'
  | 'cancelled';

export interface ScanSessionGuard {
  currentId: () => number;
  begin: () => number;
  invalidate: () => void;
  isActive: (token: number) => boolean;
}

export interface FaceStatusSnapshot {
  enrolled: boolean;
  models: ReadonlyArray<'web_faceapi_128d' | 'mobile_facenet_192d' | string>;
  has_reference_photo: boolean;
}

export interface FaceVerifySnapshot {
  enrolled: boolean;
  model_enrolled: boolean;
  matched: boolean;
  similarity_percent: number;
  distance: number;
  threshold: number;
}

export interface VerifiedFaceInfo {
  descriptor: number[];
  similarityPercent: number;
  distance: number;
  threshold: number;
  bridged: boolean;
}

export interface BridgeEnrollContext {
  referenceDescriptor: number[];
  probeDescriptor: number[];
  similarityPercent: number;
  distance: number;
}

export interface VerificationPipelineDeps {
  isActive: () => boolean;
  faceStatus: FaceStatusSnapshot;
  probeDescriptor: number[];
  bridgeThreshold?: number;
  getCachedReferenceDescriptor?: () => number[] | null;
  setCachedReferenceDescriptor?: (descriptor: number[]) => void;
  computeDistance: (a: number[], b: number[]) => number;
  verifyFace: (descriptor: number[]) => Promise<FaceVerifySnapshot>;
  fetchReferenceBlob: () => Promise<Blob>;
  extractDescriptorFromBlob: (blob: Blob) => Promise<number[]>;
  enrollBridge: (context: BridgeEnrollContext) => Promise<void>;
  onPhaseChange?: (phase: ScanPhase) => void;
  onStageChange?: (stage: VerificationStage, message: string) => void;
  onVerified?: (info: VerifiedFaceInfo) => void;
  onError?: (message: string, error?: unknown) => void;
}

export type VerificationPipelineResult =
  | {
      status: 'verified';
      bridged: boolean;
      similarityPercent: number;
      distance: number;
      threshold: number;
    }
  | {
      status: 'mismatch';
      similarityPercent: number;
      distance: number;
      threshold: number;
      message: string;
    }
  | {
      status: 'error';
      message: string;
      error: unknown;
    }
  | { status: 'cancelled' };

export interface EnrollmentFacePayload {
  face_model: 'web_faceapi_128d';
  face_descriptor: number[];
  face_samples: number[][];
  enrollment_poses: string[];
  selfie_object_key: string;
  replace?: boolean;
}

export interface EnrollmentSavePipelineDeps<TResult> {
  isActive: () => boolean;
  samples: number[][];
  poses: string[];
  selfieObjectKey?: string;
  replace?: boolean;
  averageDescriptor: (samples: number[][]) => number[];
  uploadSelfie?: () => Promise<string>;
  enrollFace: (payload: EnrollmentFacePayload) => Promise<TResult>;
  onPhaseChange?: (phase: ScanPhase) => void;
  onStageChange?: (stage: EnrollmentStage, message: string) => void;
  onSaved?: (result: TResult, descriptor: number[]) => void;
  onError?: (message: string, error?: unknown) => void;
}

export type EnrollmentSavePipelineResult<TResult> =
  | { status: 'saved'; result: TResult; descriptor: number[] }
  | { status: 'error'; message: string; error: unknown }
  | { status: 'cancelled' };

export const WEB_FACE_MATCH_THRESHOLD = 0.52;

const DEFAULT_MAX_MISSES = 2;

function extractErrorMessage(error: unknown, fallback: string): string {
  if (error instanceof Error && error.message.trim().length > 0) {
    return error.message;
  }
  return fallback;
}

function distanceToSimilarityPercent(distance: number): number {
  return Math.max(0, Math.min(100, Math.round((1 - distance * 0.6) * 100)));
}

/**
 * Tracks scan session validity via monotonic tokens.
 * Phase transitions (such as entering 'verifying' or 'success') never invalidate
 * the active token; only a new begin() or explicit invalidate() does.
 */
export function createScanSessionGuard(): ScanSessionGuard {
  let current = 0;
  let active = false;

  return {
    currentId: () => current,
    begin: () => {
      current += 1;
      active = true;
      return current;
    },
    invalidate: () => {
      current += 1;
      active = false;
    },
    isActive: (token: number) => active && token === current,
  };
}

/**
 * Determines whether captured face samples should be cleared after a missed frame.
 * Multiple detected faces always force an immediate reset.
 */
export function shouldResetSamplesOnMiss(
  missCount: number,
  maxMisses = DEFAULT_MAX_MISSES,
  reason?: FaceFrameMissReason,
): boolean {
  if (reason === 'multiple_faces') {
    return true;
  }
  const threshold = Number.isFinite(maxMisses) && maxMisses > 0 ? maxMisses : DEFAULT_MAX_MISSES;
  return missCount >= threshold;
}

/**
 * Executes either direct web face verification or mobile-to-web reference bridging
 * without coupling async lifetime to UI phase transitions.
 */
export async function runVerificationPipeline(
  deps: VerificationPipelineDeps,
): Promise<VerificationPipelineResult> {
  if (!deps.isActive()) {
    return { status: 'cancelled' };
  }

  const emitError = (
    message: string,
    error: unknown,
    stage: 'error' | 'mismatch' = 'error',
  ) => {
    deps.onPhaseChange?.('error');
    deps.onStageChange?.(stage, message);
    deps.onError?.(message, error);
  };

  if (!deps.faceStatus.enrolled) {
    const message = 'Data wajah belum terdaftar. Lakukan pendaftaran wajah terlebih dahulu.';
    const error = new Error(message);
    emitError(message, error);
    return { status: 'error', message, error };
  }

  const hasWebModel = deps.faceStatus.models.includes('web_faceapi_128d');
  if (!hasWebModel && !deps.faceStatus.has_reference_photo) {
    const message =
      'Foto referensi wajah tidak tersedia untuk sinkronisasi web. Minta Owner atau HR mereset data wajah.';
    const error = new Error(message);
    emitError(message, error);
    return { status: 'error', message, error };
  }

  deps.onPhaseChange?.('verifying');

  try {
    if (hasWebModel) {
      deps.onStageChange?.('verifying_face', 'Mencocokkan identitas wajah...');
      const verifyResult = await deps.verifyFace(deps.probeDescriptor);
      if (!deps.isActive()) {
        return { status: 'cancelled' };
      }

      if (!verifyResult.matched) {
        const message = `Wajah tidak cocok dengan karyawan terdaftar (kemiripan ${Math.round(verifyResult.similarity_percent)}%). Absensi ditolak.`;
        emitError(message, undefined, 'mismatch');
        return {
          status: 'mismatch',
          similarityPercent: verifyResult.similarity_percent,
          distance: verifyResult.distance,
          threshold: verifyResult.threshold,
          message,
        };
      }

      deps.onPhaseChange?.('success');
      deps.onStageChange?.('verified', 'Verifikasi wajah berhasil.');
      deps.onVerified?.({
        descriptor: deps.probeDescriptor,
        similarityPercent: verifyResult.similarity_percent,
        distance: verifyResult.distance,
        threshold: verifyResult.threshold,
        bridged: false,
      });
      return {
        status: 'verified',
        bridged: false,
        similarityPercent: verifyResult.similarity_percent,
        distance: verifyResult.distance,
        threshold: verifyResult.threshold,
      };
    }

    const threshold = deps.bridgeThreshold ?? WEB_FACE_MATCH_THRESHOLD;
    const cached = deps.getCachedReferenceDescriptor?.() ?? null;
    let referenceDescriptor: number[];

    if (cached && cached.length > 0) {
      referenceDescriptor = cached;
    } else {
      deps.onStageChange?.('downloading_reference', 'Mengunduh foto referensi wajah...');
      const blob = await deps.fetchReferenceBlob();
      if (!deps.isActive()) {
        return { status: 'cancelled' };
      }

      deps.onStageChange?.('extracting_reference', 'Menganalisis foto referensi wajah...');
      referenceDescriptor = await deps.extractDescriptorFromBlob(blob);
      if (!deps.isActive()) {
        return { status: 'cancelled' };
      }

      if (referenceDescriptor.length === 0) {
        throw new Error(
          'Wajah pada foto referensi tidak dapat dideteksi ulang. Minta Owner atau HR mereset data wajah.',
        );
      }
      deps.setCachedReferenceDescriptor?.(referenceDescriptor);
    }

    deps.onStageChange?.('comparing_reference', 'Menyelaraskan profil wajah terdaftar...');
    const distance = deps.computeDistance(deps.probeDescriptor, referenceDescriptor);
    const similarityPercent = distanceToSimilarityPercent(distance);

    if (distance > threshold) {
      const message = `Wajah tidak cocok dengan data karyawan terdaftar (kemiripan ${similarityPercent}%). Absensi ditolak.`;
      emitError(message, undefined, 'mismatch');
      return {
        status: 'mismatch',
        similarityPercent,
        distance,
        threshold,
        message,
      };
    }

    deps.onStageChange?.('enrolling_bridge', 'Menyinkronkan data wajah untuk web...');
    await deps.enrollBridge({
      referenceDescriptor,
      probeDescriptor: deps.probeDescriptor,
      similarityPercent,
      distance,
    });
    if (!deps.isActive()) {
      return { status: 'cancelled' };
    }

    deps.onPhaseChange?.('success');
    deps.onStageChange?.('verified', 'Verifikasi wajah berhasil.');
    deps.onVerified?.({
      descriptor: deps.probeDescriptor,
      similarityPercent,
      distance,
      threshold,
      bridged: true,
    });
    return {
      status: 'verified',
      bridged: true,
      similarityPercent,
      distance,
      threshold,
    };
  } catch (error) {
    if (!deps.isActive()) {
      return { status: 'cancelled' };
    }
    const message = extractErrorMessage(error, 'Verifikasi wajah gagal. Silakan coba lagi.');
    emitError(message, error, 'error');
    return { status: 'error', message, error };
  }
}

/**
 * Persists multi-pose face enrollment samples after averaging descriptors and
 * optionally uploading the verification selfie.
 */
export async function runEnrollmentSavePipeline<TResult>(
  deps: EnrollmentSavePipelineDeps<TResult>,
): Promise<EnrollmentSavePipelineResult<TResult>> {
  if (!deps.isActive()) {
    return { status: 'cancelled' };
  }

  const emitError = (message: string, error: unknown) => {
    deps.onPhaseChange?.('error');
    deps.onStageChange?.('error', message);
    deps.onError?.(message, error);
  };

  if (deps.samples.length === 0) {
    const message = 'Sampel wajah belum lengkap. Silakan ulangi pemindaian.';
    const error = new Error(message);
    emitError(message, error);
    return { status: 'error', message, error };
  }

  deps.onPhaseChange?.('verifying');

  try {
    deps.onStageChange?.('preparing', 'Menyiapkan sampel wajah...');
    const averaged = deps.averageDescriptor(deps.samples);
    if (averaged.length === 0) {
      throw new Error('Gagal merata-ratakan sampel wajah. Silakan ulangi pemindaian.');
    }

    let selfieObjectKey = deps.selfieObjectKey;
    if (!selfieObjectKey) {
      if (!deps.uploadSelfie) {
        throw new Error('Foto verifikasi wajib tersedia untuk menyimpan data wajah.');
      }
      deps.onStageChange?.('uploading_selfie', 'Mengunggah foto verifikasi...');
      selfieObjectKey = await deps.uploadSelfie();
      if (!deps.isActive()) {
        return { status: 'cancelled' };
      }
    }

    deps.onStageChange?.('saving_enrollment', 'Menyimpan profil wajah 4 sudut ke akun...');
    const payload: EnrollmentFacePayload = {
      face_model: 'web_faceapi_128d',
      face_descriptor: averaged,
      face_samples: deps.samples,
      enrollment_poses: deps.poses,
      selfie_object_key: selfieObjectKey,
      ...(deps.replace !== undefined ? { replace: deps.replace } : {}),
    };
    const result = await deps.enrollFace(payload);
    if (!deps.isActive()) {
      return { status: 'cancelled' };
    }

    deps.onPhaseChange?.('success');
    deps.onStageChange?.('saved', 'Pendaftaran wajah berhasil disimpan.');
    deps.onSaved?.(result, averaged);
    return { status: 'saved', result, descriptor: averaged };
  } catch (error) {
    if (!deps.isActive()) {
      return { status: 'cancelled' };
    }
    const message = extractErrorMessage(error, 'Gagal menyimpan data wajah. Silakan coba lagi.');
    emitError(message, error);
    return { status: 'error', message, error };
  }
}
