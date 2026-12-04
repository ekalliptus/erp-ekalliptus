use laravel::Application;
use laravel::foundation::ApplicationBuilder;

use crate::routes;

pub fn configure() -> ApplicationBuilder {
    use laravel::prelude::*;
    Application::configure()
        .with_routing(|routing, _| {
            routing.api(routes::api::routes);
        })
        .with_middleware(|middleware, _| {
            // Trust local loopback and Docker bridge proxies (Caddy) so CF-Connecting-IP/X-Forwarded-* survive cleanly.
            middleware.trust_proxies(["127.0.0.1/8", "172.16.0.0/12", "10.0.0.0/8", "::1"]);
            middleware.trust_hosts(["erp-api.ekalliptus.com", "127.0.0.1", "localhost"]);
        })
        .with_errors(|errors, _| {
            errors.render(|error: &crate::http::agent_auth::AgentDenied, _, status| {
                Some((status, Json(serde_json::json!({"error": error.to_string()}))).into_response())
            });
        })
}

pub fn create() -> Application {
    configure().create()
}
