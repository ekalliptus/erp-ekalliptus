import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  WEB_FACE_MATCH_THRESHOLD,
  createScanSessionGuard,
  runEnrollmentSavePipeline,
  runVerificationPipeline,
  shouldResetSamplesOnMiss,
  type EnrollmentStage,
  type ScanPhase,
  type VerificationStage,
} from './faceScanController.ts';

function distance(a: number[], b: number[]): number {
  let sum = 0;
  for (let i = 0; i < Math.min(a.length, b.length); i += 1) {
    const diff = a[i] - b[i];
    sum += diff * diff;
  }
  return Math.sqrt(sum);
}

function average(samples: number[][]): number[] {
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

describe('createScanSessionGuard', () => {
  it('tracks active session tokens monotonically and invalidates on begin or invalidate', () => {
    const guard = createScanSessionGuard();
    assert.equal(guard.isActive(0), false);

    const first = guard.begin();
    assert.equal(guard.isActive(first), true);
    assert.equal(guard.currentId(), first);

    const second = guard.begin();
    assert.ok(second > first);
    assert.equal(guard.isActive(first), false);
    assert.equal(guard.isActive(second), true);

    guard.invalidate();
    assert.equal(guard.isActive(second), false);

    guard.invalidate();
    assert.equal(guard.isActive(second), false);

    const third = guard.begin();
    assert.ok(third > second);
    assert.equal(guard.isActive(third), true);
  });
});

describe('shouldResetSamplesOnMiss', () => {
  it('uses default maxMisses=2 and respects custom threshold', () => {
    assert.equal(shouldResetSamplesOnMiss(0), false);
    assert.equal(shouldResetSamplesOnMiss(1), false);
    assert.equal(shouldResetSamplesOnMiss(2), true);
    assert.equal(shouldResetSamplesOnMiss(3), true);

    assert.equal(shouldResetSamplesOnMiss(1, 3), false);
    assert.equal(shouldResetSamplesOnMiss(2, 3), false);
    assert.equal(shouldResetSamplesOnMiss(3, 3), true);
    assert.equal(shouldResetSamplesOnMiss(1, 1), true);
  });

  it('always resets immediately on multiple_faces regardless of missCount', () => {
    assert.equal(shouldResetSamplesOnMiss(0, 2, 'multiple_faces'), true);
    assert.equal(shouldResetSamplesOnMiss(1, 5, 'multiple_faces'), true);
    assert.equal(shouldResetSamplesOnMiss(1, 2, 'no_face'), false);
    assert.equal(shouldResetSamplesOnMiss(1, 2, 'too_far'), false);
    assert.equal(shouldResetSamplesOnMiss(1, 2, 'off_center'), false);
    assert.equal(shouldResetSamplesOnMiss(2, 2, 'off_center'), true);
  });
});

describe('runVerificationPipeline', () => {
  it('preserves strict 0.52 web Euclidean bridge threshold and backend similarity formula', async () => {
    assert.equal(WEB_FACE_MATCH_THRESHOLD, 0.52);

    const guard = createScanSessionGuard();
    const token = guard.begin();
    let bridgeCalled = false;

    const rejectResult = await runVerificationPipeline({
      isActive: () => guard.isActive(token),
      faceStatus: {
        enrolled: true,
        models: ['mobile_facenet_192d'],
        has_reference_photo: true,
      },
      probeDescriptor: [0.53, 0],
      computeDistance: distance,
      verifyFace: async () => {
        throw new Error('unexpected direct verify');
      },
      fetchReferenceBlob: async () => new Blob(['img']),
      extractDescriptorFromBlob: async () => [0, 0],
      enrollBridge: async () => {
        bridgeCalled = true;
      },
    });

    assert.equal(rejectResult.status, 'mismatch');
    assert.equal(bridgeCalled, false);
    if (rejectResult.status === 'mismatch') {
      assert.equal(rejectResult.threshold, 0.52);
      assert.equal(rejectResult.similarityPercent, Math.round((1 - 0.53 * 0.6) * 100));
    }

    const passResult = await runVerificationPipeline({
      isActive: () => guard.isActive(token),
      faceStatus: {
        enrolled: true,
        models: ['mobile_facenet_192d'],
        has_reference_photo: true,
      },
      probeDescriptor: [0.52, 0],
      computeDistance: distance,
      verifyFace: async () => {
        throw new Error('unexpected direct verify');
      },
      fetchReferenceBlob: async () => new Blob(['img']),
      extractDescriptorFromBlob: async () => [0, 0],
      enrollBridge: async () => {
        bridgeCalled = true;
      },
    });

    assert.equal(passResult.status, 'verified');
    assert.equal(bridgeCalled, true);
    if (passResult.status === 'verified') {
      assert.equal(passResult.threshold, 0.52);
      assert.equal(passResult.similarityPercent, Math.round((1 - 0.52 * 0.6) * 100));
    }
  });

  it('completes direct verify flow without self-cancellation when phase transitions to verifying', async () => {
    const guard = createScanSessionGuard();
    const token = guard.begin();
    const phases: ScanPhase[] = [];
    const stages: VerificationStage[] = [];
    let verifiedPayload: unknown = null;

    const result = await runVerificationPipeline({
      isActive: () => guard.isActive(token),
      faceStatus: {
        enrolled: true,
        models: ['web_faceapi_128d'],
        has_reference_photo: true,
      },
      probeDescriptor: [0.1, 0.2, 0.3],
      computeDistance: distance,
      verifyFace: async (desc) => {
        assert.deepEqual(desc, [0.1, 0.2, 0.3]);
        await Promise.resolve();
        assert.equal(guard.isActive(token), true);
        return {
          enrolled: true,
          model_enrolled: true,
          matched: true,
          similarity_percent: 87.4,
          distance: 0.21,
          threshold: 0.52,
        };
      },
      fetchReferenceBlob: async () => {
        throw new Error('should not fetch reference photo on direct verify');
      },
      extractDescriptorFromBlob: async () => {
        throw new Error('should not extract descriptor on direct verify');
      },
      enrollBridge: async () => {
        throw new Error('should not enroll bridge on direct verify');
      },
      onPhaseChange: (phase) => phases.push(phase),
      onStageChange: (stage) => stages.push(stage),
      onVerified: (info) => {
        verifiedPayload = info;
      },
    });

    assert.equal(result.status, 'verified');
    if (result.status === 'verified') {
      assert.equal(result.bridged, false);
      assert.equal(result.similarityPercent, 87.4);
      assert.equal(result.distance, 0.21);
      assert.equal(result.threshold, 0.52);
    }
    assert.deepEqual(phases, ['verifying', 'success']);
    assert.deepEqual(stages, ['verifying_face', 'verified']);
    assert.ok(verifiedPayload);
  });

  it('reports mismatch on direct verify when backend returns matched=false', async () => {
    const guard = createScanSessionGuard();
    const token = guard.begin();
    const phases: ScanPhase[] = [];
    const stages: VerificationStage[] = [];
    let errorMsg = '';

    const result = await runVerificationPipeline({
      isActive: () => guard.isActive(token),
      faceStatus: {
        enrolled: true,
        models: ['web_faceapi_128d'],
        has_reference_photo: false,
      },
      probeDescriptor: [0.1, 0.2],
      computeDistance: distance,
      verifyFace: async () => ({
        enrolled: true,
        model_enrolled: true,
        matched: false,
        similarity_percent: 42,
        distance: 0.68,
        threshold: 0.52,
      }),
      fetchReferenceBlob: async () => new Blob(),
      extractDescriptorFromBlob: async () => [],
      enrollBridge: async () => undefined,
      onPhaseChange: (phase) => phases.push(phase),
      onStageChange: (stage) => stages.push(stage),
      onError: (msg) => {
        errorMsg = msg;
      },
    });

    assert.equal(result.status, 'mismatch');
    assert.deepEqual(phases, ['verifying', 'error']);
    assert.deepEqual(stages, ['verifying_face', 'mismatch']);
    assert.match(errorMsg, /42%/);
  });

  it('runs full mobile-to-web bridge flow with granular stages and caches extracted reference descriptor', async () => {
    const guard = createScanSessionGuard();
    const token = guard.begin();
    const phases: ScanPhase[] = [];
    const stages: VerificationStage[] = [];
    let cached: number[] | null = null;
    const bridgeCalls: Array<{
      referenceDescriptor: number[];
      probeDescriptor: number[];
      similarityPercent: number;
      distance: number;
    }> = [];
    let fetchCount = 0;
    let extractCount = 0;

    const result = await runVerificationPipeline({
      isActive: () => guard.isActive(token),
      faceStatus: {
        enrolled: true,
        models: ['mobile_facenet_192d'],
        has_reference_photo: true,
      },
      probeDescriptor: [0.5, 0.5, 0.5],
      getCachedReferenceDescriptor: () => cached,
      setCachedReferenceDescriptor: (desc) => {
        cached = desc;
      },
      computeDistance: distance,
      verifyFace: async () => {
        throw new Error('should not call direct verify when web model is missing');
      },
      fetchReferenceBlob: async () => {
        fetchCount += 1;
        await Promise.resolve();
        assert.equal(guard.isActive(token), true);
        return new Blob(['fake-image']);
      },
      extractDescriptorFromBlob: async () => {
        extractCount += 1;
        return [0.4, 0.5, 0.5];
      },
      enrollBridge: async (ctx) => {
        bridgeCalls.push(ctx);
      },
      onPhaseChange: (phase) => phases.push(phase),
      onStageChange: (stage) => stages.push(stage),
    });

    assert.equal(result.status, 'verified');
    if (result.status === 'verified') {
      assert.equal(result.bridged, true);
    }
    assert.equal(fetchCount, 1);
    assert.equal(extractCount, 1);
    assert.deepEqual(cached, [0.4, 0.5, 0.5]);
    assert.equal(bridgeCalls.length, 1);
    assert.deepEqual(bridgeCalls[0].referenceDescriptor, [0.4, 0.5, 0.5]);
    assert.deepEqual(bridgeCalls[0].probeDescriptor, [0.5, 0.5, 0.5]);
    assert.deepEqual(phases, ['verifying', 'success']);
    assert.deepEqual(stages, [
      'downloading_reference',
      'extracting_reference',
      'comparing_reference',
      'enrolling_bridge',
      'verified',
    ]);
  });

  it('reuses cached reference descriptor without re-downloading or re-extracting', async () => {
    const guard = createScanSessionGuard();
    const token = guard.begin();
    const stages: VerificationStage[] = [];
    let fetchCount = 0;
    let extractCount = 0;
    let bridgeCalled = false;

    const result = await runVerificationPipeline({
      isActive: () => guard.isActive(token),
      faceStatus: {
        enrolled: true,
        models: ['mobile_facenet_192d'],
        has_reference_photo: true,
      },
      probeDescriptor: [0.4, 0.5, 0.5],
      getCachedReferenceDescriptor: () => [0.45, 0.5, 0.5],
      computeDistance: distance,
      verifyFace: async () => {
        throw new Error('unexpected direct verify');
      },
      fetchReferenceBlob: async () => {
        fetchCount += 1;
        return new Blob();
      },
      extractDescriptorFromBlob: async () => {
        extractCount += 1;
        return [];
      },
      enrollBridge: async () => {
        bridgeCalled = true;
      },
      onStageChange: (stage) => stages.push(stage),
    });

    assert.equal(result.status, 'verified');
    assert.equal(fetchCount, 0);
    assert.equal(extractCount, 0);
    assert.equal(bridgeCalled, true);
    assert.deepEqual(stages, ['comparing_reference', 'enrolling_bridge', 'verified']);
  });

  it('caches reference descriptor even when bridge comparison mismatches and skips enrollBridge', async () => {
    const guard = createScanSessionGuard();
    const token = guard.begin();
    let cached: number[] | null = null;
    let bridgeCalled = false;

    const result = await runVerificationPipeline({
      isActive: () => guard.isActive(token),
      faceStatus: {
        enrolled: true,
        models: ['mobile_facenet_192d'],
        has_reference_photo: true,
      },
      probeDescriptor: [0, 0],
      bridgeThreshold: 0.5,
      getCachedReferenceDescriptor: () => cached,
      setCachedReferenceDescriptor: (desc) => {
        cached = desc;
      },
      computeDistance: distance,
      verifyFace: async () => {
        throw new Error('unexpected direct verify');
      },
      fetchReferenceBlob: async () => new Blob(['img']),
      extractDescriptorFromBlob: async () => [1, 0],
      enrollBridge: async () => {
        bridgeCalled = true;
      },
    });

    assert.equal(result.status, 'mismatch');
    assert.deepEqual(cached, [1, 0]);
    assert.equal(bridgeCalled, false);
  });

  it('propagates 408 timeout errors from fetchReferenceBlob without stalling in verifying', async () => {
    const guard = createScanSessionGuard();
    const token = guard.begin();
    const phases: ScanPhase[] = [];
    const stages: VerificationStage[] = [];
    const timeoutErr = Object.assign(
      new Error('Waktu unduh foto referensi wajah habis. Periksa koneksi lalu coba lagi.'),
      { status: 408 },
    );
    let capturedMsg = '';
    let capturedErr: unknown = null;

    const result = await runVerificationPipeline({
      isActive: () => guard.isActive(token),
      faceStatus: {
        enrolled: true,
        models: ['mobile_facenet_192d'],
        has_reference_photo: true,
      },
      probeDescriptor: [0.1, 0.2],
      computeDistance: distance,
      verifyFace: async () => {
        throw new Error('unexpected direct verify');
      },
      fetchReferenceBlob: async () => {
        throw timeoutErr;
      },
      extractDescriptorFromBlob: async () => [],
      enrollBridge: async () => undefined,
      onPhaseChange: (phase) => phases.push(phase),
      onStageChange: (stage) => stages.push(stage),
      onError: (msg, err) => {
        capturedMsg = msg;
        capturedErr = err;
      },
    });

    assert.equal(result.status, 'error');
    assert.equal(capturedErr, timeoutErr);
    assert.equal(
      capturedMsg,
      'Waktu unduh foto referensi wajah habis. Periksa koneksi lalu coba lagi.',
    );
    assert.deepEqual(phases, ['verifying', 'error']);
    assert.deepEqual(stages, ['downloading_reference', 'error']);
  });

  it('returns cancelled and suppresses callbacks when session is invalidated mid-flight', async () => {
    const guard = createScanSessionGuard();
    const token = guard.begin();
    const phases: ScanPhase[] = [];
    let verified = false;
    let bridgeCalled = false;

    const result = await runVerificationPipeline({
      isActive: () => guard.isActive(token),
      faceStatus: {
        enrolled: true,
        models: ['mobile_facenet_192d'],
        has_reference_photo: true,
      },
      probeDescriptor: [0.5, 0.5],
      computeDistance: distance,
      verifyFace: async () => {
        throw new Error('unexpected direct verify');
      },
      fetchReferenceBlob: async () => {
        guard.invalidate();
        return new Blob(['img']);
      },
      extractDescriptorFromBlob: async () => [0.5, 0.5],
      enrollBridge: async () => {
        bridgeCalled = true;
      },
      onPhaseChange: (phase) => phases.push(phase),
      onVerified: () => {
        verified = true;
      },
    });

    assert.equal(result.status, 'cancelled');
    assert.equal(bridgeCalled, false);
    assert.equal(verified, false);
    assert.deepEqual(phases, ['verifying']);
  });

  it('returns error when mobile enrolled without web model and without reference photo', async () => {
    const guard = createScanSessionGuard();
    const token = guard.begin();
    const phases: ScanPhase[] = [];

    const result = await runVerificationPipeline({
      isActive: () => guard.isActive(token),
      faceStatus: {
        enrolled: true,
        models: ['mobile_facenet_192d'],
        has_reference_photo: false,
      },
      probeDescriptor: [0.1, 0.2],
      computeDistance: distance,
      verifyFace: async () => {
        throw new Error('unexpected');
      },
      fetchReferenceBlob: async () => new Blob(),
      extractDescriptorFromBlob: async () => [],
      enrollBridge: async () => undefined,
      onPhaseChange: (phase) => phases.push(phase),
    });

    assert.equal(result.status, 'error');
    assert.deepEqual(phases, ['error']);
  });

  it('propagates direct verify errors cleanly', async () => {
    const guard = createScanSessionGuard();
    const token = guard.begin();
    const phases: ScanPhase[] = [];
    const stages: VerificationStage[] = [];
    const netErr = new Error('Koneksi terputus.');

    const result = await runVerificationPipeline({
      isActive: () => guard.isActive(token),
      faceStatus: {
        enrolled: true,
        models: ['web_faceapi_128d'],
        has_reference_photo: false,
      },
      probeDescriptor: [0.1, 0.2],
      computeDistance: distance,
      verifyFace: async () => {
        throw netErr;
      },
      fetchReferenceBlob: async () => new Blob(),
      extractDescriptorFromBlob: async () => [],
      enrollBridge: async () => undefined,
      onPhaseChange: (phase) => phases.push(phase),
      onStageChange: (stage) => stages.push(stage),
    });

    assert.equal(result.status, 'error');
    if (result.status === 'error') {
      assert.equal(result.error, netErr);
      assert.equal(result.message, 'Koneksi terputus.');
    }
    assert.deepEqual(phases, ['verifying', 'error']);
    assert.deepEqual(stages, ['verifying_face', 'error']);
  });
});

describe('runEnrollmentSavePipeline', () => {
  it('averages samples, uploads selfie, enrolls face, and transitions verifying -> success', async () => {
    const guard = createScanSessionGuard();
    const token = guard.begin();
    const phases: ScanPhase[] = [];
    const stages: EnrollmentStage[] = [];
    let enrolledBody: unknown = null;
    let savedDescriptor: number[] = [];

    const result = await runEnrollmentSavePipeline({
      isActive: () => guard.isActive(token),
      samples: [
        [0, 2],
        [2, 4],
      ],
      poses: ['front', 'left'],
      replace: true,
      averageDescriptor: average,
      uploadSelfie: async () => 'selfies/u1.jpg',
      enrollFace: async (payload) => {
        enrolledBody = payload;
        return { enrolled: true, sample_count: 2 };
      },
      onPhaseChange: (phase) => phases.push(phase),
      onStageChange: (stage) => stages.push(stage),
      onSaved: (_res, desc) => {
        savedDescriptor = desc;
      },
    });

    assert.equal(result.status, 'saved');
    assert.deepEqual(savedDescriptor, [1, 3]);
    assert.deepEqual(enrolledBody, {
      face_model: 'web_faceapi_128d',
      face_descriptor: [1, 3],
      face_samples: [
        [0, 2],
        [2, 4],
      ],
      enrollment_poses: ['front', 'left'],
      selfie_object_key: 'selfies/u1.jpg',
      replace: true,
    });
    assert.deepEqual(phases, ['verifying', 'success']);
    assert.deepEqual(stages, ['preparing', 'uploading_selfie', 'saving_enrollment', 'saved']);
  });

  it('uses pre-supplied selfieObjectKey without invoking uploadSelfie', async () => {
    const guard = createScanSessionGuard();
    const token = guard.begin();
    const stages: EnrollmentStage[] = [];
    let uploadCalled = false;

    const result = await runEnrollmentSavePipeline({
      isActive: () => guard.isActive(token),
      samples: [[1, 1]],
      poses: ['front'],
      selfieObjectKey: 'selfies/existing.jpg',
      averageDescriptor: average,
      uploadSelfie: async () => {
        uploadCalled = true;
        return 'selfies/should-not-use.jpg';
      },
      enrollFace: async () => ({ enrolled: true }),
      onStageChange: (stage) => stages.push(stage),
    });

    assert.equal(result.status, 'saved');
    assert.equal(uploadCalled, false);
    assert.deepEqual(stages, ['preparing', 'saving_enrollment', 'saved']);
  });

  it('returns error on empty samples or upload failure', async () => {
    const guard = createScanSessionGuard();
    const token = guard.begin();

    const emptyResult = await runEnrollmentSavePipeline({
      isActive: () => guard.isActive(token),
      samples: [],
      poses: [],
      averageDescriptor: average,
      uploadSelfie: async () => 'selfies/x.jpg',
      enrollFace: async () => ({ enrolled: true }),
    });
    assert.equal(emptyResult.status, 'error');

    const failPhases: ScanPhase[] = [];
    const failResult = await runEnrollmentSavePipeline({
      isActive: () => guard.isActive(token),
      samples: [[0.1, 0.2]],
      poses: ['front'],
      averageDescriptor: average,
      uploadSelfie: async () => {
        throw new Error('Upload gagal.');
      },
      enrollFace: async () => ({ enrolled: true }),
      onPhaseChange: (phase) => failPhases.push(phase),
    });
    assert.equal(failResult.status, 'error');
    if (failResult.status === 'error') {
      assert.equal(failResult.message, 'Upload gagal.');
    }
    assert.deepEqual(failPhases, ['verifying', 'error']);
  });

  it('returns cancelled when invalidated during selfie upload', async () => {
    const guard = createScanSessionGuard();
    const token = guard.begin();
    let enrollCalled = false;

    const result = await runEnrollmentSavePipeline({
      isActive: () => guard.isActive(token),
      samples: [[0.1, 0.2]],
      poses: ['front'],
      averageDescriptor: average,
      uploadSelfie: async () => {
        guard.invalidate();
        return 'selfies/u1.jpg';
      },
      enrollFace: async () => {
        enrollCalled = true;
        return { enrolled: true };
      },
    });

    assert.equal(result.status, 'cancelled');
    assert.equal(enrollCalled, false);
  });
});
