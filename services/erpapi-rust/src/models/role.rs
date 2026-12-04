use laravel::db;
use laravel::str::Uuid;

/// A row of `roles`, such as the owner or a staff member.
#[derive(Clone, Debug, db::FromRow)]
pub struct Role {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub description: String,
}
