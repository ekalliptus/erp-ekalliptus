use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use laravel::container::singleton;
use laravel::db::sqlx::Postgres;
use laravel::db::sqlx::postgres::{PgConnectOptions, PgListener, PgPool, PgPoolOptions};
use laravel::db::{self, AnyTransaction};
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{Notify, broadcast, watch};

pub const REALTIME_NOTIFY_CHANNEL: &str = "erp_events";
const MAX_PG_NOTIFY_BYTES: usize = 7200;

/// Event envelope pushed through `erp_events`, `pg_notify`, and `/api/realtime/events`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RealtimeErpEvent {
    pub id: String,
    pub channel: String,
    pub event_type: String,
    pub payload: Value,
    pub created_at: String,
}

#[derive(db::FromRow)]
struct InsertedEventRow {
    id: i64,
    created_at: Timestamp,
}

/// Inserts an `erp_events` row inside an open transaction and fires best-effort `pg_notify('erp_events', ...)`.
pub async fn emit_erp_event_in_tx(
    tx: &mut AnyTransaction<'_>,
    channel: &str,
    event_type: &str,
    payload: &Value,
) -> laravel::Result<RealtimeErpEvent> {
    let row = db::query!(
        tx,
        "INSERT INTO erp_events (channel, event_type, payload)
         VALUES ({channel}, {event_type}, {payload})
         RETURNING id, created_at"
    )
    .insert_returning_as::<InsertedEventRow>()
    .await?
    .expect("inserted erp_events row must return id and created_at");

    let event = RealtimeErpEvent {
        id: row.id.to_string(),
        channel: channel.to_owned(),
        event_type: event_type.to_owned(),
        payload: payload.clone(),
        created_at: format!("{:.3}", row.created_at),
    };
    let notify_payload = serialize_notify_payload(&event);
    if let Err(error) = db::query!(tx, "SELECT pg_notify('erp_events', {notify_payload})")
        .statement()
        .await
    {
        tracing::warn!(%error, "[realtime notify] gagal mengirim pg_notify dalam transaksi");
    }

    Ok(event)
}

/// Inserts an `erp_events` row on the default connection and fires best-effort `pg_notify('erp_events', ...)`.
pub async fn emit_erp_event(channel: &str, event_type: &str, payload: &Value) -> laravel::Result<RealtimeErpEvent> {
    let row = db::query!(
        "INSERT INTO erp_events (channel, event_type, payload)
         VALUES ({channel}, {event_type}, {payload})
         RETURNING id, created_at"
    )
    .insert_returning_as::<InsertedEventRow>()
    .await?
    .expect("inserted erp_events row must return id and created_at");

    let event = RealtimeErpEvent {
        id: row.id.to_string(),
        channel: channel.to_owned(),
        event_type: event_type.to_owned(),
        payload: payload.clone(),
        created_at: format!("{:.3}", row.created_at),
    };
    let notify_payload = serialize_notify_payload(&event);
    if let Err(error) = db::query!("SELECT pg_notify('erp_events', {notify_payload})")
        .statement()
        .await
    {
        tracing::warn!(%error, "[realtime notify] gagal mengirim pg_notify");
    }

    Ok(event)
}

/// Serializes an event for PostgreSQL `NOTIFY`, slimming oversized payloads to preserve `employee_id`.
pub fn serialize_notify_payload(event: &RealtimeErpEvent) -> String {
    let full = serde_json::to_string(event).unwrap_or_default();
    if full.len() <= MAX_PG_NOTIFY_BYTES {
        return full;
    }

    let slim_payload = match event.payload.get("employee_id").and_then(Value::as_str) {
        Some(employee_id) => json!({ "employee_id": employee_id }),
        None => json!({}),
    };
    let slim = RealtimeErpEvent {
        id: event.id.clone(),
        channel: event.channel.clone(),
        event_type: event.event_type.clone(),
        payload: slim_payload,
        created_at: event.created_at.clone(),
    };
    serde_json::to_string(&slim).unwrap_or_default()
}

struct HubInner {
    tx: broadcast::Sender<RealtimeErpEvent>,
    shutdown_tx: watch::Sender<bool>,
    subscriber_count: AtomicUsize,
    subscriber_notify: Notify,
    listener_started: AtomicBool,
    listener_listening: AtomicBool,
    listener_ready: Notify,
    listener_pool: Mutex<Option<PgPool>>,
}

impl HubInner {
    fn request_shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
        self.listener_ready.notify_waiters();
        let pool = self
            .listener_pool
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(pool) = pool {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    pool.close().await;
                });
            } else {
                drop(pool.close());
            }
        }
    }
}

