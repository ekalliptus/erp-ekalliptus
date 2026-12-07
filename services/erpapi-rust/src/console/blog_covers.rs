use laravel::console::{Console, command};

use crate::http::handlers::blog_ai::batch_generate_missing_covers;

/// Generate AI blog covers for articles that do not yet have a stored `image_key`.
#[command("blog:generate-covers")]
async fn generate_covers(console: &mut Console, #[arg(long)] force: bool) -> laravel::Result<()> {
    console.line("Generating AI blog covers...");
    let summary = batch_generate_missing_covers(force).await?;
    console.line(summary);
    Ok(())
}
