// ABOUTME: The write-only POST /receive route: checks the sender, opens the seal, and saves the snapshot.
// ABOUTME: One request at a time, a 25 MB body cap, and a body read timeout bound the work of the route.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::routing::post;
use axum::Router;
use tokio::sync::{mpsc, Semaphore};

use crate::mcp::store::SnapshotStore;
use crate::receive::pairing;
use crate::seal;
use crate::settings::Settings;
use crate::snapshot::{persist, wire::Delivery, Snapshot};

pub const PATH: &str = "/receive";
pub const SENDER_HEADER: &str = "x-glitch-spot-sender";
const BODY_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub struct ReceiveState {
    settings: Arc<Settings>,
    config_dir: Arc<PathBuf>,
    snapshots_dir: Arc<PathBuf>,
    store: Arc<SnapshotStore>,
    arrivals: mpsc::UnboundedSender<Snapshot>,
    busy: Arc<Semaphore>,
    // ponytail: in memory only, so a repeat after a Desktop restart saves a second copy.
    seen: Arc<Mutex<HashSet<uuid::Uuid>>>,
    body_timeout: Duration,
}

impl ReceiveState {
    pub fn new(
        settings: Arc<Settings>,
        config_dir: PathBuf,
        snapshots_dir: PathBuf,
        store: Arc<SnapshotStore>,
        arrivals: mpsc::UnboundedSender<Snapshot>,
    ) -> Self {
        ReceiveState {
            settings,
            config_dir: Arc::new(config_dir),
            snapshots_dir: Arc::new(snapshots_dir),
            store,
            arrivals,
            busy: Arc::new(Semaphore::new(1)),
            seen: Arc::new(Mutex::new(HashSet::new())),
            body_timeout: BODY_TIMEOUT,
        }
    }

    pub fn with_body_timeout(mut self, body_timeout: Duration) -> Self {
        self.body_timeout = body_timeout;
        self
    }
}

pub fn router(state: ReceiveState) -> Router {
    Router::new().route(PATH, post(receive)).with_state(state)
}

async fn receive(State(state): State<ReceiveState>, headers: HeaderMap, body: Body) -> StatusCode {
    if !state.settings.receive_enabled() {
        return StatusCode::NOT_FOUND;
    }
    let Some(sender_id) = headers.get(SENDER_HEADER).and_then(|v| v.to_str().ok()) else {
        return StatusCode::UNAUTHORIZED;
    };
    let sender = match pairing::find_sender(&state.config_dir, sender_id) {
        Ok(Some(sender)) => sender,
        Ok(None) => return StatusCode::UNAUTHORIZED,
        Err(e) => {
            eprintln!("[glitch-spot receive] read senders: {e}");
            return StatusCode::INTERNAL_SERVER_ERROR;
        }
    };
    let Ok(_permit) = state.busy.clone().try_acquire_owned() else {
        return StatusCode::SERVICE_UNAVAILABLE;
    };

    let declared_length = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok());
    if declared_length.is_some_and(|n| n > seal::MAX_SEALED_BYTES) {
        return StatusCode::PAYLOAD_TOO_LARGE;
    }
    let sealed = match tokio::time::timeout(
        state.body_timeout,
        axum::body::to_bytes(body, seal::MAX_SEALED_BYTES),
    )
    .await
    {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(_)) => return StatusCode::PAYLOAD_TOO_LARGE,
        Err(_) => return StatusCode::REQUEST_TIMEOUT,
    };

    let worker = state.clone();
    match tokio::task::spawn_blocking(move || worker.accept(&sealed, &sender)).await {
        Ok(status) => status,
        Err(e) => {
            eprintln!("[glitch-spot receive] worker: {e}");
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

impl ReceiveState {
    /// Opens, converts, and saves one sealed delivery from a known sender.
    fn accept(&self, sealed: &[u8], sender: &pairing::Sender) -> StatusCode {
        let key = match pairing::desktop_key(&self.config_dir) {
            Ok(key) => key,
            Err(e) => {
                eprintln!("[glitch-spot receive] desktop key: {e}");
                return StatusCode::INTERNAL_SERVER_ERROR;
            }
        };
        let Ok(payload) = seal::open(sealed, &key.private, &sender.id, &sender.secret) else {
            return StatusCode::UNAUTHORIZED;
        };
        let delivery = match Delivery::from_slice(&payload) {
            Ok(delivery) => delivery,
            Err(_) => return StatusCode::BAD_REQUEST,
        };
        let delivery_id = delivery.delivery_id;
        if !self.seen.lock().unwrap().insert(delivery_id) {
            return StatusCode::OK;
        }

        let saved = self.save(delivery);
        if saved != StatusCode::OK {
            self.seen.lock().unwrap().remove(&delivery_id);
        }
        saved
    }

    fn save(&self, delivery: Delivery) -> StatusCode {
        let built = match delivery
            .into_built(&self.snapshots_dir, self.settings.current_redaction_style())
        {
            Ok(built) => built,
            Err(_) => return StatusCode::BAD_REQUEST,
        };
        if let Err(e) = persist::write(&self.snapshots_dir, &built) {
            eprintln!("[glitch-spot receive] persist: {e}");
            return StatusCode::INTERNAL_SERVER_ERROR;
        }
        self.store.publish(built.snapshot.clone());
        let _ = self.arrivals.send(built.snapshot);
        StatusCode::OK
    }
}
