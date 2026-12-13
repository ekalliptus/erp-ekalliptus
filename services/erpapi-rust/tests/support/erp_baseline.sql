CREATE TABLE "ai_feature_configs" (
	"feature_key" text PRIMARY KEY NOT NULL,
	"is_enabled" boolean DEFAULT true NOT NULL,
	"provider" text DEFAULT 'zai' NOT NULL,
	"custom_endpoint" text,
	"model" text DEFAULT 'glm-4.5-air' NOT NULL,
	"api_key_encrypted" text,
	"api_key_masked" text,
	"use_shared_key" boolean DEFAULT false NOT NULL,
	"system_prompt" text DEFAULT '' NOT NULL,
	"temperature" real DEFAULT 0.7 NOT NULL,
	"max_tokens" integer DEFAULT 512 NOT NULL,
	"assistant_name" text DEFAULT 'eBot' NOT NULL,
	"greeting_message" text DEFAULT '' NOT NULL,
	"handoff_phrases" jsonb DEFAULT '[]'::jsonb NOT NULL,
	"fallback_messages" jsonb DEFAULT '[]'::jsonb NOT NULL,
	"extra_instructions" text DEFAULT '' NOT NULL,
	"updated_by" uuid,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "ai_feature_configs_feature_chk" CHECK (feature_key IN ('consult', 'portfolio_autofill', 'blog_autofill', 'blog_cover')),
	CONSTRAINT "ai_feature_configs_provider_chk" CHECK (provider IN ('zai', 'gemini', 'openai', 'openrouter', 'groq', 'custom')),
	CONSTRAINT "ai_feature_configs_temp_chk" CHECK (temperature >= 0 AND temperature <= 2),
	CONSTRAINT "ai_feature_configs_tokens_chk" CHECK (max_tokens >= 64 AND max_tokens <= 8192)
);
--> statement-breakpoint
CREATE TABLE "ai_usage_logs" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"feature_key" text NOT NULL,
	"provider" text NOT NULL,
	"model" text NOT NULL,
	"status" text NOT NULL,
	"latency_ms" integer DEFAULT 0 NOT NULL,
	"prompt_tokens" integer,
	"completion_tokens" integer,
	"total_tokens" integer,
	"error_message" text,
	"actor_id" uuid,
	"source" text DEFAULT 'erp' NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "app_releases" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"platform" text NOT NULL,
	"version" text NOT NULL,
	"build_number" integer NOT NULL,
	"title" text NOT NULL,
	"changelog" jsonb NOT NULL,
	"download_url" text,
	"file_object_key" text,
	"file_size_bytes" bigint,
	"file_sha256" text,
	"is_mandatory" boolean DEFAULT false NOT NULL,
	"is_published" boolean DEFAULT true NOT NULL,
	"published_at" timestamp with time zone DEFAULT now() NOT NULL,
	"created_by" uuid,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "app_releases_platform_build_uq" UNIQUE("platform","build_number"),
	CONSTRAINT "app_releases_platform_chk" CHECK (platform IN ('android', 'web'))
);
--> statement-breakpoint
CREATE TABLE "attendances" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"employee_id" uuid NOT NULL,
	"office_id" uuid,
	"attendance_date" date NOT NULL,
	"clock_in_at" timestamp with time zone,
	"clock_out_at" timestamp with time zone,
	"clock_in_lat" double precision,
	"clock_in_lng" double precision,
	"clock_out_lat" double precision,
	"clock_out_lng" double precision,
	"clock_in_selfie_key" text,
	"clock_out_selfie_key" text,
	"clock_in_method" text,
	"clock_out_method" text,
	"clock_in_ip" text,
	"clock_out_ip" text,
	"clock_in_device" jsonb,
	"clock_out_device" jsonb,
	"status" text DEFAULT 'present' NOT NULL,
	"late_minutes" integer DEFAULT 0 NOT NULL,
	"overtime_minutes" integer DEFAULT 0 NOT NULL,
	"note" text,
	"approval_status" text DEFAULT 'approved' NOT NULL,
	"approved_by" uuid,
	CONSTRAINT "attendances_employee_date_uq" UNIQUE("employee_id","attendance_date"),
	CONSTRAINT "attendances_status_chk" CHECK (status IN ('present', 'late', 'leave', 'sick', 'absent')),
	CONSTRAINT "attendances_approval_status_chk" CHECK (approval_status IN ('pending', 'approved', 'rejected'))
);
--> statement-breakpoint
CREATE TABLE "audit_logs" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"actor_id" uuid,
	"platform" text NOT NULL,
	"module" text NOT NULL,
	"action" text NOT NULL,
	"entity_id" text,
	"before_data" jsonb,
	"after_data" jsonb,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "audit_logs_platform_chk" CHECK (platform IN ('web', 'flutter', 'system'))
);
--> statement-breakpoint
CREATE TABLE "device_tokens" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"auth_user_id" text NOT NULL,
	"token" text NOT NULL,
	"platform" text NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "device_tokens_token_uq" UNIQUE("token"),
	CONSTRAINT "device_tokens_platform_chk" CHECK (platform IN ('web', 'flutter'))
);
--> statement-breakpoint
CREATE TABLE "employees" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"auth_user_id" text,
	"role_id" uuid NOT NULL,
	"employee_code" text NOT NULL,
	"full_name" text NOT NULL,
	"email" text NOT NULL,
	"username" text,
	"claim_code_hash" text,
	"phone" text,
	"base_salary" bigint DEFAULT 0 NOT NULL,
	"is_active" boolean DEFAULT true NOT NULL,
	"avatar_object_key" text,
	"face_descriptors" jsonb,
	"face_reference_selfie_key" text,
	"face_enrolled_at" timestamp with time zone,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "employees_auth_user_id_unique" UNIQUE("auth_user_id"),
	CONSTRAINT "employees_employee_code_unique" UNIQUE("employee_code"),
	CONSTRAINT "employees_email_unique" UNIQUE("email"),
	CONSTRAINT "employees_username_unique" UNIQUE("username")
);
--> statement-breakpoint
CREATE TABLE "erp_events" (
	"id" bigserial PRIMARY KEY NOT NULL,
	"channel" text NOT NULL,
	"event_type" text NOT NULL,
	"payload" jsonb NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "finance_accounts" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"name" text NOT NULL,
	"type" text NOT NULL,
	"account_number" text,
	"balance" bigint DEFAULT 0 NOT NULL,
	"is_active" boolean DEFAULT true NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "finance_accounts_name_unique" UNIQUE("name"),
	CONSTRAINT "finance_accounts_type_chk" CHECK (type IN ('cash', 'bank', 'ewallet', 'qris'))
);
--> statement-breakpoint
CREATE TABLE "finance_categories" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"name" text NOT NULL,
	"kind" text NOT NULL,
	CONSTRAINT "finance_categories_name_kind_uq" UNIQUE("name","kind"),
	CONSTRAINT "finance_categories_kind_chk" CHECK (kind IN ('income', 'expense'))
);
--> statement-breakpoint
CREATE TABLE "finance_obligations" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"kind" text NOT NULL,
	"counterparty_name" text NOT NULL,
	"amount" bigint NOT NULL,
	"paid_amount" bigint DEFAULT 0 NOT NULL,
	"due_date" date,
	"status" text DEFAULT 'open' NOT NULL,
	"note" text,
	"created_by" uuid NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "finance_obligations_kind_chk" CHECK (kind IN ('receivable', 'payable')),
	CONSTRAINT "finance_obligations_amount_pos_chk" CHECK (amount > 0),
	CONSTRAINT "finance_obligations_status_chk" CHECK (status IN ('open', 'partial', 'paid', 'void'))
);
--> statement-breakpoint
CREATE TABLE "finance_transactions" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"account_id" uuid NOT NULL,
	"target_account_id" uuid,
	"category_id" uuid,
	"type" text NOT NULL,
	"amount" bigint NOT NULL,
	"description" text DEFAULT '' NOT NULL,
	"reference_type" text,
	"reference_id" uuid,
	"receipt_object_key" text,
	"status" text DEFAULT 'posted' NOT NULL,
	"created_by" uuid NOT NULL,
	"approved_by" uuid,
	"transacted_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "finance_tx_amount_pos_chk" CHECK (amount > 0),
	CONSTRAINT "finance_tx_type_chk" CHECK (type IN ('income', 'expense', 'transfer')),
	CONSTRAINT "finance_tx_status_chk" CHECK (status IN ('pending', 'posted', 'void'))
);
--> statement-breakpoint
CREATE TABLE "inventory_items" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"sku" text NOT NULL,
	"barcode" text,
	"name" text NOT NULL,
	"unit" text DEFAULT 'pcs' NOT NULL,
	"cost_price" bigint DEFAULT 0 NOT NULL,
	"sell_price" bigint DEFAULT 0 NOT NULL,
	"min_stock" integer DEFAULT 0 NOT NULL,
	"image_object_key" text,
	"is_active" boolean DEFAULT true NOT NULL,
	"item_type" text DEFAULT 'product' NOT NULL,
	"allow_custom_price" boolean DEFAULT false NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "inventory_items_sku_unique" UNIQUE("sku"),
	CONSTRAINT "inventory_items_barcode_unique" UNIQUE("barcode"),
	CONSTRAINT "inventory_items_item_type_check" CHECK (item_type IN ('product', 'service'))
);
--> statement-breakpoint
CREATE INDEX "inventory_items_active_type_name_idx" ON "inventory_items" ("is_active", "item_type", "name");
--> statement-breakpoint
CREATE TABLE "inventory_stocks" (
	"item_id" uuid NOT NULL,
	"warehouse_id" uuid NOT NULL,
	"qty" integer DEFAULT 0 NOT NULL,
	CONSTRAINT "inventory_stocks_item_id_warehouse_id_pk" PRIMARY KEY("item_id","warehouse_id"),
	CONSTRAINT "inventory_stocks_qty_nonneg_chk" CHECK (qty >= 0)
);
--> statement-breakpoint
CREATE TABLE "notifications" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"recipient_auth_user_id" text NOT NULL,
	"actor_employee_id" uuid,
	"module" text NOT NULL,
	"event_type" text NOT NULL,
	"title" text NOT NULL,
	"body" text NOT NULL,
	"entity_id" text,
	"payload" jsonb,
	"pushed_at" timestamp with time zone,
	"read_at" timestamp with time zone,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "office_locations" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"name" text NOT NULL,
	"latitude" double precision NOT NULL,
	"longitude" double precision NOT NULL,
	"radius_meters" integer DEFAULT 150 NOT NULL,
	"work_start_time" text DEFAULT '09:00' NOT NULL,
	"work_end_time" text DEFAULT '17:00' NOT NULL,
	CONSTRAINT "office_locations_name_unique" UNIQUE("name")
);
--> statement-breakpoint
CREATE TABLE "payroll_items" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"payroll_run_id" uuid NOT NULL,
	"employee_id" uuid NOT NULL,
	"base_salary" bigint NOT NULL,
	"allowances" bigint DEFAULT 0 NOT NULL,
	"overtime_pay" bigint DEFAULT 0 NOT NULL,
	"deductions" bigint DEFAULT 0 NOT NULL,
	"net_salary" bigint GENERATED ALWAYS AS (base_salary + allowances + overtime_pay - deductions) STORED NOT NULL,
	"slip_pdf_object_key" text,
	"finance_transaction_id" uuid,
	CONSTRAINT "payroll_items_run_employee_uq" UNIQUE("payroll_run_id","employee_id")
);
--> statement-breakpoint
CREATE TABLE "payroll_runs" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"period_start" date NOT NULL,
	"period_end" date NOT NULL,
	"status" text DEFAULT 'draft' NOT NULL,
	"total_disbursed" bigint DEFAULT 0 NOT NULL,
	"finance_account_id" uuid,
	"approved_by" uuid,
	"paid_at" timestamp with time zone,
	"created_by" uuid NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "payroll_runs_status_chk" CHECK (status IN ('draft', 'approved', 'paid'))
);
--> statement-breakpoint
CREATE TABLE "permissions" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"module" text NOT NULL,
	"action" text NOT NULL,
	CONSTRAINT "permissions_module_action_uq" UNIQUE("module","action")
);
--> statement-breakpoint
CREATE TABLE "portfolio_projects" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"slug" text NOT NULL,
	"title" text NOT NULL,
	"tagline" text DEFAULT '' NOT NULL,
	"summary" text DEFAULT '' NOT NULL,
	"category" text DEFAULT 'website' NOT NULL,
	"offer_type" text DEFAULT 'hybrid' NOT NULL,
	"availability_status" text DEFAULT 'available' NOT NULL,
	"price_type" text DEFAULT 'fixed' NOT NULL,
	"price_amount" bigint,
	"original_price_amount" bigint,
	"currency" text DEFAULT 'IDR' NOT NULL,
	"client_name" text,
	"delivery_estimate" text,
	"demo_url" text,
	"cover_image_key" text,
	"cover_image_url" text,
	"gallery_image_keys" jsonb DEFAULT '[]'::jsonb NOT NULL,
	"gallery_image_urls" jsonb DEFAULT '[]'::jsonb NOT NULL,
	"tech_stack" jsonb DEFAULT '[]'::jsonb NOT NULL,
	"highlights" jsonb DEFAULT '[]'::jsonb NOT NULL,
	"whatsapp_prefill" text,
	"is_featured" boolean DEFAULT false NOT NULL,
	"is_published" boolean DEFAULT false NOT NULL,
	"sort_order" integer DEFAULT 0 NOT NULL,
	"published_at" timestamp with time zone,
	"created_by" uuid,
	"updated_by" uuid,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "portfolio_projects_slug_unique" UNIQUE("slug"),
	CONSTRAINT "portfolio_projects_category_chk" CHECK (category IN ('website', 'mobile_app', 'web_mobile', 'desktop', 'desktop_mobile', 'erp_system', 'ui_ux', 'automation', 'other')),
	CONSTRAINT "portfolio_projects_offer_type_chk" CHECK (offer_type IN ('ready_to_buy', 'custom_similar', 'hybrid')),
	CONSTRAINT "portfolio_projects_availability_chk" CHECK (availability_status IN ('available', 'custom_only', 'sold')),
	CONSTRAINT "portfolio_projects_price_type_chk" CHECK (price_type IN ('fixed', 'starting_from', 'negotiable')),
	CONSTRAINT "portfolio_projects_price_nonneg_chk" CHECK (price_amount IS NULL OR price_amount >= 0),
	CONSTRAINT "portfolio_projects_orig_price_nonneg_chk" CHECK (original_price_amount IS NULL OR original_price_amount >= 0)
);
--> statement-breakpoint
CREATE TABLE "pos_sale_items" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"sale_id" uuid NOT NULL,
	"inventory_item_id" uuid,
	"sku" text,
	"item_name" text NOT NULL,
	"unit" text DEFAULT 'pcs' NOT NULL,
	"qty" integer NOT NULL,
	"unit_price" bigint NOT NULL,
	"unit_cost" bigint DEFAULT 0 NOT NULL,
	"line_total" bigint NOT NULL,
	CONSTRAINT "pos_sale_items_qty_pos_chk" CHECK (qty > 0),
	CONSTRAINT "pos_sale_items_unit_price_pos_chk" CHECK (unit_price > 0),
	CONSTRAINT "pos_sale_items_line_total_pos_chk" CHECK (line_total > 0)
);
--> statement-breakpoint
CREATE TABLE "pos_sales" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"sale_number" text NOT NULL,
	"warehouse_id" uuid,
	"account_id" uuid NOT NULL,
	"finance_transaction_id" uuid,
	"cashier_id" uuid NOT NULL,
	"customer_name" text,
	"payment_method" text NOT NULL,
	"subtotal" bigint NOT NULL,
	"discount_type" text DEFAULT 'none' NOT NULL,
	"discount_value" bigint DEFAULT 0 NOT NULL,
	"discount_amount" bigint DEFAULT 0 NOT NULL,
	"tax_percent" integer DEFAULT 0 NOT NULL,
	"tax_amount" bigint DEFAULT 0 NOT NULL,
	"total_amount" bigint NOT NULL,
	"paid_amount" bigint NOT NULL,
	"change_amount" bigint DEFAULT 0 NOT NULL,
	"status" text DEFAULT 'completed' NOT NULL,
	"note" text,
	"receipt_pdf_object_key" text,
	"voided_by" uuid,
	"voided_at" timestamp with time zone,
	"void_reason" text,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "pos_sales_sale_number_unique" UNIQUE("sale_number"),
	CONSTRAINT "pos_sales_payment_method_chk" CHECK (payment_method IN ('cash', 'qris', 'transfer', 'ewallet')),
	CONSTRAINT "pos_sales_discount_type_chk" CHECK (discount_type IN ('none', 'amount', 'percent')),
	CONSTRAINT "pos_sales_status_chk" CHECK (status IN ('completed', 'void')),
	CONSTRAINT "pos_sales_total_pos_chk" CHECK (total_amount > 0),
	CONSTRAINT "pos_sales_paid_ge_total_chk" CHECK (paid_amount >= total_amount),
	CONSTRAINT "pos_sales_tax_percent_chk" CHECK (tax_percent >= 0 AND tax_percent <= 100)
);
--> statement-breakpoint
CREATE TABLE "print_devices" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"device_name" text NOT NULL,
	"host" text,
	"mdns_host" text,
	"model" text DEFAULT 'HP Smart Tank 580-590 series' NOT NULL,
	"agent_token_hash" text NOT NULL,
	"is_active" boolean DEFAULT true NOT NULL,
	"last_heartbeat_at" timestamp with time zone,
	"printer_state" text DEFAULT 'unknown' NOT NULL,
	"printer_state_reasons" jsonb DEFAULT '[]'::jsonb NOT NULL,
	"ink_levels" jsonb DEFAULT '[]'::jsonb NOT NULL,
	"capabilities" jsonb DEFAULT '{}'::jsonb NOT NULL,
	"openwa_status" text DEFAULT 'disconnected' NOT NULL,
	"openwa_qr_code" text,
	"openwa_link_code" text,
	"openwa_qr_updated_at" timestamp with time zone,
	"dry_run_mode" boolean DEFAULT false NOT NULL,
	"pending_command" text,
	"pending_command_payload" jsonb DEFAULT '{}'::jsonb NOT NULL,
	"pending_command_at" timestamp with time zone,
	"last_command_result" text,
	"created_by" uuid,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "print_jobs" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"job_code" text NOT NULL,
	"source" text DEFAULT 'whatsapp' NOT NULL,
	"device_id" uuid,
	"wa_message_id" text,
	"wa_chat_id" text,
	"customer_name" text,
	"customer_phone" text,
	"customer_note" text,
	"file_name" text NOT NULL,
	"file_mime" text NOT NULL,
	"file_size_bytes" bigint NOT NULL,
	"file_object_key" text NOT NULL,
	"detected_page_count" integer DEFAULT 1 NOT NULL,
	"paper_size" text DEFAULT 'a4' NOT NULL,
	"color_mode" text DEFAULT 'color' NOT NULL,
	"quality" text DEFAULT 'normal' NOT NULL,
	"copies" integer DEFAULT 1 NOT NULL,
	"orientation" text DEFAULT 'auto' NOT NULL,
	"fit" text DEFAULT 'contain' NOT NULL,
	"borderless" boolean DEFAULT false NOT NULL,
	"duplex" boolean DEFAULT false NOT NULL,
	"page_range" text,
	"pages_to_print" integer DEFAULT 1 NOT NULL,
	"unit_price_per_page" bigint DEFAULT 0 NOT NULL,
	"discount_amount" bigint DEFAULT 0 NOT NULL,
	"total_price" bigint DEFAULT 0 NOT NULL,
	"status" text DEFAULT 'pending_approval' NOT NULL,
	"reject_reason" text,
	"ipp_job_id" integer,
	"error_message" text,
	"finance_account_id" uuid,
	"finance_transaction_id" uuid,
	"finance_posted_at" timestamp with time zone,
	"approved_by" uuid,
	"approved_at" timestamp with time zone,
	"printed_at" timestamp with time zone,
	"file_deleted_at" timestamp with time zone,
	"created_by" uuid,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "print_jobs_job_code_unique" UNIQUE("job_code"),
	CONSTRAINT "print_jobs_source_chk" CHECK (source IN ('whatsapp', 'manual_web', 'manual_mobile')),
	CONSTRAINT "print_jobs_paper_chk" CHECK (paper_size IN ('a4', 'f4', 'legal', 'letter', 'a5', '4x6', '5x7')),
	CONSTRAINT "print_jobs_color_chk" CHECK (color_mode IN ('color', 'mono')),
	CONSTRAINT "print_jobs_quality_chk" CHECK (quality IN ('draft', 'normal', 'high')),
	CONSTRAINT "print_jobs_orientation_chk" CHECK (orientation IN ('auto', 'portrait', 'landscape')),
	CONSTRAINT "print_jobs_fit_chk" CHECK (fit IN ('contain', 'cover', 'stretch')),
	CONSTRAINT "print_jobs_status_chk" CHECK (status IN ('pending_approval', 'approved', 'queued', 'printing', 'printed', 'rejected', 'failed', 'cancelled')),
	CONSTRAINT "print_jobs_copies_chk" CHECK (copies >= 1 AND copies <= 99),
	CONSTRAINT "print_jobs_discount_nonneg_chk" CHECK (discount_amount >= 0),
	CONSTRAINT "print_jobs_total_nonneg_chk" CHECK (total_price >= 0)
);
--> statement-breakpoint
CREATE TABLE "print_pricing_rules" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"paper_size" text NOT NULL,
	"color_mode" text NOT NULL,
	"price_per_page" bigint NOT NULL,
	"duplex_discount_per_page" bigint DEFAULT 0 NOT NULL,
	"currency" text DEFAULT 'IDR' NOT NULL,
	"is_active" boolean DEFAULT true NOT NULL,
	"updated_by" uuid,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "print_pricing_rules_paper_color_uq" UNIQUE("paper_size","color_mode"),
	CONSTRAINT "print_pricing_rules_paper_chk" CHECK (paper_size IN ('a4', 'f4', 'legal', 'letter', 'a5', '4x6', '5x7')),
	CONSTRAINT "print_pricing_rules_color_chk" CHECK (color_mode IN ('color', 'mono')),
	CONSTRAINT "print_pricing_rules_price_nonneg_chk" CHECK (price_per_page >= 0),
	CONSTRAINT "print_pricing_rules_duplex_nonneg_chk" CHECK (duplex_discount_per_page >= 0)
);
--> statement-breakpoint
CREATE TABLE "print_wa_outbox" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"job_id" uuid,
	"device_id" uuid,
	"wa_chat_id" text NOT NULL,
	"kind" text NOT NULL,
	"message_text" text NOT NULL,
	"status" text DEFAULT 'pending' NOT NULL,
	"attempt_count" integer DEFAULT 0 NOT NULL,
	"last_error" text,
	"sent_at" timestamp with time zone,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "print_wa_outbox_kind_chk" CHECK (kind IN ('received', 'approved', 'printed', 'rejected', 'failed')),
	CONSTRAINT "print_wa_outbox_status_chk" CHECK (status IN ('pending', 'sent', 'failed'))
);
--> statement-breakpoint
CREATE TABLE "purchase_orders" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"po_number" text NOT NULL,
	"supplier_id" uuid NOT NULL,
	"warehouse_id" uuid NOT NULL,
	"status" text DEFAULT 'draft' NOT NULL,
	"total_amount" bigint DEFAULT 0 NOT NULL,
	"note" text,
	"created_by" uuid NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "purchase_orders_po_number_unique" UNIQUE("po_number"),
	CONSTRAINT "purchase_orders_status_chk" CHECK (status IN ('draft', 'ordered', 'received', 'cancelled'))
);
--> statement-breakpoint
CREATE TABLE "role_permissions" (
	"role_id" uuid NOT NULL,
	"permission_id" uuid NOT NULL,
	CONSTRAINT "role_permissions_role_id_permission_id_pk" PRIMARY KEY("role_id","permission_id")
);
--> statement-breakpoint
CREATE TABLE "roles" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"code" text NOT NULL,
	"name" text NOT NULL,
	"description" text DEFAULT '' NOT NULL,
	CONSTRAINT "roles_code_unique" UNIQUE("code")
);
--> statement-breakpoint
CREATE TABLE "stock_movements" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"item_id" uuid NOT NULL,
	"warehouse_id" uuid NOT NULL,
	"movement_type" text NOT NULL,
	"qty_delta" integer NOT NULL,
	"unit_cost" bigint DEFAULT 0 NOT NULL,
	"note" text,
	"created_by" uuid NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "stock_movements_type_chk" CHECK (movement_type IN ('in', 'out', 'adjustment', 'transfer'))
);
--> statement-breakpoint
CREATE TABLE "suppliers" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"name" text NOT NULL,
	"email" text,
	"phone" text,
	"address" text,
	"is_active" boolean DEFAULT true NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "warehouses" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"name" text NOT NULL,
	"address" text,
	"is_default" boolean DEFAULT false NOT NULL,
	CONSTRAINT "warehouses_name_unique" UNIQUE("name")
);
--> statement-breakpoint
ALTER TABLE "ai_feature_configs" ADD CONSTRAINT "ai_feature_configs_updated_by_employees_id_fk" FOREIGN KEY ("updated_by") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "ai_usage_logs" ADD CONSTRAINT "ai_usage_logs_actor_id_employees_id_fk" FOREIGN KEY ("actor_id") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "app_releases" ADD CONSTRAINT "app_releases_created_by_employees_id_fk" FOREIGN KEY ("created_by") REFERENCES "public"."employees"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "attendances" ADD CONSTRAINT "attendances_employee_id_employees_id_fk" FOREIGN KEY ("employee_id") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "attendances" ADD CONSTRAINT "attendances_office_id_office_locations_id_fk" FOREIGN KEY ("office_id") REFERENCES "public"."office_locations"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "attendances" ADD CONSTRAINT "attendances_approved_by_employees_id_fk" FOREIGN KEY ("approved_by") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "audit_logs" ADD CONSTRAINT "audit_logs_actor_id_employees_id_fk" FOREIGN KEY ("actor_id") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "device_tokens" ADD CONSTRAINT "device_tokens_auth_user_id_employees_auth_user_id_fk" FOREIGN KEY ("auth_user_id") REFERENCES "public"."employees"("auth_user_id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "employees" ADD CONSTRAINT "employees_role_id_roles_id_fk" FOREIGN KEY ("role_id") REFERENCES "public"."roles"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "finance_obligations" ADD CONSTRAINT "finance_obligations_created_by_employees_id_fk" FOREIGN KEY ("created_by") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "finance_transactions" ADD CONSTRAINT "finance_transactions_account_id_finance_accounts_id_fk" FOREIGN KEY ("account_id") REFERENCES "public"."finance_accounts"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "finance_transactions" ADD CONSTRAINT "finance_transactions_target_account_id_finance_accounts_id_fk" FOREIGN KEY ("target_account_id") REFERENCES "public"."finance_accounts"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "finance_transactions" ADD CONSTRAINT "finance_transactions_category_id_finance_categories_id_fk" FOREIGN KEY ("category_id") REFERENCES "public"."finance_categories"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "finance_transactions" ADD CONSTRAINT "finance_transactions_created_by_employees_id_fk" FOREIGN KEY ("created_by") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "finance_transactions" ADD CONSTRAINT "finance_transactions_approved_by_employees_id_fk" FOREIGN KEY ("approved_by") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "inventory_stocks" ADD CONSTRAINT "inventory_stocks_item_id_inventory_items_id_fk" FOREIGN KEY ("item_id") REFERENCES "public"."inventory_items"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "inventory_stocks" ADD CONSTRAINT "inventory_stocks_warehouse_id_warehouses_id_fk" FOREIGN KEY ("warehouse_id") REFERENCES "public"."warehouses"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "notifications" ADD CONSTRAINT "notifications_recipient_auth_user_id_employees_auth_user_id_fk" FOREIGN KEY ("recipient_auth_user_id") REFERENCES "public"."employees"("auth_user_id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "notifications" ADD CONSTRAINT "notifications_actor_employee_id_employees_id_fk" FOREIGN KEY ("actor_employee_id") REFERENCES "public"."employees"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "payroll_items" ADD CONSTRAINT "payroll_items_payroll_run_id_payroll_runs_id_fk" FOREIGN KEY ("payroll_run_id") REFERENCES "public"."payroll_runs"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "payroll_items" ADD CONSTRAINT "payroll_items_employee_id_employees_id_fk" FOREIGN KEY ("employee_id") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "payroll_items" ADD CONSTRAINT "payroll_items_finance_transaction_id_finance_transactions_id_fk" FOREIGN KEY ("finance_transaction_id") REFERENCES "public"."finance_transactions"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "payroll_runs" ADD CONSTRAINT "payroll_runs_finance_account_id_finance_accounts_id_fk" FOREIGN KEY ("finance_account_id") REFERENCES "public"."finance_accounts"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "payroll_runs" ADD CONSTRAINT "payroll_runs_approved_by_employees_id_fk" FOREIGN KEY ("approved_by") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "payroll_runs" ADD CONSTRAINT "payroll_runs_created_by_employees_id_fk" FOREIGN KEY ("created_by") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "portfolio_projects" ADD CONSTRAINT "portfolio_projects_created_by_employees_id_fk" FOREIGN KEY ("created_by") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "portfolio_projects" ADD CONSTRAINT "portfolio_projects_updated_by_employees_id_fk" FOREIGN KEY ("updated_by") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "pos_sale_items" ADD CONSTRAINT "pos_sale_items_sale_id_pos_sales_id_fk" FOREIGN KEY ("sale_id") REFERENCES "public"."pos_sales"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "pos_sale_items" ADD CONSTRAINT "pos_sale_items_inventory_item_id_inventory_items_id_fk" FOREIGN KEY ("inventory_item_id") REFERENCES "public"."inventory_items"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "pos_sales" ADD CONSTRAINT "pos_sales_warehouse_id_warehouses_id_fk" FOREIGN KEY ("warehouse_id") REFERENCES "public"."warehouses"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "pos_sales" ADD CONSTRAINT "pos_sales_account_id_finance_accounts_id_fk" FOREIGN KEY ("account_id") REFERENCES "public"."finance_accounts"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "pos_sales" ADD CONSTRAINT "pos_sales_finance_transaction_id_finance_transactions_id_fk" FOREIGN KEY ("finance_transaction_id") REFERENCES "public"."finance_transactions"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "pos_sales" ADD CONSTRAINT "pos_sales_cashier_id_employees_id_fk" FOREIGN KEY ("cashier_id") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "pos_sales" ADD CONSTRAINT "pos_sales_voided_by_employees_id_fk" FOREIGN KEY ("voided_by") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "print_devices" ADD CONSTRAINT "print_devices_created_by_employees_id_fk" FOREIGN KEY ("created_by") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "print_jobs" ADD CONSTRAINT "print_jobs_device_id_print_devices_id_fk" FOREIGN KEY ("device_id") REFERENCES "public"."print_devices"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "print_jobs" ADD CONSTRAINT "print_jobs_finance_account_id_finance_accounts_id_fk" FOREIGN KEY ("finance_account_id") REFERENCES "public"."finance_accounts"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "print_jobs" ADD CONSTRAINT "print_jobs_finance_transaction_id_finance_transactions_id_fk" FOREIGN KEY ("finance_transaction_id") REFERENCES "public"."finance_transactions"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "print_jobs" ADD CONSTRAINT "print_jobs_approved_by_employees_id_fk" FOREIGN KEY ("approved_by") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "print_jobs" ADD CONSTRAINT "print_jobs_created_by_employees_id_fk" FOREIGN KEY ("created_by") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "print_pricing_rules" ADD CONSTRAINT "print_pricing_rules_updated_by_employees_id_fk" FOREIGN KEY ("updated_by") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "print_wa_outbox" ADD CONSTRAINT "print_wa_outbox_job_id_print_jobs_id_fk" FOREIGN KEY ("job_id") REFERENCES "public"."print_jobs"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "print_wa_outbox" ADD CONSTRAINT "print_wa_outbox_device_id_print_devices_id_fk" FOREIGN KEY ("device_id") REFERENCES "public"."print_devices"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "purchase_orders" ADD CONSTRAINT "purchase_orders_supplier_id_suppliers_id_fk" FOREIGN KEY ("supplier_id") REFERENCES "public"."suppliers"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "purchase_orders" ADD CONSTRAINT "purchase_orders_warehouse_id_warehouses_id_fk" FOREIGN KEY ("warehouse_id") REFERENCES "public"."warehouses"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "purchase_orders" ADD CONSTRAINT "purchase_orders_created_by_employees_id_fk" FOREIGN KEY ("created_by") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "role_permissions" ADD CONSTRAINT "role_permissions_role_id_roles_id_fk" FOREIGN KEY ("role_id") REFERENCES "public"."roles"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "role_permissions" ADD CONSTRAINT "role_permissions_permission_id_permissions_id_fk" FOREIGN KEY ("permission_id") REFERENCES "public"."permissions"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "stock_movements" ADD CONSTRAINT "stock_movements_item_id_inventory_items_id_fk" FOREIGN KEY ("item_id") REFERENCES "public"."inventory_items"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "stock_movements" ADD CONSTRAINT "stock_movements_warehouse_id_warehouses_id_fk" FOREIGN KEY ("warehouse_id") REFERENCES "public"."warehouses"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "stock_movements" ADD CONSTRAINT "stock_movements_created_by_employees_id_fk" FOREIGN KEY ("created_by") REFERENCES "public"."employees"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "ai_usage_logs_created_idx" ON "ai_usage_logs" USING btree ("created_at" DESC NULLS LAST);--> statement-breakpoint
CREATE INDEX "ai_usage_logs_feature_created_idx" ON "ai_usage_logs" USING btree ("feature_key","created_at" DESC NULLS LAST);--> statement-breakpoint
CREATE INDEX "app_releases_platform_published_idx" ON "app_releases" USING btree ("platform","build_number" DESC NULLS LAST);--> statement-breakpoint
CREATE INDEX "attendances_employee_date_idx" ON "attendances" USING btree ("employee_id","attendance_date" DESC NULLS LAST);--> statement-breakpoint
CREATE INDEX "audit_logs_module_created_idx" ON "audit_logs" USING btree ("module","created_at" DESC NULLS LAST);--> statement-breakpoint
CREATE INDEX "device_tokens_auth_user_idx" ON "device_tokens" USING btree ("auth_user_id");--> statement-breakpoint
CREATE INDEX "erp_events_channel_id_idx" ON "erp_events" USING btree ("channel","id" DESC NULLS LAST);--> statement-breakpoint
CREATE INDEX "finance_tx_account_transacted_idx" ON "finance_transactions" USING btree ("account_id","transacted_at" DESC NULLS LAST);--> statement-breakpoint
CREATE INDEX "notifications_recipient_created_idx" ON "notifications" USING btree ("recipient_auth_user_id","created_at" DESC NULLS LAST);--> statement-breakpoint
CREATE INDEX "notifications_recipient_unread_idx" ON "notifications" USING btree ("recipient_auth_user_id") WHERE read_at IS NULL;--> statement-breakpoint
CREATE INDEX "portfolio_projects_pub_order_idx" ON "portfolio_projects" USING btree ("is_published","is_featured","sort_order","created_at" DESC NULLS LAST);--> statement-breakpoint
CREATE INDEX "portfolio_projects_category_idx" ON "portfolio_projects" USING btree ("category");--> statement-breakpoint
CREATE INDEX "pos_sale_items_sale_idx" ON "pos_sale_items" USING btree ("sale_id");--> statement-breakpoint
CREATE INDEX "pos_sales_created_idx" ON "pos_sales" USING btree ("created_at" DESC NULLS LAST);--> statement-breakpoint
CREATE INDEX "pos_sales_cashier_idx" ON "pos_sales" USING btree ("cashier_id");--> statement-breakpoint
CREATE INDEX "print_jobs_status_created_idx" ON "print_jobs" USING btree ("status","created_at" DESC NULLS LAST);--> statement-breakpoint
CREATE UNIQUE INDEX "print_jobs_wa_message_uq" ON "print_jobs" USING btree ("wa_message_id") WHERE wa_message_id IS NOT NULL;--> statement-breakpoint
CREATE INDEX "print_wa_outbox_device_status_idx" ON "print_wa_outbox" USING btree ("device_id","status","created_at");--> statement-breakpoint
CREATE UNIQUE INDEX "print_wa_outbox_job_kind_uq" ON "print_wa_outbox" USING btree ("job_id","kind") WHERE job_id IS NOT NULL;--> statement-breakpoint
CREATE INDEX "stock_movements_item_created_idx" ON "stock_movements" USING btree ("item_id","created_at" DESC NULLS LAST);--> statement-breakpoint
CREATE TABLE "blog_posts" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"slug" text NOT NULL,
	"locale" text DEFAULT 'id' NOT NULL,
	"title" text NOT NULL,
	"description" text DEFAULT '' NOT NULL,
	"body_html" text DEFAULT '' NOT NULL,
	"publish_date" timestamp with time zone DEFAULT now() NOT NULL,
	"update_date" timestamp with time zone,
	"category" text DEFAULT 'Web Development' NOT NULL,
	"tags" jsonb DEFAULT '[]'::jsonb NOT NULL,
	"author" text DEFAULT 'Ekalliptus Digital' NOT NULL,
	"image_key" text,
	"image" text,
	"image_alt" text,
	"featured" boolean DEFAULT false NOT NULL,
	"seo_meta_title" text,
	"seo_meta_description" text,
	"seo_noindex" boolean DEFAULT false NOT NULL,
	"status" text DEFAULT 'draft' NOT NULL,
	"created_by" uuid,
	"updated_by" uuid,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "blog_posts_slug_unique" UNIQUE("slug"),
	CONSTRAINT "blog_posts_status_chk" CHECK ("status" IN ('draft', 'published')),
	CONSTRAINT "blog_posts_locale_chk" CHECK ("locale" IN ('id', 'en'))
);--> statement-breakpoint
CREATE INDEX "blog_posts_pub_locale_idx" ON "blog_posts" USING btree ("status","locale","seo_noindex","publish_date" DESC NULLS LAST);--> statement-breakpoint
CREATE INDEX "blog_posts_category_idx" ON "blog_posts" USING btree ("category");--> statement-breakpoint
CREATE INDEX "blog_posts_tags_gin_idx" ON "blog_posts" USING gin ("tags");