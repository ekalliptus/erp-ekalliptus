import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  analyzeVideoFaceFrameWithApi,
  averageDescriptors,
  euclideanDistance,
  extractWebDescriptorFromCanvasWithApi,
  preloadFaceModels,
  type NormalizedFaceBox,
} from './faceRecognition.ts';

function makeVideo(readyState = 2, videoWidth = 1000, videoHeight = 1000): HTMLVideoElement {
  return { readyState, videoWidth, videoHeight } as HTMLVideoElement;
}

function makeLandmarks(leftEyeX = 400, rightEyeX = 600, noseX = 500) {
  const positions = Array.from({ length: 68 }, () => ({ x: 500, y: 500 }));
  positions[30] = { x: noseX, y: 520 };
  positions[36] = { x: leftEyeX, y: 460 };
  positions[45] = { x: rightEyeX, y: 460 };
  return { positions };
}

function makeDetection(box = { x: 300, y: 250, width: 400, height: 400 }, noseX = 500) {
  return {
    detection: { box },
    landmarks: makeLandmarks(400, 600, noseX),
  };
}

function makeFakeApi(
  detections: ReturnType<typeof makeDetection>[],
  singleResult?: ReturnType<typeof makeDetection> & { descriptor: Float32Array },
  onSingleOptions?: (opts: { inputSize: number; scoreThreshold: number }) =>
    | Promise<(ReturnType<typeof makeDetection> & { descriptor: Float32Array }) | undefined>
    | (ReturnType<typeof makeDetection> & { descriptor: Float32Array })
    | undefined,
) {
  let detectAllCalls = 0;
  let detectSingleCalls = 0;
  let withDescriptorCalls = 0;
  const detectAllOptions: Array<{ inputSize: number; scoreThreshold: number }> = [];
  const detectSingleOptions: Array<{ inputSize: number; scoreThreshold: number }> = [];

  class FakeTinyFaceDetectorOptions {
    inputSize: number;
    scoreThreshold: number;
    constructor(opts: { inputSize: number; scoreThreshold: number }) {
      this.inputSize = opts.inputSize;
      this.scoreThreshold = opts.scoreThreshold;
    }
  }

  const api = {
    TinyFaceDetectorOptions: FakeTinyFaceDetectorOptions,
    detectAllFaces: (_input: unknown, opts: FakeTinyFaceDetectorOptions) => {
      detectAllCalls += 1;
      detectAllOptions.push({ inputSize: opts.inputSize, scoreThreshold: opts.scoreThreshold });
      return {
        withFaceLandmarks: async (useTiny: boolean) => {
          assert.equal(useTiny, true);
          return detections;
        },
      };
    },
    detectSingleFace: (_input: unknown, opts: FakeTinyFaceDetectorOptions) => {
      detectSingleCalls += 1;
      const recorded = { inputSize: opts.inputSize, scoreThreshold: opts.scoreThreshold };
      detectSingleOptions.push(recorded);
      return {
        withFaceLandmarks: (useTiny: boolean) => {
          assert.equal(useTiny, true);
          return {
            withFaceDescriptor: async () => {
              withDescriptorCalls += 1;
              return onSingleOptions ? onSingleOptions(recorded) : singleResult;
            },
          };
        },
      };
    },
  };

  return {
    api,
    counts: () => ({ detectAllCalls, detectSingleCalls, withDescriptorCalls }),
    options: () => ({ detectAllOptions, detectSingleOptions }),
  };
}

describe('faceRecognition math helpers', () => {
  it('averages descriptors elementwise and handles empty input', () => {
    assert.deepEqual(averageDescriptors([]), []);
    assert.deepEqual(
      averageDescriptors([
        [1, 2, 3],
        [3, 6, 9],
      ]),
      [2, 4, 6],
    );
  });

  it('computes euclidean distance accurately', () => {
    assert.equal(euclideanDistance([1, 2], [1, 2]), 0);
    assert.equal(euclideanDistance([0, 0], [3, 4]), 5);
    assert.equal(euclideanDistance([0, 0, 99], [3, 4]), 5);
  });

  it('exports preloadFaceModels function', () => {
    assert.equal(typeof preloadFaceModels, 'function');
  });
});

