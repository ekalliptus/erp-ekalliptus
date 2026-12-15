-- Service catalog modifiers and work orders for laptop repair (2026-12-15)
--
-- A repair job is a service from the existing POS catalog (inventory_items with item_type
-- 'service') plus the options the cashier picks for it: device class, how hard the job is,
-- priority, where it is done. Spare parts stay ordinary products, sold on their own lines.
--
-- Every repair is taken on a work order. A job priced on the spot is invoiced at once; a job that
-- waits for diagnosis stays 'pending_diagnosis' until a technician prices it. Paying turns the
-- charged lines into an ordinary POS sale, so stock, finance, receipts, and voids work as before.
--
-- Names and rupiah are copied onto the order when it is taken, so later catalog changes never
-- rewrite what a customer was charged.

CREATE TABLE IF NOT EXISTS public.service_categories (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  code text NOT NULL,
  name text NOT NULL,
  sort_order integer NOT NULL DEFAULT 0,
  is_active boolean NOT NULL DEFAULT true,
  created_at timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT service_categories_code_uq UNIQUE (code)
);

ALTER TABLE public.inventory_items
  ADD COLUMN IF NOT EXISTS service_category_id uuid REFERENCES public.service_categories(id) ON DELETE SET NULL,
  ADD COLUMN IF NOT EXISTS base_minutes integer NOT NULL DEFAULT 0,
  ADD COLUMN IF NOT EXISTS difficulty_points integer NOT NULL DEFAULT 0,
  ADD COLUMN IF NOT EXISTS diagnosis_required boolean NOT NULL DEFAULT false;

DO $$
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint
    WHERE conname = 'inventory_items_service_effort_chk' AND conrelid = 'public.inventory_items'::regclass
  ) THEN
    ALTER TABLE public.inventory_items
      ADD CONSTRAINT inventory_items_service_effort_chk CHECK (base_minutes >= 0 AND difficulty_points >= 0);
  END IF;
END $$;

CREATE TABLE IF NOT EXISTS public.modifier_groups (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  code text NOT NULL,
  name text NOT NULL,
  -- 'global' groups (device class, priority, location) are offered on many services.
  scope text NOT NULL DEFAULT 'service',
  selection text NOT NULL,
  is_required boolean NOT NULL DEFAULT false,
  max_select integer,
  sort_order integer NOT NULL DEFAULT 0,
  is_active boolean NOT NULL DEFAULT true,
  created_at timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT modifier_groups_code_uq UNIQUE (code),
  CONSTRAINT modifier_groups_scope_chk CHECK (scope IN ('global', 'service')),
  CONSTRAINT modifier_groups_selection_chk CHECK (selection IN ('single', 'multi')),
  CONSTRAINT modifier_groups_max_select_chk CHECK (max_select IS NULL OR (selection = 'multi' AND max_select >= 1))
);

CREATE TABLE IF NOT EXISTS public.modifier_options (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  group_id uuid NOT NULL REFERENCES public.modifier_groups(id) ON DELETE CASCADE,
  code text NOT NULL,
  name text NOT NULL,
  adjustment_type text NOT NULL,
  -- Rupiah for a 'fixed' option, negative when it takes some off.
  amount bigint NOT NULL DEFAULT 0,
  -- Basis points of the base price for a 'percent' option: 2000 is 20%.
  percent_bp integer NOT NULL DEFAULT 0,
  extra_minutes integer NOT NULL DEFAULT 0,
  difficulty_points integer NOT NULL DEFAULT 0,
  is_default boolean NOT NULL DEFAULT false,
  sort_order integer NOT NULL DEFAULT 0,
  is_active boolean NOT NULL DEFAULT true,
  created_at timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT modifier_options_group_code_uq UNIQUE (group_id, code),
  CONSTRAINT modifier_options_adjustment_chk CHECK (
    (adjustment_type = 'fixed' AND percent_bp = 0)
    OR (adjustment_type = 'percent' AND amount = 0 AND percent_bp BETWEEN 1 AND 100000)
  ),
  CONSTRAINT modifier_options_effort_chk CHECK (extra_minutes >= 0 AND difficulty_points >= 0)
);

-- The cashier starts on at most one option per group.
CREATE UNIQUE INDEX IF NOT EXISTS modifier_options_one_default_idx
  ON public.modifier_options (group_id) WHERE is_default AND is_active;

CREATE TABLE IF NOT EXISTS public.service_modifier_groups (
  service_id uuid NOT NULL REFERENCES public.inventory_items(id) ON DELETE CASCADE,
  group_id uuid NOT NULL REFERENCES public.modifier_groups(id) ON DELETE CASCADE,
  sort_order integer NOT NULL DEFAULT 0,
  PRIMARY KEY (service_id, group_id)
);

