// ABOUTME: Seals the iOS wire fixture for a real pairing, padded to a size, as an iPhone would.
// ABOUTME: Usage: cargo run --example seal_fixture -- '<glitchspot-pair link>' <size in MB> <out file>

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use hpke::aead::ChaCha20Poly1305;
use hpke::kdf::HkdfSha256;
use hpke::kem::X25519HkdfSha256;
use hpke::{Deserializable, Kem, OpModeS, PskBundle, Serializable};
use percent_encoding::percent_decode_str;
use rand_core::TryRngCore;
use serde_json::Value;

use glitch_spot::seal;

const WIRE: &str = include_str!("../../tests/fixtures/ios-contract/wire-snapshot.json");

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, link, size_mb, out] = args.as_slice() else {
        eprintln!("usage: seal_fixture '<glitchspot-pair link>' <size in MB> <out file>");
        std::process::exit(2);
    };
    let field = |name: &str| -> String {
        let query = link.split_once('?').expect("the link has a query").1;
        let value = query
            .split('&')
            .find_map(|pair| pair.strip_prefix(&format!("{name}=")))
            .unwrap_or_else(|| panic!("the link has no {name} field"));
        percent_decode_str(value)
            .decode_utf8()
            .unwrap()
            .into_owned()
    };
    let bytes32 = |name: &str| -> [u8; 32] {
        URL_SAFE_NO_PAD
            .decode(field(name))
            .unwrap()
            .try_into()
            .unwrap_or_else(|_| panic!("{name} is not 32 bytes"))
    };
    let sender_id = field("sender");
    let secret = bytes32("secret");
    let public = <X25519HkdfSha256 as Kem>::PublicKey::from_bytes(&bytes32("key")).unwrap();

    let target = size_mb.parse::<usize>().expect("size in MB") * 1024 * 1024;
    let overhead = 1 + seal::ENCAPSULATED_KEY_BYTES + seal::TAG_BYTES;
    let mut delivery: Value = serde_json::from_str(WIRE).unwrap();
    delivery["delivery_id"] = Value::String(uuid::Uuid::new_v4().to_string());
    delivery["pad"] = Value::String(String::new());
    let base = serde_json::to_vec(&delivery).unwrap().len();
    delivery["pad"] = Value::String("x".repeat(target.saturating_sub(overhead + base)));
    let payload = serde_json::to_vec(&delivery).unwrap();

    let psk = PskBundle::new(&secret, sender_id.as_bytes()).unwrap();
    let (encapped, ciphertext) =
        hpke::single_shot_seal::<ChaCha20Poly1305, HkdfSha256, X25519HkdfSha256, _>(
            &OpModeS::Psk(psk),
            &public,
            seal::INFO,
            &payload,
            b"",
            &mut rand_core::OsRng.unwrap_err(),
        )
        .unwrap();
    let mut body = vec![seal::VERSION_BYTE];
    body.extend_from_slice(&encapped.to_bytes());
    body.extend_from_slice(&ciphertext);
    std::fs::write(out, &body).unwrap();
    println!("{} bytes for sender {sender_id} -> {out}", body.len());
}
