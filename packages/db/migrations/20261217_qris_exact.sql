-- Preserve any earlier receipts. New payments always request the exact bill.
ALTER TABLE public.qris_payments ADD COLUMN IF NOT EXISTS auto_match boolean NOT NULL DEFAULT false;
ALTER TABLE public.qris_payments DROP CONSTRAINT IF EXISTS qris_payments_code_chk;
ALTER TABLE public.qris_payments ADD CONSTRAINT qris_payments_code_chk CHECK (unique_code = 0) NOT VALID;
ALTER TABLE public.qris_payments ALTER COLUMN unique_code SET DEFAULT 0;
DROP INDEX IF EXISTS public.qris_payments_pending_gross_uq;
CREATE UNIQUE INDEX IF NOT EXISTS qris_one_automatic_per_amount
  ON public.qris_payments (gross_amount) WHERE status = 'pending' AND auto_match;