CREATE TABLE IF NOT EXISTS public.work_orders (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  wo_number text NOT NULL,
  -- From the cashier's device, so a retried submission does not open a second order.
  request_id uuid,
  status text NOT NULL DEFAULT 'pending_diagnosis',
  customer_name text NOT NULL,
  customer_phone text,
  device_label text NOT NULL,
  device_serial text,
  complaint text NOT NULL,
  received_with text,
  technician_id uuid REFERENCES public.employees(id) ON DELETE SET NULL,
  estimate_min bigint NOT NULL DEFAULT 0,
  estimate_max bigint NOT NULL DEFAULT 0,
  -- Set when the order is paid; a job that ends up free is invoiced without a sale.
  sale_id uuid REFERENCES public.pos_sales(id) ON DELETE RESTRICT,
  cancel_reason text,
  created_by uuid NOT NULL REFERENCES public.employees(id),
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  invoiced_at timestamptz,
  CONSTRAINT work_orders_number_uq UNIQUE (wo_number),
  CONSTRAINT work_orders_request_id_uq UNIQUE (request_id),
  CONSTRAINT work_orders_status_chk CHECK (
    status IN ('pending_diagnosis', 'in_progress', 'ready', 'invoiced', 'cancelled')
  ),
  CONSTRAINT work_orders_estimate_chk CHECK (estimate_min >= 0 AND estimate_max >= estimate_min),
  CONSTRAINT work_orders_invoiced_chk CHECK (status <> 'invoiced' OR invoiced_at IS NOT NULL),
  CONSTRAINT work_orders_sale_chk CHECK (sale_id IS NULL OR status = 'invoiced')
);

CREATE INDEX IF NOT EXISTS work_orders_status_created_idx ON public.work_orders (status, created_at DESC);

CREATE TABLE IF NOT EXISTS public.work_order_items (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  work_order_id uuid NOT NULL REFERENCES public.work_orders(id) ON DELETE CASCADE,
  line_kind text NOT NULL,
  inventory_item_id uuid REFERENCES public.inventory_items(id) ON DELETE SET NULL,
  -- A spare part names the labor line it was fitted on.
  labor_item_id uuid REFERENCES public.work_order_items(id) ON DELETE CASCADE,
  sku text,
  item_name text NOT NULL,
  qty integer NOT NULL DEFAULT 1,
  base_price bigint NOT NULL DEFAULT 0,
  unit_price bigint NOT NULL,
  line_total bigint NOT NULL,
  -- The customer brought the part; it is fitted but not sold.
  customer_supplied_part boolean NOT NULL DEFAULT false,
  minutes integer NOT NULL DEFAULT 0,
  difficulty_points integer NOT NULL DEFAULT 0,
  technician_note text,
  sort_order integer NOT NULL DEFAULT 0,
  created_at timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT work_order_items_kind_chk CHECK (line_kind IN ('service_labor', 'sparepart')),
  CONSTRAINT work_order_items_money_chk CHECK (qty > 0 AND unit_price >= 0 AND line_total = unit_price * qty),
  CONSTRAINT work_order_items_effort_chk CHECK (minutes >= 0 AND difficulty_points >= 0),
  CONSTRAINT work_order_items_link_chk CHECK (line_kind = 'sparepart' OR labor_item_id IS NULL),
  CONSTRAINT work_order_items_own_part_chk CHECK (line_kind = 'service_labor' OR NOT customer_supplied_part)
);

CREATE INDEX IF NOT EXISTS work_order_items_order_idx ON public.work_order_items (work_order_id, sort_order);

CREATE TABLE IF NOT EXISTS public.work_order_item_modifiers (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  work_order_item_id uuid NOT NULL REFERENCES public.work_order_items(id) ON DELETE CASCADE,
  -- Kept for reporting; NULL once the option is deleted, while the copy below stays.
  modifier_option_id uuid REFERENCES public.modifier_options(id) ON DELETE SET NULL,
  group_name text NOT NULL,
  option_name text NOT NULL,
  adjustment_type text NOT NULL,
  amount bigint NOT NULL DEFAULT 0,
  percent_bp integer NOT NULL DEFAULT 0,
  -- The rupiah this option added to the job, negative when it took some off.
  price_delta bigint NOT NULL,
  extra_minutes integer NOT NULL DEFAULT 0,
  difficulty_points integer NOT NULL DEFAULT 0,
  sort_order integer NOT NULL DEFAULT 0,
  CONSTRAINT work_order_item_modifiers_type_chk CHECK (adjustment_type IN ('fixed', 'percent'))
);

CREATE INDEX IF NOT EXISTS work_order_item_modifiers_item_idx
  ON public.work_order_item_modifiers (work_order_item_id, sort_order);

-- Only charged lines reach a sale, so pos_sale_items keeps its rule that every line is worth more
-- than zero; free labor stays on the work order and its receipt.
ALTER TABLE public.pos_sale_items
  ADD COLUMN IF NOT EXISTS work_order_item_id uuid REFERENCES public.work_order_items(id) ON DELETE SET NULL;

-- Same lockdown as every other ERP table: the API (service role) writes, anon/authenticated cannot.
-- The Supabase roles do not exist in every environment (for example a bare test database), so only
-- revoke from the ones that are there.
DO $$
DECLARE
  target text;
  tbl text;
BEGIN
  FOREACH tbl IN ARRAY ARRAY[
    'service_categories', 'modifier_groups', 'modifier_options', 'service_modifier_groups',
    'work_orders', 'work_order_items', 'work_order_item_modifiers'
  ] LOOP
    EXECUTE format('ALTER TABLE public.%I ENABLE ROW LEVEL SECURITY', tbl);
    FOREACH target IN ARRAY ARRAY['anon', 'authenticated'] LOOP
      IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = target) THEN
        EXECUTE format('REVOKE INSERT, UPDATE, DELETE, TRUNCATE ON TABLE public.%I FROM %I', tbl, target);
      END IF;
    END LOOP;
  END LOOP;
END $$;
