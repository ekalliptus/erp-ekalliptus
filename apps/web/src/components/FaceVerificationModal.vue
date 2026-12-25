<script setup lang="ts">
import { AlertTriangle, CheckCircle2, Loader2, RefreshCw, ScanFace, X } from 'lucide-vue-next';
import { computed, nextTick, ref, useId, watch } from 'vue';
import { erpApi, uploadFileViaPresign, type FaceStatusResponse } from '../lib/api.ts';
import {
  analyzeVideoFaceFrame,
  averageDescriptors,
  euclideanDistance,
  extractWebDescriptorFromBlob,
  loadFaceModels,
} from '../lib/faceRecognition.ts';
import {
  WEB_FACE_MATCH_THRESHOLD,
  createScanSessionGuard,
  runEnrollmentSavePipeline,
  runVerificationPipeline,
  shouldResetSamplesOnMiss,
  type FaceFrameMissReason,
} from '../lib/faceScanController.ts';
import type { VerifiedFaceResult } from './faceVerificationTypes.ts';

type ScanPhase =
  | 'initializing'
  | 'scanning'
  | 'locking'
  | 'verifying'
  | 'mismatch'
  | 'error'
  | 'success';

type FrameTone = 'neutral' | 'accent' | 'danger';

const ENROLL_POSES = ['front', 'side_1', 'side_2', 'front_confirm'] as const;
const ENROLL_STEP_CHIPS = ['1. Lurus', '2. Kiri', '3. Kanan', '4. Selesai'] as const;
const SCAN_CADENCE_MS = 120;
const LOCK_CADENCE_MS = 100;
const MISS_TOLERANCE = 2;
const VIDEO_READY_TIMEOUT_MS = 4000;
const ENROLL_CONSISTENCY_THRESHOLD = 0.58;

const props = withDefaults(
  defineProps<{
    open: boolean;
    mode: 'clock_in' | 'clock_out' | 'enroll';
    employeeName: string;
    faceStatus: FaceStatusResponse | null | undefined;
    faceStatusLoading?: boolean;
    replace?: boolean;
    allowQrFallback?: boolean;
    busy?: boolean;
    busyText?: string | null;
    externalError?: string | null;
    onVerifiedFace?: (result: VerifiedFaceResult) => Promise<void> | void;
    onSubmitQr?: (token: string) => Promise<void> | void;
    onRetryFaceStatus?: () => Promise<void> | void;
  }>(),
  {
    faceStatusLoading: false,
    replace: false,
    allowQrFallback: false,
    busy: false,
    busyText: null,
    externalError: null,
  },
);

const emit = defineEmits<{
  close: [];
  enrolled: [];
}>();

const titleId = useId();
const qrInputId = useId();
const ovalMaskId = useId();
const dialogRef = ref<HTMLDivElement | null>(null);
const videoRef = ref<HTMLVideoElement | null>(null);

let streamRef: MediaStream | null = null;
let previousFocus: HTMLElement | null = null;

// Cached reference descriptor per modal open so retries avoid re-downloading
let cachedReferenceDescriptor: number[] | null = null;
// Verify frame buffer & transient miss counter
let readySamples: number[][] = [];
let missCount = 0;
// 4-step enrollment buffers
let enrollStep = 0;
let stepSamples: number[][] = [];
let poseSamples: number[][] = [];
let firstTurnSign: 1 | -1 | 0 = 0;
let capturedFrontFile: File | null = null;

const cameraReady = ref(false);
const modelsReady = ref(false);
const phase = ref<ScanPhase>('initializing');
const frameTone = ref<FrameTone>('neutral');
const stabilityCount = ref(0);
const enrollStepUi = ref(0);
const statusMsg = ref('Menyiapkan kamera dan model deteksi wajah...');
const mismatchMessage = ref<string | null>(null);
const cameraError = ref<string | null>(null);
const faceStatusError = ref<string | null>(null);
const retryingFaceStatus = ref(false);
const scanRunId = ref(0);
const qrToken = ref('');
const qrBusy = ref(false);
const qrError = ref<string | null>(null);

const isEnrollmentFlow = computed(
  () =>
    props.mode === 'enroll' ||
    (!props.faceStatusLoading && Boolean(props.faceStatus) && !props.faceStatus?.enrolled),
);

function resetEnrollmentState() {
  enrollStep = 0;
  stepSamples = [];
  poseSamples = [];
  firstTurnSign = 0;
  capturedFrontFile = null;
  enrollStepUi.value = 0;
}

