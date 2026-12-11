-- Printer maintenance runs (2026-12-11)
-- One row per maintenance command requested from ERP Web or Android. `id` is the client's request_id, so a
-- retried request lands on the same row instead of starting a second physical action.

CREATE TABLE IF NOT EXISTS public.print_maintenance_runs (
  id uuid PRIMARY KEY,
  device_id uuid NOT NULL REFERENCES public.print_devices(id) ON DELETE CASCADE,
  action text NOT NULL,
  status text NOT NULL DEFAULT 'queued',
  requested_by uuid REFERENCES public.employees(id) ON DELETE SET NULL,
  requested_by_name text,
  requested_at timestamptz NOT NULL DEFAULT now(),
  started_at timestamptz,
  finished_at timestamptz,
  message text,
  CONSTRAINT print_maintenance_runs_action_chk CHECK (
    action IN (
      'clean_1', 'clean_2', 'clean_3', 'verify_page', 'quality_report',
      'align', 'status_report', 'paper_feed_clean', 'smear_clean'
    )
  ),
  CONSTRAINT print_maintenance_runs_status_chk CHECK (
    status IN ('queued', 'running', 'succeeded', 'failed', 'needs_scan', 'unknown')
  )
);

-- History is always read newest first for one device.
CREATE INDEX IF NOT EXISTS print_maintenance_runs_device_requested_idx
  ON public.print_maintenance_runs (device_id, requested_at DESC);

-- A printer runs at most one maintenance action at a time, and it is the device row lock plus this
-- constraint together that keeps two web/mobile requests from both starting.
CREATE UNIQUE INDEX IF NOT EXISTS print_maintenance_runs_device_active_uq
  ON public.print_maintenance_runs (device_id)
  WHERE status IN ('queued', 'running');

-- Owner is the only role that starts with this; grant it to other roles from the RBAC matrix.
-- The id is fixed so the permission list keeps a stable, documented order.
INSERT INTO public.permissions (id, module, action)
VALUES ('00000000-0000-4000-8000-00000000cc09'::uuid, 'printer', 'maintain')
ON CONFLICT (module, action) DO NOTHING;

INSERT INTO public.role_permissions (role_id, permission_id)
SELECT r.id, p.id
FROM public.roles r
CROSS JOIN public.permissions p
WHERE r.code = 'owner' AND p.module = 'printer' AND p.action = 'maintain'
ON CONFLICT (role_id, permission_id) DO NOTHING;

-- Same lockdown as every other ERP table: the API (service role) writes, anon/authenticated cannot.
-- The Supabase roles do not exist in every environment (for example a bare test database), so only
-- revoke from the ones that are there.
ALTER TABLE public.print_maintenance_runs ENABLE ROW LEVEL SECURITY;

DO $$
DECLARE
  target text;
BEGIN
  FOREACH target IN ARRAY ARRAY['anon', 'authenticated'] LOOP
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = target) THEN
      EXECUTE format(
        'REVOKE INSERT, UPDATE, DELETE, TRUNCATE ON TABLE public.print_maintenance_runs FROM %I',
        target
      );
    END IF;
  END LOOP;
END $$;
