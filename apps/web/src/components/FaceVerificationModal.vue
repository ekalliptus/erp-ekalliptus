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

const props = withDefaults(
  defineProps<{
    open: boolean;
    mode: 'clock_in' | 'clock_out' | 'enroll';
    employeeName: string;
    faceStatus: FaceStatusResponse | null | undefined;
    replace?: boolean;
    allowQrFallback?: boolean;
    busy?: boolean;
    busyText?: string | null;
    externalError?: string | null;
    onVerifiedFace?: (result: VerifiedFaceResult) => Promise<void> | void;
    onSubmitQr?: (token: string) => Promise<void> | void;
  }>(),
  {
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

// Verify frame buffer
let readySamples: number[][] = [];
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
const scanRunId = ref(0);
const qrToken = ref('');
const qrBusy = ref(false);
const qrError = ref<string | null>(null);

const isEnrollmentFlow = computed(() => !props.faceStatus?.enrolled || props.mode === 'enroll');

function resetEnrollmentState() {
  enrollStep = 0;
  stepSamples = [];
  poseSamples = [];
  firstTurnSign = 0;
  capturedFrontFile = null;
  enrollStepUi.value = 0;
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
    readySamples = [];
    resetEnrollmentState();
    cameraReady.value = false;
    modelsReady.value = false;
    phase.value = 'initializing';
    frameTone.value = 'neutral';
    stabilityCount.value = 0;
    statusMsg.value = 'Menyiapkan kamera dan model deteksi wajah...';
    mismatchMessage.value = null;
    cameraError.value = null;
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
        if (videoRef.value) {
          videoRef.value.srcObject = stream;
          await videoRef.value.play().catch(() => null);
        }
        cameraReady.value = true;
        modelsReady.value = true;
        phase.value = 'scanning';
        statusMsg.value =
          !props.faceStatus?.enrolled || props.mode === 'enroll'
            ? 'Tahap 1/4: Hadap lurus ke dalam bingkai oval'
            : 'Arahkan wajah Anda ke dalam bingkai oval';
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
  [() => props.open, cameraReady, modelsReady, phase, scanRunId],
  ([isOpen, isCamReady, areModelsReady, currentPhase], _prev, onCleanup) => {
    if (!isOpen || !isCamReady || !areModelsReady) return;
    if (currentPhase !== 'scanning' && currentPhase !== 'locking') return;

    let cancelled = false;
    let timerId: number | null = null;
    let autoCloseTimer: number | null = null;

    async function captureCanvasJpeg(video: HTMLVideoElement): Promise<File> {
      const vw = video.videoWidth || 640;
      const vh = video.videoHeight || 480;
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

      if (stepIdx === 0 || stepIdx === 3) {
        if (Math.abs(yawRatio) > 0.14) {
          stepSamples = [];
          stabilityCount.value = 0;
          phase.value = 'scanning';
          frameTone.value = 'neutral';
          statusMsg.value =
            stepIdx === 0
              ? 'Tahap 1/4: Hadap lurus ke kamera'
              : 'Tahap 4/4: Hadap lurus kembali untuk konfirmasi';
          return 'continue';
        }
      } else if (stepIdx === 1) {
        if (Math.abs(yawRatio) < 0.16 || Math.abs(yawRatio) > 0.58) {
          stepSamples = [];
          stabilityCount.value = 0;
          phase.value = 'scanning';
          frameTone.value = 'neutral';
          statusMsg.value = 'Tahap 2/4: Tengok sedikit ke kiri lalu tahan';
          return 'continue';
        }
      } else if (stepIdx === 2) {
        const oppYaw = yawRatio * -(firstSign || 1);
        if (oppYaw < 0.16 || Math.abs(yawRatio) > 0.58) {
          stepSamples = [];
          stabilityCount.value = 0;
          phase.value = 'scanning';
          frameTone.value = 'neutral';
          const sameSide = yawRatio * (firstSign || 1) > 0.12;
          statusMsg.value = sameSide
            ? 'Tahap 3/4: Tengok ke sisi sebaliknya dari langkah sebelumnya'
            : 'Tahap 3/4: Tengok sedikit ke kanan lalu tahan';
          return 'continue';
        }
      }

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
        if (cancelled) return 'done';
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
      if (!step0 || euclideanDistance(step0, poseAvg) > 0.58) {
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
      statusMsg.value = 'Menyimpan profil wajah 4 sudut ke akun...';

      const file = capturedFrontFile ?? (await captureCanvasJpeg(video));
      if (cancelled) return 'done';
      const selfieKey = await uploadFileViaPresign('selfie', file);
      if (cancelled) return 'done';
      await erpApi.attendance.enrollFace({
        face_model: 'web_faceapi_128d',
        face_descriptor: centroid,
        face_samples: allPoses,
        enrollment_poses: [...ENROLL_POSES],
        selfie_object_key: selfieKey,
        replace: isReplace || undefined,
      });
      if (cancelled) return 'done';
      emit('enrolled');

      if (props.mode === 'enroll') {
        phase.value = 'success';
        statusMsg.value = 'Wajah 4 sudut berhasil didaftarkan untuk akun Anda.';
        autoCloseTimer = window.setTimeout(() => {
          if (!cancelled) emit('close');
        }, 900);
        return 'done';
      }

      phase.value = 'success';
      statusMsg.value = 'Wajah terdaftar (100%). Mengirim absensi...';
      await props.onVerifiedFace?.({
        selfieKey,
        descriptor: centroid,
        model: 'web_faceapi_128d',
        similarityPercent: 100,
      });
      return 'done';
    }

    async function tick() {
      if (cancelled) return;
      const video = videoRef.value;
      if (!video) return;

      try {
        const frame = await analyzeVideoFaceFrame(video);
        if (cancelled) return;

        if (frame.status === 'no_face') {
          readySamples = [];
          stepSamples = [];
          stabilityCount.value = 0;
          phase.value = 'scanning';
          frameTone.value = 'neutral';
          statusMsg.value =
            !props.faceStatus?.enrolled || props.mode === 'enroll'
              ? `Tahap ${enrollStep + 1}/4: Arahkan wajah ke bingkai oval`
              : 'Arahkan wajah Anda ke dalam bingkai oval';
          timerId = window.setTimeout(() => void tick(), 200);
          return;
        }
        if (frame.status === 'multiple_faces') {
          readySamples = [];
          stepSamples = [];
          stabilityCount.value = 0;
          phase.value = 'scanning';
          frameTone.value = 'danger';
          statusMsg.value = 'Hanya 1 wajah yang diizinkan di depan kamera';
          timerId = window.setTimeout(() => void tick(), 230);
          return;
        }
        if (frame.status === 'too_far') {
          readySamples = [];
          stepSamples = [];
          stabilityCount.value = 0;
          phase.value = 'scanning';
          frameTone.value = 'neutral';
          statusMsg.value = 'Dekatkan wajah sedikit ke kamera';
          timerId = window.setTimeout(() => void tick(), 200);
          return;
        }
        if (frame.status === 'off_center') {
          readySamples = [];
          stepSamples = [];
          stabilityCount.value = 0;
          phase.value = 'scanning';
          frameTone.value = 'neutral';
          statusMsg.value = 'Posisikan wajah tepat di tengah bingkai oval';
          timerId = window.setTimeout(() => void tick(), 200);
          return;
        }

        const currentStatus = props.faceStatus;
        const currentMode = props.mode;
        const shouldEnroll = !currentStatus?.enrolled || currentMode === 'enroll';

        if (shouldEnroll) {
          const outcome = await handleEnrollmentTick(video, frame.descriptor, frame.yawRatio);
          if (outcome === 'continue' && !cancelled) {
            timerId = window.setTimeout(() => void tick(), 200);
          }
          return;
        }

        const samples = [...readySamples, frame.descriptor].slice(-2);
        readySamples = samples;
        stabilityCount.value = samples.length;

        if (samples.length < 2) {
          phase.value = 'locking';
          frameTone.value = 'accent';
          statusMsg.value = `Tahan posisi... mengunci wajah (${samples.length}/2)`;
          timerId = window.setTimeout(() => void tick(), 180);
          return;
        }

        phase.value = 'verifying';
        frameTone.value = 'accent';

        const probeDescriptor = averageDescriptors(samples);

        if (
          currentStatus &&
          !currentStatus.models.includes('web_faceapi_128d') &&
          currentStatus.has_reference_photo
        ) {
          statusMsg.value = 'Menyelaraskan profil wajah terdaftar...';
          const refBlob = await erpApi.attendance.fetchFaceReferenceBlob();
          if (cancelled) return;
          const refDescriptor = await extractWebDescriptorFromBlob(refBlob);
          if (cancelled) return;
          const dist = euclideanDistance(refDescriptor, probeDescriptor);
          const sim = Math.max(0, Math.min(100, Math.round((1 - dist * 0.6) * 100)));

          if (dist > 0.52) {
            phase.value = 'mismatch';
            frameTone.value = 'danger';
            mismatchMessage.value = `Wajah tidak cocok dengan data karyawan terdaftar (kemiripan ${sim}%). Absensi ditolak.`;
            statusMsg.value = 'Verifikasi wajah gagal';
            return;
          }

          const file = await captureCanvasJpeg(video);
          if (cancelled) return;
          const selfieKey = await uploadFileViaPresign('selfie', file);
          if (cancelled) return;
          await erpApi.attendance.enrollFace({
            face_model: 'web_faceapi_128d',
            face_descriptor: refDescriptor,
            selfie_object_key: selfieKey,
            derived_from_reference: true,
          });
          if (cancelled) return;
          emit('enrolled');
          phase.value = 'success';
          statusMsg.value = `Wajah cocok (${sim}%). Mengirim absensi...`;
          await props.onVerifiedFace?.({
            selfieKey,
            descriptor: probeDescriptor,
            model: 'web_faceapi_128d',
            similarityPercent: sim,
          });
          return;
        }

        statusMsg.value = 'Mencocokkan identitas wajah...';
        const verifyRes = await erpApi.attendance.verifyFace('web_faceapi_128d', probeDescriptor);
        if (cancelled) return;

        if (!verifyRes.matched) {
          phase.value = 'mismatch';
          frameTone.value = 'danger';
          mismatchMessage.value = `Wajah tidak cocok dengan karyawan terdaftar (kemiripan ${verifyRes.similarity_percent}%). Absensi ditolak.`;
          statusMsg.value = 'Identitas wajah tidak cocok';
          return;
        }

        phase.value = 'success';
        statusMsg.value = `Wajah cocok (${verifyRes.similarity_percent}%). Mengirim absensi...`;
        const file = await captureCanvasJpeg(video);
        if (cancelled) return;
        const selfieKey = await uploadFileViaPresign('selfie', file);
        if (cancelled) return;
        await props.onVerifiedFace?.({
          selfieKey,
          descriptor: probeDescriptor,
          model: 'web_faceapi_128d',
          similarityPercent: verifyRes.similarity_percent,
        });
      } catch (err) {
        if (cancelled) return;
        phase.value = 'mismatch';
        frameTone.value = 'danger';
        mismatchMessage.value = err instanceof Error ? err.message : 'Verifikasi wajah gagal.';
        statusMsg.value = 'Gagal memverifikasi wajah';
      }
    }

    timerId = window.setTimeout(() => void tick(), 200);
    onCleanup(() => {
      cancelled = true;
      if (timerId !== null) window.clearTimeout(timerId);
      if (autoCloseTimer !== null) window.clearTimeout(autoCloseTimer);
    });
  },
  { immediate: true },
);

function handleRetryScan() {
  readySamples = [];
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
        v-if="cameraError"
        role="alert"
        class="rounded-lg border border-[#FECACA] bg-danger-soft px-3.5 py-2.5 text-xs font-medium text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
      >
        {{ cameraError }}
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
            class="inline-flex max-w-full items-center gap-1.5 rounded-full bg-black/75 px-3 py-1.5 text-center text-xs font-semibold text-white"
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
            <span class="truncate">{{ busy && busyText ? busyText : statusMsg }}</span>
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
