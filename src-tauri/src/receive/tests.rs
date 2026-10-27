// ABOUTME: Route tests for POST /receive: auth, limits, dedup, and the arrival path.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{Request, StatusCode};
use axum::Router;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use hpke::aead::ChaCha20Poly1305;
use hpke::kdf::HkdfSha256;
use hpke::kem::X25519HkdfSha256;
use hpke::{Deserializable, Kem, OpModeS, PskBundle, Serializable};
use rand_core::TryRngCore;
use serde_json::Value;
use tokio::sync::mpsc;
use tower::ServiceExt;

use super::pairing::{self, Sender};
use super::router::{self, ReceiveState, SENDER_HEADER};
use crate::mcp::store::SnapshotStore;
use crate::seal;
use crate::settings::Settings;
use crate::snapshot::Snapshot;

const KEY: &str = include_str!("../../../tests/fixtures/ios-contract/desktop-test-key.json");
const INPUTS: &str = include_str!("../../../tests/fixtures/ios-contract/pairing-inputs.json");
const WIRE: &str = include_str!("../../../tests/fixtures/ios-contract/wire-snapshot.json");
const SEALED: &[u8] = include_bytes!("../../../tests/fixtures/ios-contract/sealed-snapshot.bin");

const MIB: usize = 1024 * 1024;

fn bytes32(fixture: &str, field: &str) -> [u8; 32] {
    let json: Value = serde_json::from_str(fixture).unwrap();
    URL_SAFE_NO_PAD
        .decode(json[field].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap()
}

fn fixture_sender() -> Sender {
    let inputs: Value = serde_json::from_str(INPUTS).unwrap();
    Sender {
        id: inputs["sender_id"].as_str().unwrap().to_owned(),
        secret: bytes32(INPUTS, "sender_secret"),
        created_at: "2026-10-27T00:00:00Z".into(),
    }
}

struct Harness {
    _temp: tempfile::TempDir,
    config_dir: PathBuf,
    snapshots_dir: PathBuf,
    store: Arc<SnapshotStore>,
    arrivals: mpsc::UnboundedReceiver<Snapshot>,
    app: Router,
}

/// A receive route with the test Desktop key, the fixture sender, and receive on.
fn harness(body_timeout: Duration) -> Harness {
    let temp = tempfile::TempDir::new().unwrap();
    let config_dir = temp.path().join("config");
    let snapshots_dir = temp.path().join("snapshots");
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&snapshots_dir).unwrap();
    std::fs::write(
        config_dir.join(pairing::KEY_FILE),
        bytes32(KEY, "private_key"),
    )
    .unwrap();
    write_senders(&config_dir, &[fixture_sender()]);

    let settings = Arc::new(Settings::load_from(&config_dir).unwrap());
    settings.save_receive_enabled(&config_dir, true).unwrap();
    let store = Arc::new(SnapshotStore::new());
    let (tx, arrivals) = mpsc::unbounded_channel();
    let state = ReceiveState::new(
        settings,
        config_dir.clone(),
        snapshots_dir.clone(),
        store.clone(),
        tx,
    )
    .with_body_timeout(body_timeout);
    Harness {
        _temp: temp,
        config_dir,
        snapshots_dir,
        store,
        arrivals,
        app: router::router(state),
    }
}

fn write_senders(config_dir: &Path, senders: &[Sender]) {
    std::fs::write(
        config_dir.join(pairing::SENDERS_FILE),
        serde_json::to_vec(senders).unwrap(),
    )
    .unwrap();
}

/// Seals `payload` like the iPhone does, for the test Desktop key and `sender`.
fn seal_for(payload: &[u8], sender: &Sender) -> Vec<u8> {
    let public =
        <X25519HkdfSha256 as Kem>::PublicKey::from_bytes(&bytes32(KEY, "public_key")).unwrap();
    let psk = PskBundle::new(&sender.secret, sender.id.as_bytes()).unwrap();
    let (encapped, ciphertext) =
        hpke::single_shot_seal::<ChaCha20Poly1305, HkdfSha256, X25519HkdfSha256, _>(
            &OpModeS::Psk(psk),
            &public,
            seal::INFO,
            payload,
            b"",
            &mut rand_core::OsRng.unwrap_err(),
        )
        .unwrap();
    let mut body = vec![seal::VERSION_BYTE];
    body.extend_from_slice(&encapped.to_bytes());
    body.extend_from_slice(&ciphertext);
    body
}

