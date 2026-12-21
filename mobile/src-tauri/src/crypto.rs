use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use anyhow::{anyhow, Context, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use hmac::Hmac;
use pbkdf2::pbkdf2;
use rand::{rngs::OsRng, RngCore};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use x25519_dalek::{PublicKey, StaticSecret};

pub const CIPHER_PREFIX: &str = "E2E1:";
pub const DEFAULT_ROOM_KDF_DOMAIN: &str = "echat-e2ee-v1-room-domain::v1";
pub const BUILTIN_ROOM_KDF_DOMAIN: &str = env!("ECHAT_ROOM_KDF_DOMAIN");
const PBKDF2_ROUNDS: u32 = 200_000;
const DM_KDF_DOMAIN: &[u8] = b"echat-e2ee-v1-dm-ecdh";

#[derive(Debug, Clone)]
pub struct GeneratedKeyBundle {
    pub public_key_b64: String,
    pub encrypted_private_key_b64: String,
    pub key_salt_b64: String,
    pub private_key: [u8; 32],
}

fn derive_kek(password: &str, salt: &[u8]) -> [u8; 32] {
    let mut kek = [0u8; 32];
    let _ = pbkdf2::<Hmac<Sha256>>(password.as_bytes(), salt, PBKDF2_ROUNDS, &mut kek);
    kek
}

pub fn generate_and_wrap_keypair(password: &str) -> Result<GeneratedKeyBundle> {
    let secret = StaticSecret::random_from_rng(OsRng);
    let public = PublicKey::from(&secret);
    let private_bytes = secret.to_bytes();

    let mut salt = [0u8; 16];
    OsRng.fill_bytes(&mut salt);

    let kek = derive_kek(password, &salt);
    let cipher = Aes256Gcm::new_from_slice(&kek).map_err(|_| anyhow!("Invalid KEK length"))?;

    let mut nonce_bytes = [0u8; 12];
    OsRng.fill_bytes(&mut nonce_bytes);
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), private_bytes.as_slice())
        .map_err(|_| anyhow!("Failed to encrypt E2EE private key"))?;

    let mut blob = Vec::with_capacity(12 + ct.len());
    blob.extend_from_slice(&nonce_bytes);
    blob.extend_from_slice(&ct);

    Ok(GeneratedKeyBundle {
        public_key_b64: B64.encode(public.as_bytes()),
        encrypted_private_key_b64: B64.encode(&blob),
        key_salt_b64: B64.encode(salt),
        private_key: private_bytes,
    })
}

pub fn unwrap_private_key(
    password: &str,
    encrypted_private_key_b64: &str,
    key_salt_b64: &str,
) -> Result<[u8; 32]> {
    let salt = B64
        .decode(key_salt_b64.trim())
        .context("Invalid E2EE salt encoding")?;
    let blob = B64
        .decode(encrypted_private_key_b64.trim())
        .context("Invalid E2EE private key encoding")?;
    if blob.len() < 12 + 32 + 16 {
        return Err(anyhow!("Corrupted E2EE private key vault"));
    }

    let kek = derive_kek(password, &salt);
    let cipher = Aes256Gcm::new_from_slice(&kek).map_err(|_| anyhow!("Invalid KEK length"))?;
    let (nonce_bytes, ct) = blob.split_at(12);
    let pt = cipher
        .decrypt(Nonce::from_slice(nonce_bytes), ct)
        .map_err(|_| anyhow!("Không giải mã được khóa bí mật E2EE"))?;
    if pt.len() != 32 {
        return Err(anyhow!("Unexpected E2EE private key size"));
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&pt);
    Ok(key)
}

pub fn encode_private_key_b64(key: &[u8; 32]) -> String {
    B64.encode(key)
}

pub fn decode_private_key_b64(b64: &str) -> Result<[u8; 32]> {
    let bytes = B64
        .decode(b64.trim())
        .context("Invalid cached E2EE key encoding")?;
    if bytes.len() != 32 {
        return Err(anyhow!("Invalid cached E2EE key size"));
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&bytes);
    Ok(key)
}

