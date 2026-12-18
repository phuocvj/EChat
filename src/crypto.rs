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

/// Generate a fresh X25519 identity keypair and wrap the 32-byte private key using
/// PBKDF2-HMAC-SHA256 (200,000 rounds) + AES-256-GCM derived purely from the user's password.
/// The server only ever stores the public key, random salt, and authenticated ciphertext.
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

/// Unwrap the user's X25519 private key from the server vault using their login password.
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

/// True End-to-End 1-on-1 DM symmetric key derived via X25519 ECDH + domain-separated SHA-256.
/// Both participants independently compute the exact same 256-bit key; the server never sees it.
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

/// Per-room 256-bit AES-GCM key derived from the room's unique random seed, room ID,
/// private invite code (if private), and configured E2EE room KDF domain.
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

/// Per-room 256-bit AES-GCM key using the build-time embedded room KDF domain.
#[cfg(test)]
pub fn derive_room_key(room_id: i32, room_key_seed: &str, invite_code: Option<&str>) -> [u8; 32] {
    derive_room_key_with_domain(BUILTIN_ROOM_KDF_DOMAIN, room_id, room_key_seed, invite_code)
}

/// Encrypt a UTF-8 message string with AES-256-GCM + fresh random 96-bit nonce.
/// Wire format: `E2E1:<base64(nonce_12B || ciphertext || tag_16B)>`.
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

/// Decrypt an `E2E1:...` message payload using AES-256-GCM.
/// Returns `Ok(plaintext)` or `Err(user_facing_notice)` if corrupted or key mismatch.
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

/// Decrypt an `E2E1:...` message payload using AES-256-GCM.
/// Returns a readable lock notice if the ciphertext is corrupted or the key doesn't match.
pub fn decrypt_text(key: &[u8; 32], payload: &str) -> String {
    match try_decrypt_text(key, payload) {
        Ok(text) => text,
        Err(notice) => notice.to_string(),
    }
}

/// Decrypt an `E2E1:...` room payload with a primary key and optional fallback key (e.g. default domain).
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

pub fn is_encrypted_payload(text: &str) -> bool {
    text.starts_with(CIPHER_PREFIX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keypair_wrap_unwrap_and_wrong_password_fails() {
        let bundle = generate_and_wrap_keypair("matkhau123!").expect("generate keypair");
        let unwrapped = unwrap_private_key(
            "matkhau123!",
            &bundle.encrypted_private_key_b64,
            &bundle.key_salt_b64,
        )
        .expect("unwrap with correct password");
        assert_eq!(unwrapped, bundle.private_key);

        let wrong = unwrap_private_key(
            "saimatkhau",
            &bundle.encrypted_private_key_b64,
            &bundle.key_salt_b64,
        );
        assert!(wrong.is_err());
    }

    #[test]
    fn dm_x25519_ecdh_end_to_end_round_trip() {
        let alice_id = Uuid::from_u128(1);
        let bob_id = Uuid::from_u128(2);
        let eve_id = Uuid::from_u128(3);

        let alice = generate_and_wrap_keypair("alice_pass").unwrap();
        let bob = generate_and_wrap_keypair("bob_pass").unwrap();
        let eve = generate_and_wrap_keypair("eve_pass").unwrap();

        let key_ab = derive_dm_key(&alice.private_key, alice_id, bob_id, &bob.public_key_b64)
            .expect("alice->bob key");
        let key_ba = derive_dm_key(&bob.private_key, bob_id, alice_id, &alice.public_key_b64)
            .expect("bob->alice key");
        assert_eq!(key_ab, key_ba);

        let msg = "Xin chào! Tin nhắn mật khẩu nội bộ 🔐 100% bảo mật.";
        let enc = encrypt_text(&key_ab, msg).expect("encrypt");
        assert!(enc.starts_with(CIPHER_PREFIX));
        assert!(!enc.contains("Xin chào"));

        let dec = decrypt_text(&key_ba, &enc);
        assert_eq!(dec, msg);

        // Eve cannot decrypt Alice & Bob's ciphertext
        let key_eve = derive_dm_key(&eve.private_key, eve_id, alice_id, &alice.public_key_b64)
            .expect("eve key");
        let eve_dec = decrypt_text(&key_eve, &enc);
        assert_ne!(eve_dec, msg);
        assert!(eve_dec.contains("Không thể giải mã"));
    }

    #[test]
    fn room_aes256_gcm_round_trip_and_tamper_detection() {
        let key = derive_room_key(1001, "randomSeedXYZ123", Some("A7K9P2"));
        let plain = "Họp khẩn lúc 14h chiều nay nhé mọi người!";
        let mut enc = encrypt_text(&key, plain).expect("encrypt room");
        assert!(enc.starts_with(CIPHER_PREFIX));
        assert_eq!(decrypt_text(&key, &enc), plain);

        // Tamper 1 character of ciphertext -> AES-GCM authentication tag must reject it
        let last = enc.pop().unwrap();
        enc.push(if last == 'A' { 'B' } else { 'A' });
        let tampered = decrypt_text(&key, &enc);
        assert_ne!(tampered, plain);

        // Different room seed cannot decrypt
        let wrong_key = derive_room_key(1001, "otherSeed", Some("A7K9P2"));
        let enc2 = encrypt_text(&key, plain).unwrap();
        assert_ne!(decrypt_text(&wrong_key, &enc2), plain);
    }

    #[test]
    fn room_custom_domain_and_default_fallback_decrypt() {
        let custom_key =
            derive_room_key_with_domain("custom-secret-domain::v2", 1, "seed123", None);
        let default_key =
            derive_room_key_with_domain(DEFAULT_ROOM_KDF_DOMAIN, 1, "seed123", None);
        assert_ne!(custom_key, default_key);

        let custom_msg = encrypt_text(&custom_key, "Tin nhắn custom domain").unwrap();
        let default_msg = encrypt_text(&default_key, "Tin nhắn default domain").unwrap();

        assert_eq!(
            decrypt_room_text(&custom_key, Some(&default_key), &custom_msg),
            "Tin nhắn custom domain"
        );
        assert_eq!(
            decrypt_room_text(&custom_key, Some(&default_key), &default_msg),
            "Tin nhắn default domain"
        );
        let failed = decrypt_room_text(&default_key, None, &custom_msg);
        assert!(failed.contains("room_kdf_domain"));
    }
}