/// The Swift wire fixture with a new delivery id and `pad` bytes of padding.
fn delivery(pad: usize) -> Vec<u8> {
    let mut json: Value = serde_json::from_str(WIRE).unwrap();
    json["delivery_id"] = Value::String(uuid::Uuid::new_v4().to_string());
    json["pad"] = Value::String("x".repeat(pad));
    serde_json::to_vec(&json).unwrap()
}

/// A sealed delivery of exactly `size` bytes.
fn sealed_of_size(size: usize) -> Vec<u8> {
    let overhead = 1 + seal::ENCAPSULATED_KEY_BYTES + seal::TAG_BYTES;
    let base = delivery(0).len();
    let sealed = seal_for(&delivery(size - overhead - base), &fixture_sender());
    assert_eq!(sealed.len(), size);
    sealed
}

fn post(sender_id: Option<&str>, body: Body) -> Request<Body> {
    let mut req = Request::post("/receive");
    if let Some(id) = sender_id {
        req = req.header(SENDER_HEADER, id);
    }
    req.body(body).unwrap()
}

/// The guard turns a hang into a failure; a debug-build 24 MiB open under a full parallel suite is slow.
async fn status(app: &Router, req: Request<Body>) -> StatusCode {
    tokio::time::timeout(Duration::from_secs(120), app.clone().oneshot(req))
        .await
        .expect("the route answered in time")
        .unwrap()
        .status()
}

fn never_ending_body() -> Body {
    Body::from_stream(futures::stream::pending::<Result<Bytes, std::io::Error>>())
}

