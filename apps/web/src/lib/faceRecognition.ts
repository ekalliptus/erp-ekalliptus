import type * as FaceApiNS from '@vladmandic/face-api';

const MODEL_BASE_URI = '/models/face';

let faceApiPromise: Promise<typeof FaceApiNS> | null = null;
let modelsLoadedPromise: Promise<typeof FaceApiNS> | null = null;

async function getFaceApi(): Promise<typeof FaceApiNS> {
  if (!faceApiPromise) {
    faceApiPromise = import('@vladmandic/face-api');
  }
  return faceApiPromise;
}

export async function loadFaceModels(): Promise<typeof FaceApiNS> {
  if (!modelsLoadedPromise) {
    modelsLoadedPromise = (async () => {
      const faceapi = await getFaceApi();
      await Promise.all([
        faceapi.nets.tinyFaceDetector.loadFromUri(MODEL_BASE_URI),
        faceapi.nets.faceLandmark68TinyNet.loadFromUri(MODEL_BASE_URI),
        faceapi.nets.faceRecognitionNet.loadFromUri(MODEL_BASE_URI),
      ]);
      return faceapi;
    })().catch((err) => {
      modelsLoadedPromise = null;
      throw err;
    });
  }
  return modelsLoadedPromise;
}

export function preloadFaceModels(): Promise<void> {
  return loadFaceModels().then(
    () => undefined,
    () => undefined,
  );
}

export interface NormalizedFaceBox {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface AnalyzeVideoFaceFrameOptions {
  shouldComputeDescriptor?: (info: { yawRatio: number; box: NormalizedFaceBox }) => boolean;
}

export type VideoFaceFrameResult =
  | { status: 'no_face' }
  | { status: 'multiple_faces' }
  | { status: 'too_far'; box: NormalizedFaceBox }
  | { status: 'off_center'; box: NormalizedFaceBox }
  | { status: 'pose_only'; box: NormalizedFaceBox; yawRatio: number }
  | { status: 'ready'; descriptor: number[]; box: NormalizedFaceBox; yawRatio: number };

interface RawFaceBox {
  x: number;
  y: number;
  width: number;
  height: number;
}

interface LandmarkPoint {
  x: number;
  y: number;
}

const STAGE1_DETECTOR_INPUT_SIZE = 224;
const STAGE2_DESCRIPTOR_INPUT_SIZE = 320;
const FRAME_SCORE_THRESHOLD = 0.42;

const REFERENCE_DETECTION_PASSES = [
  { inputSize: 320, scoreThreshold: 0.45 },
  { inputSize: 416, scoreThreshold: 0.42 },
  { inputSize: 512, scoreThreshold: 0.35 },
] as const;

function evaluateFacePose(
  rawBox: RawFaceBox,
  pts: LandmarkPoint[],
  videoWidth: number,
  videoHeight: number,
):
  | { status: 'too_far'; box: NormalizedFaceBox }
  | { status: 'off_center'; box: NormalizedFaceBox }
  | { status: 'ok'; box: NormalizedFaceBox; yawRatio: number } {
  const widthRatio = rawBox.width / videoWidth;
  const heightRatio = rawBox.height / videoHeight;
  const box: NormalizedFaceBox = {
    x: rawBox.x / videoWidth,
    y: rawBox.y / videoHeight,
    width: widthRatio,
    height: heightRatio,
  };

  if (widthRatio < 0.14) {
    return { status: 'too_far', box };
  }

  const cxRatio = (rawBox.x + rawBox.width / 2) / videoWidth;
  const cyRatio = (rawBox.y + rawBox.height / 2) / videoHeight;
  if (cxRatio < 0.2 || cxRatio > 0.8 || cyRatio < 0.14 || cyRatio > 0.86) {
    return { status: 'off_center', box };
  }

  let yawRatio = 0;
  if (pts.length > 45) {
    const leftEyeOuter = pts[36];
    const rightEyeOuter = pts[45];
    const noseTip = pts[30];
    const eyeCenterX = (leftEyeOuter.x + rightEyeOuter.x) / 2;
    const eyeSpan = Math.max(1, Math.abs(rightEyeOuter.x - leftEyeOuter.x));
    yawRatio = (noseTip.x - eyeCenterX) / eyeSpan;
  }

  return { status: 'ok', box, yawRatio };
}

export async function analyzeVideoFaceFrameWithApi(
  faceapi: typeof FaceApiNS,
  video: HTMLVideoElement,
  options?: AnalyzeVideoFaceFrameOptions,
): Promise<VideoFaceFrameResult> {
  if (video.readyState < 2 || video.videoWidth <= 0 || video.videoHeight <= 0) {
    return { status: 'no_face' };
  }

  // Stage 1: fast inputSize 224 detection + tiny landmarks for framing, count, and pose gating.
  const stage1Options = new faceapi.TinyFaceDetectorOptions({
    inputSize: STAGE1_DETECTOR_INPUT_SIZE,
    scoreThreshold: FRAME_SCORE_THRESHOLD,
  });
  const detections = await faceapi.detectAllFaces(video, stage1Options).withFaceLandmarks(true);

  if (detections.length === 0) {
    return { status: 'no_face' };
  }
  if (detections.length > 1) {
    return { status: 'multiple_faces' };
  }

  const first = detections[0];
  const pose = evaluateFacePose(
    first.detection.box,
    first.landmarks.positions,
    video.videoWidth,
    video.videoHeight,
  );
  if (pose.status !== 'ok') {
    return pose;
  }

  if (
    options?.shouldComputeDescriptor &&
    !options.shouldComputeDescriptor({ yawRatio: pose.yawRatio, box: pose.box })
  ) {
    return {
      status: 'pose_only',
      box: pose.box,
      yawRatio: pose.yawRatio,
    };
  }

  // Stage 2: run the exact aligned single-face descriptor path at 320 only when needed.
  const stage2Options = new faceapi.TinyFaceDetectorOptions({
    inputSize: STAGE2_DESCRIPTOR_INPUT_SIZE,
    scoreThreshold: FRAME_SCORE_THRESHOLD,
  });
  const single = await faceapi
    .detectSingleFace(video, stage2Options)
    .withFaceLandmarks(true)
    .withFaceDescriptor();

  if (!single) {
    return { status: 'no_face' };
  }

  const finalPose = evaluateFacePose(
    single.detection.box,
    single.landmarks.positions,
    video.videoWidth,
    video.videoHeight,
  );
  if (finalPose.status !== 'ok') {
    return finalPose;
  }

  return {
    status: 'ready',
    descriptor: Array.from(single.descriptor),
    box: finalPose.box,
    yawRatio: finalPose.yawRatio,
  };
}

export async function analyzeVideoFaceFrame(
  video: HTMLVideoElement,
  options?: AnalyzeVideoFaceFrameOptions,
): Promise<VideoFaceFrameResult> {
  if (video.readyState < 2 || video.videoWidth <= 0 || video.videoHeight <= 0) {
    return { status: 'no_face' };
  }
  const faceapi = await loadFaceModels();
  return analyzeVideoFaceFrameWithApi(faceapi, video, options);
}

function loadImageElement(url: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error('Gagal mendekode foto referensi wajah.'));
    img.src = url;
  });
}