impl Drop for HubInner {
    fn drop(&mut self) {
        self.request_shutdown();
    }
}

/// Per-application fanout hub backed by one PostgreSQL `LISTEN erp_events` connection.
#[derive(Clone)]
pub struct RealtimeHub {
    inner: Arc<HubInner>,
}

impl Default for RealtimeHub {
    fn default() -> Self {
        Self::new()
    }
}

impl RealtimeHub {
    /// Creates an isolated realtime fanout hub with shutdown coordination.
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(256);
        let (shutdown_tx, _) = watch::channel(false);
        Self {
            inner: Arc::new(HubInner {
                tx,
                shutdown_tx,
                subscriber_count: AtomicUsize::new(0),
                subscriber_notify: Notify::new(),
                listener_started: AtomicBool::new(false),
                listener_listening: AtomicBool::new(false),
                listener_ready: Notify::new(),
                listener_pool: Mutex::new(None),
            }),
        }
    }

    /// Registers a subscriber stream that receives live `RealtimeErpEvent` broadcasts until hub close.
    pub fn subscribe(&self) -> RealtimeSubscription {
        self.inner.subscriber_count.fetch_add(1, Ordering::AcqRel);
        self.inner.subscriber_notify.notify_waiters();
        RealtimeSubscription {
            inner: Arc::clone(&self.inner),
            rx: self.inner.tx.subscribe(),
            shutdown: self.inner.shutdown_tx.subscribe(),
        }
    }

    /// Starts the background PostgreSQL `LISTEN erp_events` task once using current database options.
    pub async fn ensure_listening(&self) {
        if *self.inner.shutdown_tx.borrow() {
            return;
        }
        if self
            .inner
            .listener_started
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }

        let Ok(connection) = db::default_connection_for::<Postgres>() else {
            self.inner.listener_started.store(false, Ordering::Release);
            return;
        };
        let Ok(main_pool) = connection.native_pool().await else {
            self.inner.listener_started.store(false, Ordering::Release);
            return;
        };
        let options = (*main_pool.connect_options()).clone();

        let inner = Arc::clone(&self.inner);
        tokio::spawn(run_pg_listener(inner, options));
    }

    /// Broadcasts an event directly into local SSE subscribers without database round-trip.
    pub fn publish_local(&self, event: RealtimeErpEvent) {
        let _ = self.inner.tx.send(event);
    }

    /// Waits until at least `min` SSE subscribers are attached (registered before condition check).
    pub async fn wait_for_subscribers(&self, min: usize) {
        loop {
            let notified = self.inner.subscriber_notify.notified();
            if self.inner.subscriber_count.load(Ordering::Acquire) >= min || *self.inner.shutdown_tx.borrow() {
                return;
            }
            notified.await;
        }
    }

    /// Waits until the PostgreSQL `LISTEN erp_events` connection is active or shutdown is requested.
    pub async fn wait_until_listening(&self) {
        loop {
            let notified = self.inner.listener_ready.notified();
            if self.inner.listener_listening.load(Ordering::Acquire) || *self.inner.shutdown_tx.borrow() {
                return;
            }
            notified.await;
        }
    }

    /// Signals all subscriber streams and the background PostgreSQL listener to shut down cleanly.
    pub fn close(&self) {
        self.inner.request_shutdown();
    }
}

/// Active subscription handle decremented automatically when the SSE stream drops.
pub struct RealtimeSubscription {
    inner: Arc<HubInner>,
    rx: broadcast::Receiver<RealtimeErpEvent>,
    shutdown: watch::Receiver<bool>,
}

