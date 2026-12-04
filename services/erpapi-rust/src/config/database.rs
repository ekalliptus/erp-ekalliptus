use laravel::config::database::{ConnectionConfig, Database};
use laravel::config::{self, Env};
use laravel::time::ToSpan;

#[config::section]
fn database(env: &Env) -> Database {
    let mut pool = ConnectionConfig::new("postgres://postgres@127.0.0.1/laravel").max_connections(5);
    pool.acquire_timeout = 10.seconds().into();
    pool.idle_timeout = Some(30.seconds().into());
    let mut database = Database::from_env(env);
    database.add_connection("postgres", pool).apply_env(env);
    database
}