async function drawReferenceBlobToCanvas(blob: Blob): Promise<HTMLCanvasElement> {
  const maxDim = 640;
  let bitmap: ImageBitmap | null = null;
  let objectUrl: string | null = null;

  try {
    let source: CanvasImageSource;
    let srcWidth: number;
    let srcHeight: number;

    if (typeof createImageBitmap === 'function') {
      try {
        bitmap = await createImageBitmap(blob, { imageOrientation: 'from-image' });
      } catch {
        bitmap = null;
      }
    }

    if (bitmap) {
      source = bitmap;
      srcWidth = bitmap.width || 320;
      srcHeight = bitmap.height || 320;
    } else {
      objectUrl = URL.createObjectURL(blob);
      const img = await loadImageElement(objectUrl);
      if (typeof img.decode === 'function') {
        await img.decode().catch(() => undefined);
      }
      source = img;
      srcWidth = img.naturalWidth || 320;
      srcHeight = img.naturalHeight || 320;
    }

    const scale = Math.min(1, maxDim / Math.max(srcWidth || 1, srcHeight || 1));
    const width = Math.max(1, Math.round(srcWidth * scale));
    const height = Math.max(1, Math.round(srcHeight * scale));
    const canvas = document.createElement('canvas');
    canvas.width = width;
    canvas.height = height;
    const ctx = canvas.getContext('2d');
    if (!ctx) {
      throw new Error('Canvas tidak tersedia untuk memproses foto referensi wajah.');
    }
    ctx.drawImage(source, 0, 0, width, height);
    return canvas;
  } finally {
    bitmap?.close();
    if (objectUrl) {
      URL.revokeObjectURL(objectUrl);
    }
  }
}

export async function extractWebDescriptorFromCanvasWithApi(
  faceapi: typeof FaceApiNS,
  canvas: HTMLCanvasElement,
): Promise<number[]> {
  for (const pass of REFERENCE_DETECTION_PASSES) {
    const detected = await faceapi
      .detectSingleFace(
        canvas,
        new faceapi.TinyFaceDetectorOptions({
          inputSize: pass.inputSize,
          scoreThreshold: pass.scoreThreshold,
        }),
      )
      .withFaceLandmarks(true)
      .withFaceDescriptor();

    if (detected?.descriptor) {
      return Array.from(detected.descriptor);
    }
  }

  throw new Error(
    'Wajah pada foto referensi tidak dapat dideteksi ulang. Minta Owner atau HR mereset data wajah.',
  );
}

export async function extractWebDescriptorFromBlob(blob: Blob): Promise<number[]> {
  const faceapi = await loadFaceModels();
  const canvas = await drawReferenceBlobToCanvas(blob);
  return extractWebDescriptorFromCanvasWithApi(faceapi, canvas);
}

export function averageDescriptors(samples: number[][]): number[] {
  if (samples.length === 0) return [];
  const len = samples[0].length;
  const sums = new Array<number>(len).fill(0);
  for (const vec of samples) {
    for (let i = 0; i < len; i += 1) {
      sums[i] += vec[i] ?? 0;
    }
  }
  return sums.map((v) => v / samples.length);
}

export function euclideanDistance(a: number[], b: number[]): number {
  let sum = 0;
  for (let i = 0; i < Math.min(a.length, b.length); i += 1) {
    const diff = a[i] - b[i];
    sum += diff * diff;
  }
  return Math.sqrt(sum);
}