impl RealtimeSubscription {
    /// Awaits the next broadcast event, returning `None` once the hub shuts down.
    pub async fn recv(&mut self) -> Option<RealtimeErpEvent> {
        loop {
            if *self.shutdown.borrow() {
                return None;
            }
            tokio::select! {
                _ = wait_shutdown(&mut self.shutdown) => return None,
                msg = self.rx.recv() => match msg {
                    Ok(event) => return Some(event),
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        }
    }
}

impl Drop for RealtimeSubscription {
    fn drop(&mut self) {
        self.inner.subscriber_count.fetch_sub(1, Ordering::AcqRel);
    }
}

#[singleton]
async fn realtime_hub() -> laravel::Result<RealtimeHub> {
    Ok(RealtimeHub::new())
}

async fn wait_shutdown(shutdown: &mut watch::Receiver<bool>) {
    while !*shutdown.borrow() {
        if shutdown.changed().await.is_err() {
            return;
        }
    }
}

async fn run_pg_listener(inner: Arc<HubInner>, options: PgConnectOptions) {
    let mut shutdown_rx = inner.shutdown_tx.subscribe();
    let mut attempt: u32 = 0;

    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        let connect_fut = PgPoolOptions::new()
            .max_connections(1)
            .max_lifetime(None)
            .idle_timeout(None)
            .connect_with(options.clone());

        let pool = tokio::select! {
            _ = wait_shutdown(&mut shutdown_rx) => break,
            res = connect_fut => match res {
                Ok(pool) => pool,
                Err(error) => {
                    tracing::warn!(%error, "[realtime hub] gagal membuka koneksi LISTEN");
                    attempt = attempt.saturating_add(1);
                    if sleep_backoff(&mut shutdown_rx, attempt).await {
                        break;
                    }
                    continue;
                }
            }
        };

        {
            let mut guard = inner
                .listener_pool
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if *shutdown_rx.borrow() {
                drop(guard);
                pool.close().await;
                break;
            }
            *guard = Some(pool.clone());
        }

        let listen_res: Result<(), laravel::db::sqlx::Error> = async {
            let mut listener = PgListener::connect_with(&pool).await?;
            listener.listen(REALTIME_NOTIFY_CHANNEL).await?;
            inner.listener_listening.store(true, Ordering::Release);
            inner.listener_ready.notify_waiters();
            attempt = 0;

            loop {
                tokio::select! {
                    _ = wait_shutdown(&mut shutdown_rx) => break,
                    notification = listener.recv() => {
                        let msg = notification?;
                        if msg.channel() != REALTIME_NOTIFY_CHANNEL {
                            continue;
                        }
                        match serde_json::from_str::<RealtimeErpEvent>(msg.payload()) {
                            Ok(event) => {
                                let _ = inner.tx.send(event);
                            }
                            Err(error) => {
                                tracing::warn!(%error, "[realtime hub] payload pg_notify bukan JSON valid");
                            }
                        }
                    }
                }
            }
            Ok(())
        }
        .await;

        inner.listener_listening.store(false, Ordering::Release);
        {
            let mut guard = inner
                .listener_pool
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard = None;
        }
        pool.close().await;

        if *shutdown_rx.borrow() {
            break;
        }

        if let Err(error) = listen_res {
            tracing::warn!(%error, "[realtime hub] listener terputus, mencoba sambung ulang");
            attempt = attempt.saturating_add(1);
            if sleep_backoff(&mut shutdown_rx, attempt).await {
                break;
            }
        }
    }
}

async fn sleep_backoff(shutdown_rx: &mut watch::Receiver<bool>, attempt: u32) -> bool {
    let shift = attempt.saturating_sub(1).min(5);
    let delay_ms = 30_000u64.min(1000u64.saturating_mul(1u64 << shift));
    tokio::select! {
        _ = wait_shutdown(shutdown_rx) => true,
        () = tokio::time::sleep(Duration::from_millis(delay_ms)) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialize_notify_payload_preserves_small_and_slims_oversized_events() {
        let small = RealtimeErpEvent {
            id: "42".into(),
            channel: "erp:attendance".into(),
            event_type: "clock_in".into(),
            payload: json!({ "employee_id": "emp-1", "extra": "ok" }),
            created_at: "2026-12-04T10:00:00.000Z".into(),
        };
        let full = serialize_notify_payload(&small);
        assert!(full.len() <= MAX_PG_NOTIFY_BYTES);
        let parsed_small: Value = serde_json::from_str(&full).expect("valid JSON");
        assert_eq!(parsed_small["payload"]["extra"], "ok");

        let large_with_emp = RealtimeErpEvent {
            id: "43".into(),
            channel: "erp:attendance".into(),
            event_type: "bulk".into(),
            payload: json!({ "employee_id": "emp-1", "blob": "x".repeat(8000) }),
            created_at: "2026-12-04T10:00:00.000Z".into(),
        };
        let slim_emp_str = serialize_notify_payload(&large_with_emp);
        assert!(slim_emp_str.len() <= MAX_PG_NOTIFY_BYTES);
        let slim_emp: Value = serde_json::from_str(&slim_emp_str).expect("valid slim JSON");
        assert_eq!(slim_emp["payload"], json!({ "employee_id": "emp-1" }));

        let large_without_emp = RealtimeErpEvent {
            id: "44".into(),
            channel: "erp:finance".into(),
            event_type: "bulk".into(),
            payload: json!({ "employee_id": 123, "blob": "y".repeat(8000) }),
            created_at: "2026-12-04T10:00:00.000Z".into(),
        };
        let slim_empty_str = serialize_notify_payload(&large_without_emp);
        let slim_empty: Value = serde_json::from_str(&slim_empty_str).expect("valid empty slim JSON");
        assert_eq!(slim_empty["payload"], json!({}));
    }
}