pub fn derive_dm_key(
    my_private: &[u8; 32],
    my_id: Uuid,
    peer_id: Uuid,
    peer_public_b64: &str,
) -> Result<[u8; 32]> {
    let peer_bytes = B64
        .decode(peer_public_b64.trim())
        .context("Invalid peer E2EE public key")?;
    if peer_bytes.len() != 32 {
        return Err(anyhow!("Invalid peer E2EE public key length"));
    }
    let mut pub_arr = [0u8; 32];
    pub_arr.copy_from_slice(&peer_bytes);

    let secret = StaticSecret::from(*my_private);
    let peer_pub = PublicKey::from(pub_arr);
    let shared = secret.diffie_hellman(&peer_pub);

    let (lo, hi) = if my_id.as_bytes() <= peer_id.as_bytes() {
        (my_id, peer_id)
    } else {
        (peer_id, my_id)
    };

    let mut hasher = Sha256::new();
    hasher.update(DM_KDF_DOMAIN);
    hasher.update(shared.as_bytes());
    hasher.update(lo.as_bytes());
    hasher.update(hi.as_bytes());
    let digest = hasher.finalize();

    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    Ok(out)
}

pub fn derive_room_key_with_domain(
    domain: &str,
    room_id: i32,
    room_key_seed: &str,
    invite_code: Option<&str>,
) -> [u8; 32] {
    let effective_domain = {
        let trimmed = domain.trim();
        if trimmed.is_empty() {
            DEFAULT_ROOM_KDF_DOMAIN
        } else {
            trimmed
        }
    };
    let mut hasher = Sha256::new();
    hasher.update(effective_domain.as_bytes());
    hasher.update(room_id.to_be_bytes());
    hasher.update(room_key_seed.trim().as_bytes());
    if let Some(code) = invite_code.map(str::trim).filter(|c| !c.is_empty()) {
        hasher.update(b"::");
        hasher.update(code.to_ascii_uppercase().as_bytes());
    }
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

pub fn encrypt_text(key: &[u8; 32], plaintext: &str) -> Result<String> {
    if plaintext.is_empty() {
        return Ok(String::new());
    }
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| anyhow!("Invalid AES key"))?;
    let mut nonce_bytes = [0u8; 12];
    OsRng.fill_bytes(&mut nonce_bytes);

    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), plaintext.as_bytes())
        .map_err(|_| anyhow!("Mã hóa tin nhắn thất bại"))?;

    let mut payload = Vec::with_capacity(12 + ct.len());
    payload.extend_from_slice(&nonce_bytes);
    payload.extend_from_slice(&ct);

    Ok(format!("{CIPHER_PREFIX}{}", B64.encode(&payload)))
}

pub fn try_decrypt_text(key: &[u8; 32], payload: &str) -> std::result::Result<String, &'static str> {
    if payload.is_empty() {
        return Ok(String::new());
    }
    let Some(b64) = payload.strip_prefix(CIPHER_PREFIX) else {
        return Ok(payload.to_string());
    };
    let Ok(raw) = B64.decode(b64.trim()) else {
        return Err("🔒 [Tin nhắn mã hóa bị lỗi định dạng]");
    };
    if raw.len() < 12 + 16 {
        return Err("🔒 [Tin nhắn mã hóa bị hỏng]");
    }
    let Ok(cipher) = Aes256Gcm::new_from_slice(key) else {
        return Err("🔒 [Lỗi khóa giải mã]");
    };
    let (nonce_bytes, ct) = raw.split_at(12);
    match cipher.decrypt(Nonce::from_slice(nonce_bytes), ct) {
        Ok(pt) => Ok(String::from_utf8(pt)
            .unwrap_or_else(|_| "🔒 [Nội dung không phải UTF-8 hợp lệ]".to_string())),
        Err(_) => Err("🔒 [Không thể giải mã tin nhắn]"),
    }
}

pub fn decrypt_text(key: &[u8; 32], payload: &str) -> String {
    match try_decrypt_text(key, payload) {
        Ok(text) => text,
        Err(notice) => notice.to_string(),
    }
}

pub fn decrypt_room_text(
    primary_key: &[u8; 32],
    fallback_key: Option<&[u8; 32]>,
    payload: &str,
) -> String {
    match try_decrypt_text(primary_key, payload) {
        Ok(text) => text,
        Err(err) => {
            if let Some(fb) = fallback_key {
                if let Ok(text) = try_decrypt_text(fb, payload) {
                    return text;
                }
            }
            if err == "🔒 [Không thể giải mã tin nhắn]" {
                "🔒 [Không thể giải mã tin nhắn — kiểm tra room_kdf_domain]".to_string()
            } else {
                err.to_string()
            }
        }
    }
}