function isEnrollmentYawValid(
  stepIdx: number,
  yawRatio: number,
  firstSign: 1 | -1 | 0,
): boolean {
  if (stepIdx === 0 || stepIdx === 3) {
    return Math.abs(yawRatio) <= 0.14;
  }
  if (stepIdx === 1) {
    return Math.abs(yawRatio) >= 0.16 && Math.abs(yawRatio) <= 0.58;
  }
  if (stepIdx === 2) {
    const oppYaw = yawRatio * -(firstSign || 1);
    return oppYaw >= 0.16 && Math.abs(yawRatio) <= 0.58;
  }
  return false;
}

function getEnrollmentPosePrompt(
  stepIdx: number,
  yawRatio: number,
  firstSign: 1 | -1 | 0,
): string {
  if (stepIdx === 0) return 'Tahap 1/4: Hadap lurus ke kamera';
  if (stepIdx === 3) return 'Tahap 4/4: Hadap lurus kembali untuk konfirmasi';
  if (stepIdx === 1) return 'Tahap 2/4: Tengok sedikit ke kiri lalu tahan';
  const sameSide = yawRatio * (firstSign || 1) > 0.12;
  return sameSide
    ? 'Tahap 3/4: Tengok ke sisi sebaliknya dari langkah sebelumnya'
    : 'Tahap 3/4: Tengok sedikit ke kanan lalu tahan';
}

function waitForVideoReady(
  video: HTMLVideoElement,
  timeoutMs = VIDEO_READY_TIMEOUT_MS,
  signal?: AbortSignal,
): Promise<void> {
  if (
    signal?.aborted ||
    (video.readyState >= 2 && video.videoWidth > 0 && video.videoHeight > 0)
  ) {
    return Promise.resolve();
  }

  return new Promise((resolve) => {
    let done = false;
    let timerId: number | null = null;
    const finish = () => {
      if (done) return;
      done = true;
      video.removeEventListener('loadedmetadata', onReady);
      video.removeEventListener('loadeddata', onReady);
      video.removeEventListener('canplay', onReady);
      signal?.removeEventListener('abort', finish);
      if (timerId !== null) window.clearTimeout(timerId);
      resolve();
    };
    const onReady = () => {
      if (video.readyState >= 2 && video.videoWidth > 0 && video.videoHeight > 0) {
        finish();
      }
    };
    video.addEventListener('loadedmetadata', onReady);
    video.addEventListener('loadeddata', onReady);
    video.addEventListener('canplay', onReady);
    signal?.addEventListener('abort', finish, { once: true });
    timerId = window.setTimeout(finish, timeoutMs);
  });
}

function stopStream() {
  if (streamRef) {
    for (const track of streamRef.getTracks()) {
      track.stop();
    }
    streamRef = null;
  }
  if (videoRef.value) {
    videoRef.value.srcObject = null;
  }
  cameraReady.value = false;
}

watch(
  () => props.open,
  (isOpen, _prev, onCleanup) => {
    if (!isOpen) {
      stopStream();
      return;
    }

    previousFocus = document.activeElement as HTMLElement | null;
    let cancelled = false;
    const videoWaitController = new AbortController();
    cachedReferenceDescriptor = null;
    readySamples = [];
    missCount = 0;
    resetEnrollmentState();
    cameraReady.value = false;
    modelsReady.value = false;
    phase.value = 'initializing';
    frameTone.value = 'neutral';
    stabilityCount.value = 0;
    statusMsg.value = 'Menyiapkan kamera dan model deteksi wajah...';
    mismatchMessage.value = null;
    cameraError.value = null;
    faceStatusError.value = null;
    retryingFaceStatus.value = false;
    qrToken.value = '';
    qrBusy.value = false;
    qrError.value = null;

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        emit('close');
      }
    };
    window.addEventListener('keydown', onKeyDown);

    const focusTimer = window.setTimeout(() => {
      dialogRef.value?.focus();
    }, 20);

    async function bootCameraAndModels() {
      if (typeof navigator === 'undefined' || !navigator.mediaDevices?.getUserMedia) {
        if (!cancelled) {
          cameraError.value =
            'Kamera webcam tidak tersedia di browser ini. Gunakan QR kantor jika diizinkan.';
          phase.value = 'error';
        }
        return;
      }

      try {
        const [stream] = await Promise.all([
          navigator.mediaDevices.getUserMedia({
            video: { facingMode: 'user', width: { ideal: 640 }, height: { ideal: 480 } },
            audio: false,
          }),
          loadFaceModels(),
        ]);

        if (cancelled) {
          for (const track of stream.getTracks()) {
            track.stop();
          }
          return;
        }

        streamRef = stream;
        await nextTick();
        if (cancelled) {
          stopStream();
          return;
        }
        if (videoRef.value) {
          videoRef.value.srcObject = stream;
          await videoRef.value.play().catch(() => null);
          await waitForVideoReady(
            videoRef.value,
            VIDEO_READY_TIMEOUT_MS,
            videoWaitController.signal,
          );
        }
        if (cancelled) {
          stopStream();
          return;
        }
        cameraReady.value = true;
        modelsReady.value = true;
      } catch (err) {
        if (!cancelled) {
          const msg = err instanceof Error ? err.message : 'Izin kamera atau model ditolak';
          cameraError.value = `Gagal menyiapkan pemindai wajah (${msg}).`;
          phase.value = 'error';
        }
      }
    }

    void bootCameraAndModels();

    onCleanup(() => {
      cancelled = true;
      videoWaitController.abort();
      cachedReferenceDescriptor = null;
      window.clearTimeout(focusTimer);
      window.removeEventListener('keydown', onKeyDown);
      stopStream();
      previousFocus?.focus();
      previousFocus = null;
    });
  },
  { immediate: true },
);

