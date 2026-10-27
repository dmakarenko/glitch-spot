// ABOUTME: The Desktop key pair and the paired senders under ~/.glitch-spot/, both 0600.
// ABOUTME: Makes a new sender for each pairing and renders the pairing link as a QR code PNG.

use std::io;
use std::path::Path;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use hpke::kem::X25519HkdfSha256;
use hpke::{Deserializable, Kem, Serializable};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::share::token::write_private;

pub const KEY_FILE: &str = "receive-key";
pub const SENDERS_FILE: &str = "senders.json";

pub struct DesktopKey {
    pub private: [u8; 32],
    pub public: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sender {
    pub id: String,
    #[serde(serialize_with = "to_base64url", deserialize_with = "from_base64url")]
    pub secret: [u8; 32],
    pub created_at: String,
}

/// Loads the Desktop key pair from `{dir}/receive-key`, and makes it on first use.
pub fn desktop_key(dir: &Path) -> io::Result<DesktopKey> {
    let path = dir.join(KEY_FILE);
    let private = match std::fs::read(&path) {
        Ok(bytes) => <[u8; 32]>::try_from(bytes.as_slice()).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidData, "receive-key is not 32 bytes")
        })?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let (private, _) = X25519HkdfSha256::derive_keypair(&random_32());
            let private: [u8; 32] = private.to_bytes().into();
            std::fs::create_dir_all(dir)?;
            write_private(&path, &private)?;
            private
        }
        Err(e) => return Err(e),
    };
    let sk = <X25519HkdfSha256 as Kem>::PrivateKey::from_bytes(&private)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "receive-key is not a key"))?;
    Ok(DesktopKey {
        private,
        public: X25519HkdfSha256::sk_to_pk(&sk).to_bytes().into(),
    })
}

/// The paired senders; a missing file means none.
pub fn load_senders(dir: &Path) -> io::Result<Vec<Sender>> {
    match std::fs::read(dir.join(SENDERS_FILE)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

pub fn find_sender(dir: &Path, id: &str) -> io::Result<Option<Sender>> {
    Ok(load_senders(dir)?.into_iter().find(|s| s.id == id))
}

/// Makes a new sender with a random id and secret and stores it with the others.
pub fn add_sender(dir: &Path) -> io::Result<Sender> {
    let mut id_bytes = [0u8; 6];
    OsRng.fill_bytes(&mut id_bytes);
    let sender = Sender {
        id: format!(
            "snd_{}",
            id_bytes
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        ),
        secret: random_32(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    let mut senders = load_senders(dir)?;
    senders.push(sender.clone());
    write_senders(dir, &senders)?;
    Ok(sender)
}

pub fn forget_senders(dir: &Path) -> io::Result<()> {
    write_senders(dir, &[])
}

/// The pairing link as a QR code PNG, with a quiet zone so a scanner finds it.
pub fn qr_png(link: &str) -> Vec<u8> {
    let code = qrcode::QrCode::new(link.as_bytes()).expect("a pairing link fits in a QR code");
    let image = code
        .render::<image::Luma<u8>>()
        .min_dimensions(480, 480)
        .quiet_zone(true)
        .build();
    let mut png = Vec::new();
    image
        .write_to(&mut io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("PNG encoding to memory does not fail");
    png
}

fn write_senders(dir: &Path, senders: &[Sender]) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let json = serde_json::to_vec_pretty(senders).map_err(io::Error::other)?;
    write_private(&dir.join(SENDERS_FILE), &json)
}

fn random_32() -> [u8; 32] {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    bytes
}

fn to_base64url<S: Serializer>(bytes: &[u8; 32], s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&URL_SAFE_NO_PAD.encode(bytes))
}

fn from_base64url<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 32], D::Error> {
    let text = String::deserialize(d)?;
    URL_SAFE_NO_PAD
        .decode(text)
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or_else(|| serde::de::Error::custom("secret is not 32 base64url bytes"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hpke::kem::X25519HkdfSha256;
    use hpke::{Deserializable, Kem, Serializable};

    #[cfg(unix)]
    #[test]
    fn senders_file_and_key_file_are_0600() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::TempDir::new().unwrap();
        desktop_key(temp.path()).unwrap();
        add_sender(temp.path()).unwrap();
        for name in [KEY_FILE, SENDERS_FILE] {
            let mode = std::fs::metadata(temp.path().join(name))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600, "{name}: expected 0600, got {mode:o}");
        }
    }

    #[test]
    fn desktop_key_is_made_once_and_its_public_key_matches() {
        let temp = tempfile::TempDir::new().unwrap();
        let first = desktop_key(temp.path()).unwrap();
        let second = desktop_key(temp.path()).unwrap();
        assert_eq!(first.private, second.private);
        let private = <X25519HkdfSha256 as Kem>::PrivateKey::from_bytes(&first.private).unwrap();
        let public = X25519HkdfSha256::sk_to_pk(&private);
        assert_eq!(public.to_bytes().as_slice(), first.public.as_slice());
    }

    #[test]
    fn add_sender_appends_a_new_sender_and_forget_clears_all() {
        let temp = tempfile::TempDir::new().unwrap();
        assert!(load_senders(temp.path()).unwrap().is_empty());
        let a = add_sender(temp.path()).unwrap();
        let b = add_sender(temp.path()).unwrap();
        assert_ne!(a.id, b.id);
        assert_ne!(a.secret, b.secret);
        assert!(a.id.starts_with("snd_") && a.id.len() == 16, "{}", a.id);
        assert_eq!(load_senders(temp.path()).unwrap(), vec![a.clone(), b]);
        assert_eq!(find_sender(temp.path(), &a.id).unwrap(), Some(a));

        forget_senders(temp.path()).unwrap();
        assert!(load_senders(temp.path()).unwrap().is_empty());
    }

    #[test]
    fn pair_link_round_trips_through_qr_payload() {
        let temp = tempfile::TempDir::new().unwrap();
        let key = desktop_key(temp.path()).unwrap();
        let sender = add_sender(temp.path()).unwrap();
        let link = crate::seal::pairing::link(
            "https://glitch-mac.tail-1234.ts.net/receive",
            &sender.id,
            &sender.secret,
            &key.public,
        );

        let png = qr_png(&link);

        let image = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
            .unwrap()
            .to_luma8();
        let mut prepared = rqrr::PreparedImage::prepare(image);
        let grids = prepared.detect_grids();
        assert_eq!(grids.len(), 1, "one QR code in the image");
        let (_, decoded) = grids[0].decode().unwrap();
        assert_eq!(decoded, link);
    }
}