fn snapshot_folders(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

#[tokio::test]
async fn valid_sealed_snapshot_persists_and_publishes() {
    let mut h = harness(Duration::from_secs(10));
    let sender = fixture_sender();

    let got = status(&h.app, post(Some(&sender.id), Body::from(SEALED))).await;

    assert_eq!(got, StatusCode::OK);
    let folders = snapshot_folders(&h.snapshots_dir);
    assert_eq!(folders.len(), 1, "one snapshot folder: {folders:?}");
    let id = &folders[0];
    assert_ne!(id, "../../etc", "the Desktop app makes the id");
    for name in [
        crate::snapshot::snapshot_json_filename(id),
        crate::snapshot::clean_png_filename(id),
        crate::snapshot::annotated_png_filename(id),
    ] {
        assert!(h.snapshots_dir.join(id).join(&name).is_file(), "{name}");
    }
    assert_eq!(h.store.get_latest().unwrap().id, *id);
    let arrived = h.arrivals.try_recv().expect("an arrival event");
    assert_eq!(arrived.id, *id);
    assert_eq!(arrived.context.app.unwrap().name, "Ondera");
}

#[tokio::test]
async fn unknown_sender_gets_401() {
    let h = harness(Duration::from_secs(10));
    assert_eq!(
        status(&h.app, post(Some("snd_000000000000"), never_ending_body())).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        status(&h.app, post(None, never_ending_body())).await,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn wrong_psk_gets_401() {
    let h = harness(Duration::from_secs(10));
    let mut sender = fixture_sender();
    sender.secret[0] ^= 0xff;
    write_senders(&h.config_dir, &[sender.clone()]);

    let got = status(&h.app, post(Some(&sender.id), Body::from(SEALED))).await;

    assert_eq!(got, StatusCode::UNAUTHORIZED);
    assert!(snapshot_folders(&h.snapshots_dir).is_empty());
}

#[tokio::test]
async fn forgotten_sender_gets_401() {
    let h = harness(Duration::from_secs(10));
    pairing::forget_senders(&h.config_dir).unwrap();

    let got = status(&h.app, post(Some(&fixture_sender().id), Body::from(SEALED))).await;

    assert_eq!(got, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn receive_off_gets_404() {
    let h = harness(Duration::from_secs(10));
    Settings::load_from(&h.config_dir)
        .unwrap()
        .save_receive_enabled(&h.config_dir, false)
        .unwrap();
    let off = harness_with_settings_from(&h);

    let got = status(&off, post(Some(&fixture_sender().id), Body::from(SEALED))).await;

    assert_eq!(got, StatusCode::NOT_FOUND);
}

/// A route over the same folders whose settings are read again from disk.
fn harness_with_settings_from(h: &Harness) -> Router {
    let (tx, _rx) = mpsc::unbounded_channel();
    router::router(ReceiveState::new(
        Arc::new(Settings::load_from(&h.config_dir).unwrap()),
        h.config_dir.clone(),
        h.snapshots_dir.clone(),
        h.store.clone(),
        tx,
    ))
}

#[tokio::test]
async fn bad_delivery_json_gets_400() {
    let h = harness(Duration::from_secs(10));
    let sender = fixture_sender();
    let sealed = seal_for(b"{\"v\":1}", &sender);

    let got = status(&h.app, post(Some(&sender.id), Body::from(sealed))).await;

    assert_eq!(got, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn body_of_24mb_is_accepted() {
    let h = harness(Duration::from_secs(60));
    let sealed = sealed_of_size(24 * MIB);

    let got = status(&h.app, post(Some(&fixture_sender().id), Body::from(sealed))).await;

    assert_eq!(got, StatusCode::OK);
    assert_eq!(snapshot_folders(&h.snapshots_dir).len(), 1);
}

#[tokio::test]
async fn body_over_25mb_gets_413() {
    let h = harness(Duration::from_secs(60));
    let id = fixture_sender().id;
    let too_big = seal::MAX_SEALED_BYTES + 1;

    let with_length = Request::post("/receive")
        .header(SENDER_HEADER, &id)
        .header("content-length", too_big)
        .body(Body::from(vec![0u8; too_big]))
        .unwrap();
    assert_eq!(
        status(&h.app, with_length).await,
        StatusCode::PAYLOAD_TOO_LARGE
    );

    let chunks = (0..26).map(|_| Ok::<_, std::io::Error>(Bytes::from(vec![0u8; MIB])));
    let chunked = post(Some(&id), Body::from_stream(futures::stream::iter(chunks)));
    assert_eq!(status(&h.app, chunked).await, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn repeat_delivery_id_writes_one_snapshot() {
    let h = harness(Duration::from_secs(10));
    let id = fixture_sender().id;

    let (a, b) = tokio::join!(
        status(&h.app, post(Some(&id), Body::from(SEALED))),
        status(&h.app, post(Some(&id), Body::from(SEALED))),
    );
    let again = status(&h.app, post(Some(&id), Body::from(SEALED))).await;

    for got in [a, b] {
        assert!(
            got == StatusCode::OK || got == StatusCode::SERVICE_UNAVAILABLE,
            "{got}"
        );
    }
    assert_eq!(again, StatusCode::OK);
    assert_eq!(snapshot_folders(&h.snapshots_dir).len(), 1);
}

#[tokio::test]
async fn busy_route_gets_503() {
    let h = harness(Duration::from_secs(10));
    let id = fixture_sender().id;
    let slow = tokio::spawn(h.app.clone().oneshot(post(Some(&id), never_ending_body())));
    tokio::time::sleep(Duration::from_millis(100)).await;

    let got = status(&h.app, post(Some(&id), Body::from(SEALED))).await;

    assert_eq!(got, StatusCode::SERVICE_UNAVAILABLE);
    slow.abort();
}

#[tokio::test]
async fn slow_body_gets_408() {
    let h = harness(Duration::from_millis(200));

    let got = status(
        &h.app,
        post(Some(&fixture_sender().id), never_ending_body()),
    )
    .await;

    assert_eq!(got, StatusCode::REQUEST_TIMEOUT);
}

#[test]
fn route_constants_match_contract_json() {
    let contract: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/ios-contract/contract.json"
    ))
    .unwrap();
    let receive = &contract["receive"];
    assert_eq!(receive["method"], "POST");
    assert_eq!(receive["path"], router::PATH);
    assert_eq!(
        receive["sender_header"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase(),
        SENDER_HEADER
    );
    assert_eq!(receive["status"]["ok_or_repeat"], 200);
    assert_eq!(receive["status"]["unknown_sender_or_bad_seal"], 401);
    assert_eq!(receive["status"]["too_large"], 413);
    assert_eq!(receive["status"]["busy"], 503);
}
