export interface VerifiedFaceResult {
  selfieKey: string;
  descriptor: number[];
  model: 'web_faceapi_128d';
  similarityPercent?: number;
}
