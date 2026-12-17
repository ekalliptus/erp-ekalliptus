-- QRIS payments the cashier is waiting for, confirmed by the shop's phone (2026-12-17)
--
-- The cashier opens a QRIS payment for a sale's total. The customer is asked for that total minus
-- a unique code of Rp 1 to 99, so each waiting payment has its own amount. The pay-relay app on
-- the merchant's phone reads the wallet's money-in notification and posts the amount to the ERP,
-- which marks the matching payment paid; the cashier's screen then books the sale with the code
-- as a discount, so the account grows by exactly what arrived.

CREATE TABLE IF NOT EXISTS public.qris_payments (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  -- What the sale costs before the code.
  amount bigint NOT NULL,
  unique_code integer NOT NULL,
  -- What the customer pays and the notification shows: amount - unique_code.
  gross_amount bigint NOT NULL,
  status text NOT NULL DEFAULT 'pending',
  -- 'relay' when the phone saw the money, 'cashier' when the cashier confirmed it by hand.
  confirmed_via text,
  sale_id uuid REFERENCES public.pos_sales(id) ON DELETE SET NULL,
  created_by uuid NOT NULL REFERENCES public.employees(id),
  created_at timestamptz NOT NULL DEFAULT now(),
  paid_at timestamptz,
  CONSTRAINT qris_payments_status_chk CHECK (status IN ('pending', 'paid', 'cancelled')),
  CONSTRAINT qris_payments_code_chk CHECK (unique_code BETWEEN 1 AND 99),
  CONSTRAINT qris_payments_gross_chk CHECK (amount > unique_code AND gross_amount = amount - unique_code),
  CONSTRAINT qris_payments_paid_chk CHECK (
    (status = 'paid') = (paid_at IS NOT NULL AND confirmed_via IN ('relay', 'cashier'))
  ),
  CONSTRAINT qris_payments_sale_chk CHECK (sale_id IS NULL OR status = 'paid')
);

-- Two payments waiting at once never share an amount, so a notification matches at most one.
CREATE UNIQUE INDEX IF NOT EXISTS qris_payments_pending_gross_uq
  ON public.qris_payments (gross_amount) WHERE status = 'pending';
CREATE INDEX IF NOT EXISTS qris_payments_gross_created_idx
  ON public.qris_payments (gross_amount, created_at DESC);

-- Every signed notification the phone sends, matched or not: the nonce stops a replay, and an
-- unmatched one is money that arrived without a waiting payment.
CREATE TABLE IF NOT EXISTS public.qris_payment_signals (
  nonce text PRIMARY KEY,
  gross_amount bigint NOT NULL,
  payment_id uuid REFERENCES public.qris_payments(id) ON DELETE SET NULL,
  received_at timestamptz NOT NULL DEFAULT now()
);

ALTER TABLE public.pos_sales
  ADD COLUMN IF NOT EXISTS qris_payment_id uuid REFERENCES public.qris_payments(id) ON DELETE SET NULL;
CREATE UNIQUE INDEX IF NOT EXISTS pos_sales_qris_payment_uq
  ON public.pos_sales (qris_payment_id) WHERE qris_payment_id IS NOT NULL;

DO $$
DECLARE
  target text;
  tbl text;
BEGIN
  FOREACH tbl IN ARRAY ARRAY['qris_payments', 'qris_payment_signals'] LOOP
    EXECUTE format('ALTER TABLE public.%I ENABLE ROW LEVEL SECURITY', tbl);
    FOREACH target IN ARRAY ARRAY['anon', 'authenticated'] LOOP
      IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = target) THEN
        EXECUTE format('REVOKE INSERT, UPDATE, DELETE, TRUNCATE ON TABLE public.%I FROM %I', tbl, target);
      END IF;
    END LOOP;
  END LOOP;
END $$;
