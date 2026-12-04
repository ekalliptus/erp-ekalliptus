use laravel::http::{Next, middleware};
use laravel::prelude::*;
use serde_json::json;

use super::guards::AuthenticatedEmployee;

#[middleware]
pub async fn require_permission(
    Authenticated(user): Authenticated<AuthenticatedEmployee>,
    request: Request,
    next: Next,
    required: &'static str,
) -> Response {
    if !user.permissions.contains(required) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({
                "error": "Forbidden: insufficient permissions.", "required": required, "role": user.role.code,
            })),
        )
            .into_response();
    }
    next.run(request).await
}