describe('analyzeVideoFaceFrameWithApi two-stage pipeline', () => {
  it('returns no_face without running detector when video is not ready', async () => {
    const fake = makeFakeApi([makeDetection()]);
    const res = await analyzeVideoFaceFrameWithApi(fake.api as never, makeVideo(1, 640, 480));
    assert.deepEqual(res, { status: 'no_face' });
    assert.deepEqual(fake.counts(), {
      detectAllCalls: 0,
      detectSingleCalls: 0,
      withDescriptorCalls: 0,
    });
  });

  it('uses fast inputSize 224 in stage 1 and skips stage 2 on no_face and multiple_faces', async () => {
    const empty = makeFakeApi([]);
    assert.deepEqual(await analyzeVideoFaceFrameWithApi(empty.api as never, makeVideo()), {
      status: 'no_face',
    });
    assert.deepEqual(empty.options().detectAllOptions, [{ inputSize: 224, scoreThreshold: 0.42 }]);
    assert.equal(empty.counts().withDescriptorCalls, 0);

    const multi = makeFakeApi([makeDetection(), makeDetection()]);
    assert.deepEqual(await analyzeVideoFaceFrameWithApi(multi.api as never, makeVideo()), {
      status: 'multiple_faces',
    });
    assert.deepEqual(multi.options().detectAllOptions, [{ inputSize: 224, scoreThreshold: 0.42 }]);
    assert.equal(multi.counts().withDescriptorCalls, 0);
  });

  it('returns too_far and off_center without invoking descriptor stage', async () => {
    const far = makeFakeApi([makeDetection({ x: 450, y: 450, width: 100, height: 100 })]);
    const farRes = await analyzeVideoFaceFrameWithApi(far.api as never, makeVideo());
    assert.equal(farRes.status, 'too_far');
    assert.equal(far.counts().withDescriptorCalls, 0);

    const off = makeFakeApi([makeDetection({ x: 20, y: 300, width: 200, height: 200 })]);
    const offRes = await analyzeVideoFaceFrameWithApi(off.api as never, makeVideo());
    assert.equal(offRes.status, 'off_center');
    assert.equal(off.counts().withDescriptorCalls, 0);
  });

  it('returns pose_only and skips descriptor calculation when shouldComputeDescriptor returns false', async () => {
    const fake = makeFakeApi([makeDetection({ x: 300, y: 250, width: 400, height: 400 }, 540)]);
    const receivedInfos: Array<{ yawRatio: number; box: NormalizedFaceBox }> = [];

    const res = await analyzeVideoFaceFrameWithApi(fake.api as never, makeVideo(), {
      shouldComputeDescriptor: (info) => {
        receivedInfos.push(info);
        return false;
      },
    });

    assert.equal(res.status, 'pose_only');
    if (res.status === 'pose_only') {
      assert.ok(Math.abs(res.yawRatio - 0.2) < 1e-9);
      assert.deepEqual(res.box, { x: 0.3, y: 0.25, width: 0.4, height: 0.4 });
    }
    assert.equal(receivedInfos.length, 1);
    assert.ok(Math.abs(receivedInfos[0].yawRatio - 0.2) < 1e-9);
    assert.deepEqual(fake.counts(), {
      detectAllCalls: 1,
      detectSingleCalls: 0,
      withDescriptorCalls: 0,
    });
  });

  it('runs aligned single-face descriptor at inputSize 320 when shouldComputeDescriptor allows or is omitted', async () => {
    const detection = makeDetection({ x: 300, y: 250, width: 400, height: 400 }, 480);
    const descriptor = new Float32Array([0.25, -0.5, 0.75]);
    const fake = makeFakeApi([detection], { ...detection, descriptor });

    const res = await analyzeVideoFaceFrameWithApi(fake.api as never, makeVideo(), {
      shouldComputeDescriptor: () => true,
    });

    assert.equal(res.status, 'ready');
    if (res.status === 'ready') {
      assert.deepEqual(res.descriptor, [0.25, -0.5, 0.75]);
      assert.ok(Math.abs(res.yawRatio - -0.1) < 1e-9);
      assert.deepEqual(res.box, { x: 0.3, y: 0.25, width: 0.4, height: 0.4 });
    }
    assert.deepEqual(fake.counts(), {
      detectAllCalls: 1,
      detectSingleCalls: 1,
      withDescriptorCalls: 1,
    });
    assert.deepEqual(fake.options().detectAllOptions, [{ inputSize: 224, scoreThreshold: 0.42 }]);
    assert.deepEqual(fake.options().detectSingleOptions, [
      { inputSize: 320, scoreThreshold: 0.42 },
    ]);

    const omittedFake = makeFakeApi([detection], { ...detection, descriptor });
    const omittedRes = await analyzeVideoFaceFrameWithApi(omittedFake.api as never, makeVideo());
    assert.equal(omittedRes.status, 'ready');
    assert.equal(omittedFake.counts().withDescriptorCalls, 1);
  });

  it('returns no_face or updated framing if face changes between stage 1 and stage 2', async () => {
    const stage1 = makeDetection({ x: 300, y: 250, width: 400, height: 400 }, 500);
    const lost = makeFakeApi([stage1], undefined);
    assert.deepEqual(await analyzeVideoFaceFrameWithApi(lost.api as never, makeVideo()), {
      status: 'no_face',
    });

    const movedFar = makeFakeApi([stage1], {
      ...makeDetection({ x: 450, y: 450, width: 100, height: 100 }, 500),
      descriptor: new Float32Array([0.1, 0.2]),
    });
    const movedRes = await analyzeVideoFaceFrameWithApi(movedFar.api as never, makeVideo());
    assert.equal(movedRes.status, 'too_far');
  });
});