watch(
  [
    () => props.open,
    cameraReady,
    modelsReady,
    scanRunId,
    () => props.mode !== 'enroll' && Boolean(props.faceStatusLoading),
    () => props.mode !== 'enroll' && Boolean(props.faceStatus),
  ],
  (
    [isOpen, isCamReady, areModelsReady, _runId, isFaceStatusLoading, hasFaceStatus],
    _prev,
    onCleanup,
  ) => {
    if (!isOpen || !isCamReady || !areModelsReady) return;

    if (props.mode !== 'enroll' && isFaceStatusLoading) {
      faceStatusError.value = null;
      phase.value = 'initializing';
      frameTone.value = 'neutral';
      statusMsg.value = 'Memeriksa status profil wajah terdaftar...';
      return;
    }

    if (props.mode !== 'enroll' && !hasFaceStatus) {
      phase.value = 'error';
      frameTone.value = 'danger';
      faceStatusError.value = props.onRetryFaceStatus
        ? 'Status profil wajah belum dapat dimuat dari server. Coba muat ulang atau gunakan QR kantor.'
        : 'Status profil wajah belum dapat dimuat dari server. Tutup lalu coba lagi atau gunakan QR kantor.';
      statusMsg.value = 'Status profil wajah belum tersedia';
      return;
    }

    faceStatusError.value = null;
    const guard = createScanSessionGuard();
    const sessionToken = guard.begin();
    const isActive = () => guard.isActive(sessionToken);
    let timerId: number | null = null;
    let autoCloseTimer: number | null = null;

    readySamples = [];
    stepSamples = [];
    missCount = 0;
    stabilityCount.value = 0;
    frameTone.value = 'neutral';
    phase.value = 'scanning';
    statusMsg.value =
      props.mode === 'enroll' || !props.faceStatus?.enrolled
        ? `Tahap ${enrollStep + 1}/4: Hadap lurus ke dalam bingkai oval`
        : 'Arahkan wajah Anda ke dalam bingkai oval';

    function scheduleNextTick(delayMs: number) {
      if (!isActive()) return;
      timerId = window.setTimeout(() => void tick(), delayMs);
    }

    function applyTransientMiss(message: string, reason?: FaceFrameMissReason) {
      if (reason === 'multiple_faces') {
        missCount = 0;
        if (shouldResetSamplesOnMiss(0, MISS_TOLERANCE, 'multiple_faces')) {
          readySamples = [];
          stepSamples = [];
          stabilityCount.value = 0;
          phase.value = 'scanning';
          frameTone.value = 'danger';
        }
        statusMsg.value = message;
        scheduleNextTick(SCAN_CADENCE_MS);
        return;
      }

      missCount += 1;
      if (shouldResetSamplesOnMiss(missCount, MISS_TOLERANCE, reason)) {
        readySamples = [];
        stepSamples = [];
        stabilityCount.value = 0;
        phase.value = 'scanning';
        frameTone.value = 'neutral';
      }
      statusMsg.value = message;
      scheduleNextTick(SCAN_CADENCE_MS);
    }

    async function captureCanvasJpeg(video: HTMLVideoElement): Promise<File> {
      const vw = video.videoWidth;
      const vh = video.videoHeight;
      if (vw <= 0 || vh <= 0) {
        throw new Error('Frame kamera belum siap. Tunggu sebentar lalu coba lagi.');
      }
      const scale = Math.min(1, 720 / Math.max(vw, vh));
      const w = Math.max(1, Math.round(vw * scale));
      const h = Math.max(1, Math.round(vh * scale));
      const canvas = document.createElement('canvas');
      canvas.width = w;
      canvas.height = h;
      const ctx = canvas.getContext('2d');
      if (!ctx) throw new Error('Gagal memproses frame gambar dari kamera.');
      ctx.drawImage(video, 0, 0, w, h);
      const blob = await new Promise<Blob | null>((resolve) =>
        canvas.toBlob((b) => resolve(b), 'image/jpeg', 0.88),
      );
      if (!blob) throw new Error('Gagal menangkap foto wajah dari kamera.');
      return new File([blob], `face-web-${Date.now()}.jpg`, { type: 'image/jpeg' });
    }

    async function handleEnrollmentTick(
      video: HTMLVideoElement,
      descriptor: number[],
      yawRatio: number,
    ): Promise<'continue' | 'done'> {
      const stepIdx = enrollStep;
      const firstSign = firstTurnSign;

      if (!isEnrollmentYawValid(stepIdx, yawRatio, firstSign)) {
        missCount += 1;
        if (shouldResetSamplesOnMiss(missCount, MISS_TOLERANCE)) {
          stepSamples = [];
          stabilityCount.value = 0;
          phase.value = 'scanning';
          frameTone.value = 'neutral';
        }
        statusMsg.value = getEnrollmentPosePrompt(stepIdx, yawRatio, firstSign);
        return 'continue';
      }
      missCount = 0;

      const nextBuf = [...stepSamples, descriptor].slice(-2);
      stepSamples = nextBuf;
      stabilityCount.value = nextBuf.length;

      if (nextBuf.length < 2) {
        phase.value = 'locking';
        frameTone.value = 'accent';
        statusMsg.value = `Tahap ${stepIdx + 1}/4: Tahan posisi... (${nextBuf.length}/2)`;
        return 'continue';
      }

      const poseAvg = averageDescriptors(nextBuf);
      stepSamples = [];

      if (stepIdx === 0) {
        capturedFrontFile = await captureCanvasJpeg(video);
        if (!isActive()) return 'done';
        poseSamples = [poseAvg];
        enrollStep = 1;
        enrollStepUi.value = 1;
        stabilityCount.value = 0;
        phase.value = 'scanning';
        frameTone.value = 'accent';
        statusMsg.value = 'Bagus! Tahap 2/4: Tengok sedikit ke kiri';
        return 'continue';
      }

      if (stepIdx === 1) {
        firstTurnSign = yawRatio >= 0 ? 1 : -1;
        poseSamples = [...poseSamples, poseAvg];
        enrollStep = 2;
        enrollStepUi.value = 2;
        stabilityCount.value = 0;
        phase.value = 'scanning';
        frameTone.value = 'accent';
        statusMsg.value = 'Bagus! Tahap 3/4: Tengok sedikit ke kanan';
        return 'continue';
      }

      if (stepIdx === 2) {
        poseSamples = [...poseSamples, poseAvg];
        enrollStep = 3;
        enrollStepUi.value = 3;
        stabilityCount.value = 0;
        phase.value = 'scanning';
        frameTone.value = 'accent';
        statusMsg.value = 'Bagus! Tahap 4/4: Hadap lurus kembali';
        return 'continue';
      }

      const step0 = poseSamples[0];
      if (!step0 || euclideanDistance(step0, poseAvg) > ENROLL_CONSISTENCY_THRESHOLD) {
        resetEnrollmentState();
        stabilityCount.value = 0;
        phase.value = 'scanning';
        frameTone.value = 'danger';
        statusMsg.value = 'Wajah tidak konsisten, ulangi Tahap 1/4: Hadap lurus';
        return 'continue';
      }

      const allPoses = [...poseSamples, poseAvg];
      const centroid = averageDescriptors(allPoses);
      const isReplace =
        props.replace || Boolean(props.faceStatus?.enrolled && props.mode === 'enroll');

      phase.value = 'verifying';
      frameTone.value = 'accent';
      enrollStepUi.value = 4;
      statusMsg.value = 'Menyiapkan foto profil wajah...';

      let uploadedSelfieKey = '';
      const saveOutcome = await runEnrollmentSavePipeline({
        isActive,
        samples: allPoses,
        poses: [...ENROLL_POSES],
        replace: isReplace || undefined,
        averageDescriptor: averageDescriptors,
        uploadSelfie: async () => {
          const file = capturedFrontFile ?? (await captureCanvasJpeg(video));
          if (!isActive()) {
            throw new Error('Pemindaian dibatalkan.');
          }
          uploadedSelfieKey = await uploadFileViaPresign('selfie', file);
          return uploadedSelfieKey;
        },
        enrollFace: (payload) => erpApi.attendance.enrollFace(payload),
        onPhaseChange: (nextPhase) => {
          if (!isActive()) return;
          if (nextPhase === 'verifying') {
            phase.value = 'verifying';
            frameTone.value = 'accent';
          }
        },
        onStageChange: (_stage, message) => {
          if (isActive()) statusMsg.value = message;
        },
      });
      if (!isActive() || saveOutcome.status === 'cancelled') return 'done';

      if (saveOutcome.status === 'error') {
        phase.value = 'error';
        frameTone.value = 'danger';
        mismatchMessage.value = saveOutcome.message;
        statusMsg.value = 'Gagal menyimpan data wajah';
        return 'done';
      }

      cachedReferenceDescriptor = null;
      emit('enrolled');

      if (props.mode === 'enroll') {
        phase.value = 'success';
        statusMsg.value = 'Wajah 4 sudut berhasil didaftarkan untuk akun Anda.';
        autoCloseTimer = window.setTimeout(() => {
          if (isActive()) emit('close');
        }, 900);
        return 'done';
      }

      statusMsg.value = 'Wajah terdaftar (100%). Mengirim absensi...';
      await props.onVerifiedFace?.({
        selfieKey: uploadedSelfieKey,
        descriptor: centroid,
        model: 'web_faceapi_128d',
        similarityPercent: 100,
      });
      if (!isActive()) return 'done';
      phase.value = 'success';
      statusMsg.value = 'Wajah terdaftar dan absensi terkirim.';
      return 'done';
    }

    async function tick() {
      if (!isActive()) return;
      const video = videoRef.value;
      if (!video) return;
      if (video.readyState < 2 || video.videoWidth === 0 || video.videoHeight === 0) {
        scheduleNextTick(LOCK_CADENCE_MS);
        return;
      }

      try {
        const currentStatus = props.faceStatus;
        const currentMode = props.mode;
        if (currentMode !== 'enroll' && !currentStatus) return;

        const shouldEnroll = currentMode === 'enroll' || !currentStatus?.enrolled;
        const frame = await analyzeVideoFaceFrame(
          video,
          shouldEnroll
            ? {
                shouldComputeDescriptor: ({ yawRatio }) =>
                  isEnrollmentYawValid(enrollStep, yawRatio, firstTurnSign),
              }
            : undefined,
        );
        if (!isActive()) return;

        if (frame.status === 'no_face') {
          applyTransientMiss(
            shouldEnroll
              ? `Tahap ${enrollStep + 1}/4: Arahkan wajah ke bingkai oval`
              : 'Arahkan wajah Anda ke dalam bingkai oval',
            'no_face',
          );
          return;
        }
        if (frame.status === 'multiple_faces') {
          applyTransientMiss('Hanya 1 wajah yang diizinkan di depan kamera', 'multiple_faces');
          return;
        }
        if (frame.status === 'too_far') {
          applyTransientMiss('Dekatkan wajah sedikit ke kamera', 'too_far');
          return;
        }
        if (frame.status === 'off_center') {
          applyTransientMiss('Posisikan wajah tepat di tengah bingkai oval', 'off_center');
          return;
        }
        if (frame.status === 'pose_only') {
          applyTransientMiss(
            getEnrollmentPosePrompt(enrollStep, frame.yawRatio, firstTurnSign),
            'off_center',
          );
          return;
        }

        if (shouldEnroll) {
          const outcome = await handleEnrollmentTick(video, frame.descriptor, frame.yawRatio);
          if (outcome === 'continue' && isActive()) {
            scheduleNextTick(phase.value === 'locking' ? LOCK_CADENCE_MS : SCAN_CADENCE_MS);
          }
          return;
        }

        missCount = 0;
        const samples = [...readySamples, frame.descriptor].slice(-2);
        readySamples = samples;
        stabilityCount.value = samples.length;

        if (samples.length < 2) {
          phase.value = 'locking';
          frameTone.value = 'accent';
          statusMsg.value = `Tahan posisi... mengunci wajah (${samples.length}/2)`;
          scheduleNextTick(LOCK_CADENCE_MS);
          return;
        }

        phase.value = 'verifying';
        frameTone.value = 'accent';
        statusMsg.value = 'Menyiapkan verifikasi wajah...';

        const probeDescriptor = averageDescriptors(samples);
        let bridgeSelfieKey = '';

        const outcome = await runVerificationPipeline({
          isActive,
          faceStatus: currentStatus!,
          probeDescriptor,
          bridgeThreshold: WEB_FACE_MATCH_THRESHOLD,
          getCachedReferenceDescriptor: () => cachedReferenceDescriptor,
          setCachedReferenceDescriptor: (descriptor) => {
            cachedReferenceDescriptor = descriptor;
          },
          computeDistance: euclideanDistance,
          verifyFace: (descriptor) =>
            erpApi.attendance.verifyFace('web_faceapi_128d', descriptor),
          fetchReferenceBlob: () => erpApi.attendance.fetchFaceReferenceBlob(),
          extractDescriptorFromBlob: (blob) => extractWebDescriptorFromBlob(blob),
          enrollBridge: async (ctx) => {
            const file = await captureCanvasJpeg(video);
            if (!isActive()) {
              throw new Error('Pemindaian dibatalkan.');
            }
            bridgeSelfieKey = await uploadFileViaPresign('selfie', file);
            if (!isActive()) {
              throw new Error('Pemindaian dibatalkan.');
            }
            await erpApi.attendance.enrollFace({
              face_model: 'web_faceapi_128d',
              face_descriptor: ctx.referenceDescriptor,
              selfie_object_key: bridgeSelfieKey,
              derived_from_reference: true,
            });
            if (!isActive()) {
              throw new Error('Pemindaian dibatalkan.');
            }
            cachedReferenceDescriptor = null;
            emit('enrolled');
          },
          onPhaseChange: (nextPhase) => {
            if (!isActive()) return;
            if (nextPhase === 'verifying') {
              phase.value = 'verifying';
              frameTone.value = 'accent';
            }
          },
          onStageChange: (_stage, message) => {
            if (isActive()) statusMsg.value = message;
          },
        });
        if (!isActive() || outcome.status === 'cancelled') return;

        if (outcome.status === 'mismatch') {
          phase.value = 'mismatch';
          frameTone.value = 'danger';
          mismatchMessage.value = outcome.message;
          statusMsg.value = 'Verifikasi wajah gagal';
          return;
        }

        if (outcome.status === 'error') {
          phase.value = 'error';
          frameTone.value = 'danger';
          mismatchMessage.value = outcome.message;
          statusMsg.value = 'Gagal memverifikasi wajah';
          return;
        }

        let selfieKey = bridgeSelfieKey;
        if (!outcome.bridged) {
          statusMsg.value = `Wajah cocok (${outcome.similarityPercent}%). Mengunggah foto...`;
          const file = await captureCanvasJpeg(video);
          if (!isActive()) return;
          selfieKey = await uploadFileViaPresign('selfie', file);
          if (!isActive()) return;
        }

        statusMsg.value = `Wajah cocok (${outcome.similarityPercent}%). Mengirim absensi...`;
        await props.onVerifiedFace?.({
          selfieKey,
          descriptor: probeDescriptor,
          model: 'web_faceapi_128d',
          similarityPercent: outcome.similarityPercent,
        });
        if (!isActive()) return;

        phase.value = 'success';
        statusMsg.value = `Wajah cocok (${outcome.similarityPercent}%). Absensi terkirim.`;
      } catch (err) {
        if (!isActive()) return;
        phase.value = 'error';
        frameTone.value = 'danger';
        mismatchMessage.value = err instanceof Error ? err.message : 'Verifikasi wajah gagal.';
        statusMsg.value = isEnrollmentFlow.value
          ? 'Gagal menyimpan data wajah'
          : 'Gagal memverifikasi wajah';
      }
    }

    scheduleNextTick(LOCK_CADENCE_MS);
    onCleanup(() => {
      guard.invalidate();
      if (timerId !== null) window.clearTimeout(timerId);
      if (autoCloseTimer !== null) window.clearTimeout(autoCloseTimer);
    });
  },
  { immediate: true },
);

