-- Enable Row Level Security on all ERP public tables and revoke PostgREST anon/authenticated writes.
-- With RLS enabled and zero permissive policies, anon/authenticated JWTs cannot read or mutate
-- ERP data via PostgREST while postgres and service_role retain full access for the Node API.

DO $$
DECLARE
  tbl text;
  tables text[] := ARRAY[
    'roles',
    'permissions',
    'role_permissions',
    'employees',
    'finance_accounts',
    'finance_categories',
    'finance_transactions',
    'finance_obligations',
    'warehouses',
    'inventory_items',
    'inventory_stocks',
    'stock_movements',
    'suppliers',
    'purchase_orders',
    'office_locations',
    'attendances',
    'payroll_runs',
    'payroll_items',
    'audit_logs',
    'erp_events',
    'device_tokens',
    'notifications',
    'app_releases',
    'pos_sales',
    'pos_sale_items',
    'portfolio_projects',
    'ai_feature_configs',
    'ai_usage_logs',
    'print_devices',
    'print_pricing_rules',
    'print_jobs',
    'print_wa_outbox'
  ];
BEGIN
  FOREACH tbl IN ARRAY tables LOOP
    IF to_regclass(format('public.%I', tbl)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE public.%I ENABLE ROW LEVEL SECURITY', tbl);
      EXECUTE format('REVOKE INSERT, UPDATE, DELETE, TRUNCATE ON TABLE public.%I FROM anon, authenticated', tbl);
    END IF;
  END LOOP;
END $$;
