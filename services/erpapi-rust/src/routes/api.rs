use laravel::auth::Authenticate;
use laravel::http::middleware::Timeout;
use laravel::prelude::*;
use laravel::time::ToSpan;

use crate::http::agent_auth::AgentTokens;
use crate::http::guards::{SupabaseSessions, SupabaseSseSessions};
use crate::http::handlers::{
    agent_jobs, agent_queue, agent_storage, agent_sync, ai_admin, ai_public, app_releases, auth_onboarding, blog_admin,
    blog_ai, blog_public, finance_accounts, finance_obligations, finance_pos, finance_pos_catalog,
    finance_transactions, health, inventory_catalog, inventory_operations, me, notifications, portfolio_admin,
    portfolio_public, print_device_tokens, print_device_whatsapp, print_device_wifi, print_devices,
    print_job_approvals, print_job_files, print_job_finances, print_job_options, print_job_rejections,
    print_job_reprints, print_jobs, print_maintenance, print_pricing, profile, qris_payments, rbac_employees,
    rbac_employees_delete, rbac_employees_update, rbac_lists, rbac_roles, rbac_system_reset, realtime, service_pricing,
    site_public, website_orders, work_orders,
};
use crate::http::permissions::require_permission;

pub fn routes(route: &mut Router) {
    route.get("/health", health::show);
    route.prefix("/public/ai").group(|route| {
        route.get("/consult-config", ai_public::consult_config);
        route
            .post("/consult", ai_public::consult)
            .middleware(Timeout::after(90.seconds()));
    });
    route.prefix("/public/site").group(|route| {
        route.get("/consult", site_public::consult_status);
        route
            .post("/consult", site_public::consult_chat)
            .middleware(Timeout::after(90.seconds()));
        route
            .post("/order", site_public::create_order)
            .middleware(notifications::dispatch_after_mutation);
        route.post("/consult/admin", site_public::consult_admin_handoff);
        route.post("/consult/send", site_public::consult_send);
        route.post("/consult/replies", site_public::consult_replies);
    });
    // The merchant's phone reports money it saw arrive; signed, not logged in.
    route.post("/public/qris/webhook", qris_payments::webhook);
    // Registered with /media before /{slug} so media requests never collide with project slugs.
    route.prefix("/public/portfolio").group(|route| {
        route.get("/", portfolio_public::index);
        route.get("/media/{projectId}/{slot}", portfolio_public::media);
        route.get("/{slug}", portfolio_public::show);
    });
    // Registered with /media before /{slug} so media requests never collide with article slugs.
    route.prefix("/public/blog").group(|route| {
        route.get("/", blog_public::index);
        route.get("/media/{postId}", blog_public::media);
        route.get("/{slug}", blog_public::show);
    });
    route.prefix("/app").group(|route| {
        route.get("/version", app_releases::version);
        route.get("/changelog", app_releases::changelog);
        route.get("/download/android", app_releases::download_android);
    });
    // Registered outside Bearer-only SupabaseSessions so browser EventSource `?token=` query auth works.
    route
        .get("/realtime/events", realtime::events)
        .middleware(Authenticate::via::<SupabaseSseSessions>());
    route.prefix("/auth").group(|route| {
        route.post("/username-lookup", auth_onboarding::username_lookup);
        route.post("/claim-preview", auth_onboarding::claim_preview);
        route.post("/activate-account", auth_onboarding::activate_account);
        route.post("/claim", auth_onboarding::claim);
    });
    route
        .middleware((
            Authenticate::via::<SupabaseSessions>(),
            notifications::dispatch_after_mutation,
        ))
        .group(|route| {
            route.prefix("/attendance").group(|route| {
                use crate::http::handlers::{attendance_offices as offices, attendance_records as records};
                route
                    .get("/offices", offices::index)
                    .middleware(require_permission("attendance:view"));
                route
                    .post("/offices", offices::store)
                    .middleware(require_permission("attendance:create"));
                route
                    .patch("/offices/{id}", offices::update)
                    .middleware(require_permission("attendance:update"));
                route
                    .get("/records", records::index)
                    .middleware(require_permission("attendance:view"));
                route
                    .post("/leave", records::leave)
                    .middleware(require_permission("attendance:create"));
                route
                    .post("/{id}/approve", records::approve)
                    .middleware(require_permission("attendance:approve"));
                use crate::http::handlers::{attendance_clock as clock, attendance_face as face};
                route
                    .post("/clock-in", clock::clock_in)
                    .middleware(require_permission("attendance:create"));
                route
                    .post("/clock-out", clock::clock_out)
                    .middleware(require_permission("attendance:create"));
                route
                    .get("/face-status", face::status)
                    .middleware(require_permission("attendance:view"));
                route
                    .get("/face-reference-image", face::reference_image)
                    .middleware(require_permission("attendance:view"));
                route
                    .post("/face-enroll", face::enroll)
                    .middleware(require_permission("attendance:create"));
                // Node leaves clearing your own face behind the sign-in only, with no permission check.
                route.delete("/face-enroll", face::unenroll);
                route
                    .post("/face-verify", face::verify)
                    .middleware(require_permission("attendance:view"));
            });
            route.get("/me", me::show);
            route.get("/website-orders", website_orders::index);
            route.post("/me/username", auth_onboarding::set_username);
            route.get("/me/profile-summary", profile::show);
            route.patch("/me/profile", profile::update);
            route
                .get("/print/devices", print_devices::index)
                .middleware(require_permission("printer:view"));
            route
                .post("/print/devices", print_devices::store)
                .middleware(require_permission("printer:create"));
            route
                .post("/print/devices/{id}/rotate-token", print_device_tokens::store)
                .middleware(require_permission("printer:update"));
            route
                .patch("/print/devices/{id}", print_devices::update)
                .middleware(require_permission("printer:update"));
            route
                .delete("/print/devices/{id}", print_devices::destroy)
                .middleware(require_permission("printer:delete"));
            route
                .post("/print/devices/{id}/whatsapp", print_device_whatsapp::store)
                .middleware(require_permission("printer:update"));
            route
                .post("/print/devices/{id}/wifi", print_device_wifi::store)
                .middleware(require_permission("printer:update"));
            route
                .get("/print/devices/{id}/maintenance", print_maintenance::show)
                .middleware(require_permission("printer:view"));
            route
                .post("/print/devices/{id}/maintenance", print_maintenance::store)
                .middleware(require_permission("printer:maintain"));
            route
                .get("/print/pricing", print_pricing::index)
                .middleware(require_permission("printer:view"));
            route
                .put("/print/pricing", print_pricing::update)
                .middleware(require_permission("printer:update"));
            route
                .get("/print/jobs", print_jobs::index)
                .middleware(require_permission("printer:view"));
            route
                .post("/print/jobs/manual", print_jobs::store)
                .middleware(require_permission("printer:create"));
            route
                .get("/print/jobs/{id}", print_jobs::show)
                .middleware(require_permission("printer:view"));
            route
                .patch("/print/jobs/{id}/options", print_job_options::update)
                .middleware(require_permission("printer:update"));
            route
                .post("/print/jobs/{id}/approve", print_job_approvals::store)
                .middleware(require_permission("printer:approve"));
            route
                .post("/print/jobs/{id}/reject", print_job_rejections::store)
                .middleware(require_permission("printer:approve"));
            route
                .post("/print/jobs/{id}/reprint", print_job_reprints::store)
                .middleware(require_permission("printer:approve"));
            route.post("/print/jobs/{id}/post-finance", print_job_finances::store);
            route
                .delete("/print/jobs/{id}/file", print_job_files::destroy)
                .middleware(require_permission("printer:delete"));
            route
                .get("/rbac/roles", rbac_lists::roles)
                .middleware(require_permission("rbac:view"));
            route
                .get("/rbac/permissions", rbac_lists::permissions)
                .middleware(require_permission("rbac:view"));
            route
                .get("/rbac/employees", rbac_lists::employees)
                .middleware(require_permission("rbac:view"));
            route
                .post("/rbac/employees", rbac_employees::store)
                .middleware(require_permission("rbac:create"));
            route
                .post("/rbac/employees/{id}/claim-code", rbac_employees::store_claim_code)
                .middleware(require_permission("rbac:update"));
            route
                .patch("/rbac/employees/{id}", rbac_employees_update::update)
                .middleware(require_permission("rbac:update"));
            route
                .post("/rbac/employees/{id}/unlink-auth", rbac_employees_update::unlink_auth)
                .middleware(require_permission("rbac:update"));
            route
                .delete("/rbac/employees/{id}/face", rbac_employees_update::destroy_face)
                .middleware(require_permission("rbac:update"));
            route
                .put("/rbac/roles/{id}/permissions", rbac_roles::replace)
                .middleware(require_permission("rbac:update"));
            route
                .delete("/rbac/employees/{id}", rbac_employees_delete::destroy)
                .middleware(require_permission("rbac:delete"));
            route
                .get("/rbac/audit-logs", rbac_employees_delete::audit_logs)
                .middleware(require_permission("audit:view"));
            route
                .get("/rbac/system/reset-preview", rbac_system_reset::reset_preview)
                .middleware(require_permission("rbac:delete"));
            route
                .post("/rbac/system/reset-data", rbac_system_reset::reset_data)
                .middleware(require_permission("rbac:delete"));
            route
                .get("/finance/accounts", finance_accounts::accounts_index)
                .middleware(require_permission("finance:view"));
            route
                .post("/finance/accounts", finance_accounts::accounts_store)
                .middleware(require_permission("finance:create"));
            route
                .get("/finance/categories", finance_accounts::categories_index)
                .middleware(require_permission("finance:view"));
            route
                .post("/finance/categories", finance_accounts::categories_store)
                .middleware(require_permission("finance:create"));
            route
                .get("/finance/transactions", finance_transactions::index)
                .middleware(require_permission("finance:view"));
            route
                .post("/finance/transactions", finance_transactions::store)
                .middleware(require_permission("finance:create"));
            route
                .post("/finance/transactions/{id}/approve", finance_transactions::approve)
                .middleware(require_permission("finance:approve"));
            route
                .post("/finance/transactions/{id}/void", finance_transactions::void)
                .middleware(require_permission("finance:approve"));
            route
                .get(
                    "/finance/transactions/{id}/invoice-pdf",
                    finance_transactions::invoice_pdf,
                )
                .middleware(require_permission("finance:export"));
            route
                .get("/finance/summary", finance_accounts::summary)
                .middleware(require_permission("finance:view"));
            route
                .get("/finance/obligations", finance_obligations::index)
                .middleware(require_permission("finance:view"));
            route
                .post("/finance/obligations", finance_obligations::store)
                .middleware(require_permission("finance:create"));
            route
                .post("/finance/obligations/{id}/pay", finance_obligations::pay)
                .middleware(require_permission("finance:approve"));
            route
                .get("/finance/pos/catalog", finance_pos::catalog)
                .middleware(require_permission("finance:view"));
            route
                .post("/finance/pos/catalog/items", finance_pos_catalog::store)
                .middleware(require_permission("finance:view"));
            route
                .patch("/finance/pos/catalog/items/{id}", finance_pos_catalog::update)
                .middleware(require_permission("finance:view"));
            route
                .delete("/finance/pos/catalog/items/{id}", finance_pos_catalog::destroy)
                .middleware(require_permission("finance:view"));
            route
                .get("/finance/pos/sales", finance_pos::sales_index)
                .middleware(require_permission("finance:view"));
            route
                .post("/finance/pos/sales", finance_pos::sales_store)
                .middleware(require_permission("finance:create"));
            route
                .get("/finance/pos/qris", finance_pos::qris)
                .middleware(require_permission("finance:create"));
            route
                .post("/finance/pos/qris-payments", qris_payments::store)
                .middleware(require_permission("finance:create"));
            route
                .get("/finance/pos/qris-payments/{id}", qris_payments::show)
                .middleware(require_permission("finance:create"));
            route
                .post("/finance/pos/qris-payments/{id}/cancel", qris_payments::cancel)
                .middleware(require_permission("finance:create"));
            route
                .get("/finance/pos/sales/{id}/receipt-pdf", finance_pos::receipt_pdf)
                .middleware(require_permission("finance:view"));
            route
                .post("/finance/pos/sales/{id}/void", finance_pos::void)
                .middleware(require_permission("finance:approve"));
            route
                .get("/finance/pos/work-orders", work_orders::index)
                .middleware(require_permission("finance:view"));
            route
                .post("/finance/pos/work-orders", work_orders::store)
                .middleware(require_permission("finance:create"));
            route
                .get("/finance/pos/work-orders/{id}", work_orders::show)
                .middleware(require_permission("finance:view"));
            route
                .post("/finance/pos/work-orders/{id}/invoice", work_orders::invoice)
                .middleware(require_permission("finance:create"));
            route
                .post("/finance/pos/work-orders/{id}/status", work_orders::status)
                .middleware(require_permission("finance:create"));
            route
                .get("/finance/pos/modifier-groups", service_pricing::index)
                .middleware(require_permission("finance:view"));
            route
                .patch("/finance/pos/modifier-options/{id}", service_pricing::update)
                .middleware(require_permission("finance:view"));
            route
                .get("/inventory/warehouses", inventory_catalog::warehouses_index)
                .middleware(require_permission("inventory:view"));
            route
                .post("/inventory/warehouses", inventory_catalog::warehouses_store)
                .middleware(require_permission("inventory:create"));
            route
                .get("/inventory/items", inventory_catalog::items_index)
                .middleware(require_permission("inventory:view"));
            route
                .post("/inventory/items", inventory_catalog::items_store)
                .middleware(require_permission("inventory:create"));
            route
                .patch("/inventory/items/{id}", inventory_catalog::items_update)
                .middleware(require_permission("inventory:update"));
            route
                .get("/inventory/stocks", inventory_catalog::stocks_index)
                .middleware(require_permission("inventory:view"));
            route
                .get("/inventory/movements", inventory_operations::movements_index)
                .middleware(require_permission("inventory:view"));
            route
                .post("/inventory/movements", inventory_operations::movements_store)
                .middleware(require_permission("inventory:create"));
            route
                .get("/inventory/suppliers", inventory_operations::suppliers_index)
                .middleware(require_permission("inventory:view"));
            route
                .post("/inventory/suppliers", inventory_operations::suppliers_store)
                .middleware(require_permission("inventory:create"));
            route
                .get(
                    "/inventory/purchase-orders",
                    inventory_operations::purchase_orders_index,
                )
                .middleware(require_permission("inventory:view"));
            route
                .post(
                    "/inventory/purchase-orders",
                    inventory_operations::purchase_orders_store,
                )
                .middleware(require_permission("inventory:create"));
            route
                .post(
                    "/inventory/purchase-orders/{id}/receive",
                    inventory_operations::purchase_orders_receive,
                )
                .middleware(require_permission("inventory:approve"));
            route.prefix("/payroll").group(|route| {
                use crate::http::handlers::{payroll_items, payroll_runs};
                route
                    .get("/runs", payroll_runs::index)
                    .middleware(require_permission("payroll:view"));
                route
                    .get("/runs/{id}", payroll_runs::show)
                    .middleware(require_permission("payroll:view"));
                route
                    .post("/runs", payroll_runs::store)
                    .middleware(require_permission("payroll:create"));
                route
                    .patch("/runs/{id}/items/{itemId}", payroll_items::update)
                    .middleware(require_permission("payroll:update"));
                route
                    .post("/runs/{id}/approve", payroll_runs::approve)
                    .middleware(require_permission("payroll:approve"));
                route
                    .post("/runs/{id}/pay", payroll_runs::pay)
                    .middleware(require_permission("payroll:approve"));
                route
                    .get("/items/{itemId}/slip-url", payroll_items::slip_url)
                    .middleware(require_permission("payroll:view"));
            });
            route.prefix("/portfolio").group(|route| {
                route
                    .get("/", portfolio_admin::index)
                    .middleware(require_permission("portfolio:view"));
                route
                    .post("/", portfolio_admin::store)
                    .middleware(require_permission("portfolio:create"));
                // Permission check allows either portfolio:create or portfolio:update inside handler.
                route
                    .post("/capture-demo", portfolio_admin::capture_demo)
                    .middleware(Timeout::after(90.seconds()));
                route
                    .patch("/{id}", portfolio_admin::update)
                    .middleware(require_permission("portfolio:update"));
                route
                    .delete("/{id}", portfolio_admin::destroy)
                    .middleware(require_permission("portfolio:delete"));
            });
            route.prefix("/blog").group(|route| {
                route
                    .get("/", blog_admin::index)
                    .middleware(require_permission("blog:view"));
                route
                    .get("/{id}", blog_admin::show)
                    .middleware(require_permission("blog:view"));
                route
                    .post("/", blog_admin::store)
                    .middleware(require_permission("blog:create"));
                route
                    .patch("/{id}", blog_admin::update)
                    .middleware(require_permission("blog:update"));
                route
                    .delete("/{id}", blog_admin::destroy)
                    .middleware(require_permission("blog:delete"));
            });
            route.prefix("/storage").group(|route| {
                use crate::http::handlers::storage;
                route.post("/presign-upload", storage::presign_upload);
                route.post("/presign-download", storage::presign_download);
            });
            route.prefix("/notifications").group(|route| {
                route.get("/", notifications::index);
                route.get("/unread-count", notifications::unread_count);
                route.post("/read-all", notifications::read_all);
                route.post("/{id}/read", notifications::mark_read);
                route.post("/tokens", notifications::register_token);
                route.post("/tokens/unregister", notifications::unregister_token);
            });
            route.prefix("/ai").group(|route| {
                route
                    .get("/config", ai_admin::config_index)
                    .middleware(require_permission("ai:view"));
                route
                    .put("/config", ai_admin::config_update)
                    .middleware(require_permission("ai:update"));
                route
                    .post("/test", ai_admin::test_connection)
                    .middleware((require_permission("ai:update"), Timeout::after(90.seconds())));
                route
                    .get("/logs", ai_admin::logs)
                    .middleware(require_permission("ai:view"));
                route.get("/models", blog_ai::models);
                // Permission check allows any of portfolio:create, portfolio:update, or ai:update inside handler.
                route
                    .post("/portfolio-autofill", ai_admin::portfolio_autofill)
                    .middleware(Timeout::after(90.seconds()));
                // Permission check allows any of blog:create, blog:update, or ai:update inside handler.
                route
                    .post("/blog-autofill", blog_ai::autofill)
                    .middleware(Timeout::after(90.seconds()));
                route
                    .post("/blog-cover", blog_ai::cover)
                    .middleware(Timeout::after(90.seconds()));
            });
            route.prefix("/app").group(|route| {
                route
                    .post("/releases", app_releases::store)
                    .middleware(require_permission("rbac:update"));
                route
                    .post("/releases/{id}/notify", app_releases::notify)
                    .middleware(require_permission("rbac:update"));
                route
                    .delete("/releases/{id}", app_releases::destroy)
                    .middleware(require_permission("rbac:delete"));
            });
            route.post("/realtime/seal", realtime::seal);
        });
    route
        .prefix("/print-agent")
        .middleware((
            Authenticate::via::<AgentTokens>(),
            notifications::dispatch_after_mutation,
        ))
        .group(|route| {
            route.post("/heartbeat", agent_sync::heartbeat);
            route.post("/sync", agent_sync::sync);
            route.post("/command/ack", agent_sync::command_ack);
            route.post("/jobs/presign-upload", agent_storage::presign_upload);
            route.post("/jobs/ingest", agent_jobs::ingest);
            route.get("/pricing", print_pricing::index);
            route.post("/jobs/claim-next", agent_queue::claim_next);
            route.post("/jobs/{id}/result", agent_jobs::result);
            route.post("/maintenance/{id}/result", print_maintenance::result);
            route.get("/wa-outbox/pending", agent_queue::pending_outbox);
            route.post("/wa-outbox/{id}/ack", agent_queue::ack);
        });
}