function handleRetryScan() {
  readySamples = [];
  missCount = 0;
  resetEnrollmentState();
  stabilityCount.value = 0;
  mismatchMessage.value = null;
  frameTone.value = 'neutral';
  phase.value = 'scanning';
  statusMsg.value = isEnrollmentFlow.value
    ? 'Tahap 1/4: Hadap lurus ke dalam bingkai oval'
    : 'Arahkan wajah Anda ke dalam bingkai oval';
  scanRunId.value += 1;
}

async function handleRetryFaceStatus() {
  if (!props.onRetryFaceStatus || retryingFaceStatus.value || props.faceStatusLoading) return;
  retryingFaceStatus.value = true;
  faceStatusError.value = null;
  phase.value = 'initializing';
  frameTone.value = 'neutral';
  statusMsg.value = 'Memeriksa ulang status profil wajah terdaftar...';
  try {
    await props.onRetryFaceStatus();
    await nextTick();
    if (props.open && props.mode !== 'enroll' && !props.faceStatus && !props.faceStatusLoading) {
      phase.value = 'error';
      frameTone.value = 'danger';
      faceStatusError.value =
        'Status profil wajah belum dapat dimuat dari server. Coba muat ulang atau gunakan QR kantor.';
      statusMsg.value = 'Status profil wajah belum tersedia';
    }
  } catch {
    if (props.open && props.mode !== 'enroll' && !props.faceStatus) {
      phase.value = 'error';
      frameTone.value = 'danger';
      faceStatusError.value =
        'Status profil wajah belum dapat dimuat dari server. Coba muat ulang atau gunakan QR kantor.';
      statusMsg.value = 'Status profil wajah belum tersedia';
    }
  } finally {
    retryingFaceStatus.value = false;
  }
}

