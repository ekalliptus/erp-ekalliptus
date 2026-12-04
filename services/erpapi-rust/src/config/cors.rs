use laravel::config::cors::{Allowed, Cors};
use laravel::config::{self, Env};
use laravel::time::ToSpan;

#[config::section]
fn cors(env: &Env) -> Cors {
    let origins = env.get::<String>("WEB_ALLOWED_ORIGINS").unwrap_or_else(|| {
        "https://my.ekalliptus.com,https://myekalliptus.pages.dev,https://ekalliptus.com,https://www.ekalliptus.com,http://localhost:5173,http://localhost:3000"
            .into()
    });
    Cors {
        origins: Allowed::only(
            origins
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.contains('*')),
        ),
        methods: Allowed::only(["GET", "POST", "PATCH", "PUT", "DELETE", "OPTIONS"]),
        headers: Allowed::only(["content-type", "authorization", "x-platform"]),
        max_age: Some(86400.seconds().into()),
        credentials: true,
        ..Cors::default()
    }
}
