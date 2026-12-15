-- Website orders (2026-12-14)
-- One row per order a visitor sends from the ekalliptus.com order form. The Owner reads them in
-- Web ERP and the Android app. `request_id` comes from the visitor's browser, so a submission that
-- is retried lands on the same row instead of a second order; it is NULL for pages that were
-- cached before it existed.

CREATE TABLE IF NOT EXISTS public.website_orders (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  request_id uuid,
  customer_name text NOT NULL,
  whatsapp text NOT NULL,
  description text NOT NULL,
  service_type text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT website_orders_request_id_uq UNIQUE (request_id),
  CONSTRAINT website_orders_service_type_chk CHECK (service_type IN ('website', 'mobile', 'maintenance'))
);

CREATE INDEX IF NOT EXISTS website_orders_created_idx ON public.website_orders (created_at DESC);

-- Same lockdown as every other ERP table: the API (service role) writes, anon/authenticated cannot.
-- The Supabase roles do not exist in every environment (for example a bare test database), so only
-- revoke from the ones that are there.
ALTER TABLE public.website_orders ENABLE ROW LEVEL SECURITY;

DO $$
DECLARE
  target text;
BEGIN
  FOREACH target IN ARRAY ARRAY['anon', 'authenticated'] LOOP
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = target) THEN
      EXECUTE format(
        'REVOKE INSERT, UPDATE, DELETE, TRUNCATE ON TABLE public.website_orders FROM %I',
        target
      );
    END IF;
  END LOOP;
END $$;