async function handleQrSubmit() {
  if (!props.onSubmitQr) return;
  const trimmed = qrToken.value.trim();
  if (trimmed.length < 3) {
    qrError.value = 'Masukkan token QR kantor minimal 3 karakter.';
    return;
  }
  qrError.value = null;
  qrBusy.value = true;
  try {
    await props.onSubmitQr(trimmed);
  } catch (err) {
    qrError.value = err instanceof Error ? err.message : 'Verifikasi QR gagal.';
  } finally {
    qrBusy.value = false;
  }
}

const ovalStroke = computed(() =>
  frameTone.value === 'danger'
    ? '#EF4444'
    : frameTone.value === 'accent'
      ? '#10B981'
      : '#E2E8F0',
);

const titleText = computed(() =>
  props.mode === 'enroll'
    ? props.replace
      ? 'Perbarui Data Wajah'
      : 'Daftarkan Wajah Karyawan'
    : props.mode === 'clock_out'
      ? 'Scan Wajah Absen Pulang'
      : 'Scan Wajah Absen Masuk',
);

const subtitleText = computed(() =>
  isEnrollmentFlow.value
    ? `Pendaftaran 4 sudut wajah untuk ${props.employeeName} agar verifikasi akurat di berbagai sudut & cahaya.`
    : `Deteksi wajah otomatis untuk ${props.employeeName}. Jika wajah berbeda dari data terdaftar, absensi akan ditolak.`,
);
</script>