describe('extractWebDescriptorFromCanvasWithApi progressive detection', () => {
  it('returns immediately on the first 320 pass when detected', async () => {
    const detection = makeDetection();
    const descriptor = new Float32Array([0.25, 0.5, 0.75]);
    const fake = makeFakeApi([detection], { ...detection, descriptor });

    const out = await extractWebDescriptorFromCanvasWithApi(
      fake.api as never,
      {} as HTMLCanvasElement,
    );
    assert.deepEqual(out, [0.25, 0.5, 0.75]);
    assert.deepEqual(fake.options().detectSingleOptions, [
      { inputSize: 320, scoreThreshold: 0.45 },
    ]);
  });

  it('progressively falls back 320 -> 416 -> 512 until a face descriptor is extracted', async () => {
    const detection = makeDetection();
    const descriptor = new Float32Array([0.5, -0.25]);
    const fake = makeFakeApi([detection], undefined, (opts) =>
      opts.inputSize === 512 ? { ...detection, descriptor } : undefined,
    );

    const out = await extractWebDescriptorFromCanvasWithApi(
      fake.api as never,
      {} as HTMLCanvasElement,
    );
    assert.deepEqual(out, [0.5, -0.25]);
    assert.deepEqual(fake.options().detectSingleOptions, [
      { inputSize: 320, scoreThreshold: 0.45 },
      { inputSize: 416, scoreThreshold: 0.42 },
      { inputSize: 512, scoreThreshold: 0.35 },
    ]);
  });

  it('throws descriptive error when all progressive passes fail', async () => {
    const fake = makeFakeApi([], undefined);
    await assert.rejects(
      () => extractWebDescriptorFromCanvasWithApi(fake.api as never, {} as HTMLCanvasElement),
      /Wajah pada foto referensi tidak dapat dideteksi ulang/,
    );
    assert.equal(fake.options().detectSingleOptions.length, 3);
  });
});
