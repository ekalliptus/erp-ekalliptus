-- Security lockdown and missing high-traffic indexes (2026-12-08)

REVOKE INSERT, UPDATE, DELETE, TRUNCATE ON TABLE public.blog_posts FROM anon, authenticated;

CREATE INDEX IF NOT EXISTS print_devices_agent_token_hash_idx
  ON public.print_devices (agent_token_hash);

CREATE INDEX IF NOT EXISTS print_jobs_device_status_created_idx
  ON public.print_jobs (device_id, status, created_at);

CREATE INDEX IF NOT EXISTS employees_role_id_idx
  ON public.employees (role_id);

CREATE INDEX IF NOT EXISTS finance_transactions_status_transacted_idx
  ON public.finance_transactions (status, transacted_at DESC);

CREATE INDEX IF NOT EXISTS audit_logs_created_at_idx
  ON public.audit_logs (created_at DESC);
