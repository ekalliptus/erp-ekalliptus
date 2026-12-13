-- POS Catalog Services & Custom Price Add-on (2026-12-14)
-- Extends inventory_items to support services (Jasa/Layanan without stock)
-- alongside physical products, plus optional cashier custom add-on pricing.

ALTER TABLE public.inventory_items
  ADD COLUMN IF NOT EXISTS item_type text NOT NULL DEFAULT 'product';

ALTER TABLE public.inventory_items
  ADD COLUMN IF NOT EXISTS allow_custom_price boolean NOT NULL DEFAULT false;

DO $$
BEGIN
  IF NOT EXISTS (
    SELECT 1
    FROM pg_constraint
    WHERE conname = 'inventory_items_item_type_check'
      AND conrelid = 'public.inventory_items'::regclass
  ) THEN
    ALTER TABLE public.inventory_items
      ADD CONSTRAINT inventory_items_item_type_check
      CHECK (item_type IN ('product', 'service'));
  END IF;
END $$;

CREATE INDEX IF NOT EXISTS inventory_items_active_type_name_idx
  ON public.inventory_items (is_active, item_type, name);