<template>
  <div v-if="open" class="fixed inset-0 z-50 flex items-center justify-center p-4">
    <div class="fixed inset-0 bg-black/65" aria-hidden="true" @click="emit('close')" />
    <div
      ref="dialogRef"
      role="dialog"
      aria-modal="true"
      :aria-labelledby="titleId"
      tabindex="-1"
      class="relative z-10 max-h-[92vh] w-full max-w-md space-y-4 overflow-y-auto rounded-xl border border-border bg-surface p-5 text-text-primary shadow-xl outline-none"
    >
      <div class="flex items-start justify-between gap-3 border-b border-border pb-3">
        <div class="flex min-w-0 items-start gap-2.5">
          <div
            class="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-accent-soft text-[#115E59] dark:text-[#34D399]"
          >
            <ScanFace class="h-5 w-5" aria-hidden="true" />
          </div>
          <div class="min-w-0">
            <h3 :id="titleId" class="font-display text-base font-bold text-text-primary">
              {{ titleText }}
            </h3>
            <p class="mt-0.5 text-xs text-text-secondary">{{ subtitleText }}</p>
          </div>
        </div>
        <button
          type="button"
          aria-label="Tutup pemindai wajah"
          class="inline-flex h-11 w-11 shrink-0 cursor-pointer items-center justify-center rounded-md border border-border bg-surface-subtle text-text-primary hover:border-border-strong sm:h-8 sm:w-8"
          @click="emit('close')"
        >
          <X class="h-4 w-4" aria-hidden="true" />
        </button>
      </div>

      <div
        v-if="isEnrollmentFlow"
        class="grid grid-cols-4 gap-1.5"
        aria-label="Tahapan pendaftaran wajah"
      >
        <div
          v-for="(label, idx) in ENROLL_STEP_CHIPS"
          :key="label"
          class="rounded-md border px-1.5 py-1.5 text-center text-[11px] font-semibold transition-colors"
          :class="
            idx < enrollStepUi
              ? 'border-[#10B981] bg-[#065F46] text-white'
              : idx === enrollStepUi
                ? 'border-accent bg-accent text-on-accent'
                : 'border-border bg-surface-subtle text-text-secondary'
          "
        >
          {{ label }}
        </div>
      </div>

      <div
        v-if="cameraError || faceStatusError"
        role="alert"
        class="flex items-start gap-2.5 rounded-lg border border-[#FECACA] bg-danger-soft px-3.5 py-2.5 text-xs font-medium text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
      >
        <AlertTriangle class="mt-0.5 h-4 w-4 shrink-0" aria-hidden="true" />
        <div class="flex-1 space-y-2">
          <p>{{ cameraError || faceStatusError }}</p>
          <button
            v-if="!cameraError && faceStatusError && onRetryFaceStatus"
            type="button"
            :disabled="retryingFaceStatus || faceStatusLoading"
            class="inline-flex min-h-11 cursor-pointer items-center gap-1.5 rounded-md border border-[#FCA5A5] bg-surface px-2.5 py-1 text-xs font-semibold text-[#991B1B] hover:bg-surface-subtle disabled:cursor-not-allowed disabled:opacity-60 dark:border-[#991B1D] dark:text-[#FCA5A5] sm:min-h-0"
            @click="() => void handleRetryFaceStatus()"
          >
            <RefreshCw
              class="h-3.5 w-3.5"
              :class="retryingFaceStatus || faceStatusLoading ? 'animate-spin' : ''"
              aria-hidden="true"
            />
            {{ retryingFaceStatus || faceStatusLoading ? 'Memuat Ulang...' : 'Coba Muat Ulang' }}
          </button>
        </div>
      </div>

      <div
        v-if="mismatchMessage || externalError"
        role="alert"
        class="flex items-start gap-2.5 rounded-lg border border-[#FECACA] bg-danger-soft px-3.5 py-2.5 text-xs font-medium text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
      >
        <AlertTriangle class="mt-0.5 h-4 w-4 shrink-0" aria-hidden="true" />
        <div class="flex-1 space-y-2">
          <p>{{ mismatchMessage || externalError }}</p>
          <button
            type="button"
            class="inline-flex min-h-11 cursor-pointer items-center gap-1.5 rounded-md border border-[#FCA5A5] bg-surface px-2.5 py-1 text-xs font-semibold text-[#991B1B] hover:bg-surface-subtle dark:border-[#991B1B] dark:text-[#FCA5A5] sm:min-h-0"
            @click="handleRetryScan"
          >
            <RefreshCw class="h-3.5 w-3.5" aria-hidden="true" />
            Scan Ulang Wajah
          </button>
        </div>
      </div>

      <div class="relative aspect-[4/3] w-full overflow-hidden rounded-xl border border-border bg-black">
        <video
          ref="videoRef"
          autoplay
          playsinline
          muted
          class="h-full w-full scale-x-[-1] object-cover transition-opacity"
          :class="cameraReady ? 'opacity-100' : 'opacity-30'"
        />

        <svg
          viewBox="0 0 400 300"
          class="pointer-events-none absolute inset-0 h-full w-full"
          aria-hidden="true"
        >
          <defs>
            <mask :id="ovalMaskId">
              <rect width="400" height="300" fill="white" />
              <ellipse cx="200" cy="145" rx="92" ry="118" fill="black" />
            </mask>
          </defs>
          <rect
            width="400"
            height="300"
            fill="rgba(15, 23, 42, 0.45)"
            :mask="`url(#${ovalMaskId})`"
          />
          <ellipse
            cx="200"
            cy="145"
            rx="92"
            ry="118"
            fill="none"
            :stroke="ovalStroke"
            stroke-width="3.5"
            :stroke-dasharray="phase === 'scanning' ? '8 6' : undefined"
          />
        </svg>

        <div class="pointer-events-none absolute inset-x-3 bottom-3 flex flex-col items-center gap-1.5">
          <div
            v-if="phase === 'locking' || phase === 'verifying' || phase === 'success'"
            class="flex items-center gap-1.5"
            aria-hidden="true"
          >
            <span
              v-for="step in [1, 2]"
              :key="step"
              class="h-1.5 w-8 rounded-full"
              :class="
                stabilityCount >= step || phase === 'success' ? 'bg-[#10B981]' : 'bg-white/40'
              "
            />
          </div>
          <div
            class="inline-flex max-w-[92%] items-center gap-1.5 rounded-full bg-black/75 px-3 py-1.5 text-center text-xs font-semibold leading-snug text-white"
          >
            <Loader2
              v-if="phase === 'initializing' || phase === 'verifying' || busy"
              class="h-3.5 w-3.5 shrink-0 animate-spin text-[#34D399]"
              aria-hidden="true"
            />
            <CheckCircle2
              v-else-if="phase === 'success'"
              class="h-3.5 w-3.5 shrink-0 text-[#34D399]"
              aria-hidden="true"
            />
            <span class="min-w-0 break-words">{{ busy && busyText ? busyText : statusMsg }}</span>
          </div>
        </div>
      </div>

      <p class="text-[11px] leading-relaxed text-text-secondary">
        Kamera mendeteksi wajah secara otomatis tanpa perlu menekan tombol foto. Pastikan
        pencahayaan cukup dan hanya ada wajah Anda di depan kamera.
      </p>

      <div
        v-if="allowQrFallback && mode !== 'enroll' && onSubmitQr"
        class="space-y-2 border-t border-border pt-3"
      >
        <label :for="qrInputId" class="block text-xs font-semibold text-text-secondary">
          Alternatif Resmi: Masukkan Token QR Kantor
        </label>
        <p v-if="qrError" class="text-xs font-medium text-[#991B1B] dark:text-[#FCA5A5]">
          {{ qrError }}
        </p>
        <div class="flex items-center gap-2">
          <input
            :id="qrInputId"
            v-model="qrToken"
            placeholder="Token QR kantor..."
            class="h-11 flex-1 rounded-md border border-border-strong bg-surface px-3 text-xs sm:h-9"
          />
          <button
            type="button"
            :disabled="qrBusy || busy"
            class="h-11 cursor-pointer rounded-md border border-border-strong bg-surface-subtle px-3 text-xs font-semibold text-text-primary hover:border-accent disabled:opacity-50 sm:h-9"
            @click="() => void handleQrSubmit()"
          >
            {{ qrBusy ? 'Mengirim...' : 'Gunakan QR' }}
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
