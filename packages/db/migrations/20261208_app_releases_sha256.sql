-- Add optional SHA-256 hex checksum column to app_releases for OTA APK verification
ALTER TABLE public.app_releases
  ADD COLUMN IF NOT EXISTS file_sha256 text;

DO $$
BEGIN
  IF NOT EXISTS (
    SELECT 1
    FROM pg_constraint
    WHERE conname = 'app_releases_file_sha256_hex_chk'
  ) THEN
    ALTER TABLE public.app_releases
      ADD CONSTRAINT app_releases_file_sha256_hex_chk
      CHECK (file_sha256 IS NULL OR file_sha256 ~ '^[0-9a-f]{64}$');
  END IF;
END $$;
