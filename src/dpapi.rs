use anyhow::{anyhow, Result};

#[cfg(windows)]
const PREFIX: &str = "dpapi:";
#[cfg(not(windows))]
const LOCAL_PREFIX: &str = "local:";
const ENTROPY: &[u8] = b"EChat-Session-DPAPI-v1";

#[cfg(windows)]
mod win {
    use core::ffi::c_void;
    use std::ptr;

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            p_data_in: *const DataBlob,
            sz_data_descr: *const u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *mut c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;

        fn CryptUnprotectData(
            p_data_in: *const DataBlob,
            ppsz_data_descr: *mut *mut u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *mut c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(hmem: *mut c_void) -> *mut c_void;
    }

    pub fn protect(plain: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
        let mut in_buf = plain.to_vec();
        let mut ent_buf = entropy.to_vec();
        let in_blob = DataBlob {
            cb_data: in_buf.len() as u32,
            pb_data: in_buf.as_mut_ptr(),
        };
        let ent_blob = DataBlob {
            cb_data: ent_buf.len() as u32,
            pb_data: ent_buf.as_mut_ptr(),
        };
        let mut out_blob = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };

        let ok = unsafe {
            CryptProtectData(
                &in_blob,
                ptr::null(),
                &ent_blob,
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };

        // Best-effort zero plaintext copy
        for b in &mut in_buf {
            *b = 0;
        }

        if ok == 0 || out_blob.pb_data.is_null() {
            return Err("Windows DPAPI CryptProtectData failed".into());
        }

        let slice = unsafe { std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize) };
        let result = slice.to_vec();
        unsafe {
            LocalFree(out_blob.pb_data.cast::<c_void>());
        }
        Ok(result)
    }

    pub fn unprotect(cipher: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
        let mut in_buf = cipher.to_vec();
        let mut ent_buf = entropy.to_vec();
        let in_blob = DataBlob {
            cb_data: in_buf.len() as u32,
            pb_data: in_buf.as_mut_ptr(),
        };
        let ent_blob = DataBlob {
            cb_data: ent_buf.len() as u32,
            pb_data: ent_buf.as_mut_ptr(),
        };
        let mut out_blob = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };

        let ok = unsafe {
            CryptUnprotectData(
                &in_blob,
                ptr::null_mut(),
                &ent_blob,
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };

        if ok == 0 || out_blob.pb_data.is_null() {
            return Err("Windows DPAPI CryptUnprotectData failed (wrong user/machine or corrupted)".into());
        }

        let slice = unsafe { std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize) };
        let result = slice.to_vec();
        unsafe {
            // Zero output buffer before freeing
            ptr::write_bytes(out_blob.pb_data, 0, out_blob.cb_data as usize);
            LocalFree(out_blob.pb_data.cast::<c_void>());
        }
        Ok(result)
    }
}

#[cfg(not(windows))]
mod unix_local {
    use aes_gcm::{
        aead::{Aead, KeyInit},
        Aes256Gcm, Nonce,
    };
    use anyhow::{anyhow, Result};
    use pbkdf2::pbkdf2_hmac;
    use rand::rngs::OsRng;
    use rand::RngCore;
    use sha2::Sha256;

    use super::ENTROPY;

    fn machine_identity() -> String {
        #[cfg(target_os = "macos")]
        {
            if let Ok(out) = std::process::Command::new("/usr/sbin/ioreg")
                .args(["-rd1", "-c", "IOPlatformExpertDevice"])
                .output()
            {
                let text = String::from_utf8_lossy(&out.stdout);
                for line in text.lines() {
                    if line.contains("IOPlatformUUID") {
                        if let Some((_, rhs)) = line.split_once('=') {
                            let uuid = rhs.trim().trim_matches('"');
                            if !uuid.is_empty() {
                                return uuid.to_string();
                            }
                        }
                    }
                }
            }
        }
        #[cfg(target_os = "linux")]
        {
            for path in ["/etc/machine-id", "/var/lib/dbus/machine-id"] {
                if let Ok(id) = std::fs::read_to_string(path) {
                    let trimmed = id.trim();
                    if !trimmed.is_empty() {
                        return trimmed.to_string();
                    }
                }
            }
        }
        String::new()
    }

    fn derive_local_key() -> [u8; 32] {
        let user = std::env::var("USER")
            .or_else(|_| std::env::var("LOGNAME"))
            .unwrap_or_default();
        let home = std::env::var("HOME").unwrap_or_default();
        let machine = machine_identity();
        let material = format!("echat-local-v1::{machine}::{user}::{home}");
        let mut key = [0u8; 32];
        pbkdf2_hmac::<Sha256>(material.as_bytes(), ENTROPY, 10_000, &mut key);
        key
    }

    pub fn protect(plain: &[u8]) -> Result<Vec<u8>> {
        let key = derive_local_key();
        let cipher = Aes256Gcm::new_from_slice(&key)
            .map_err(|_| anyhow!("Failed to initialize local session cipher"))?;
        let mut nonce_bytes = [0u8; 12];
        OsRng.fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let ciphertext = cipher
            .encrypt(nonce, plain)
            .map_err(|_| anyhow!("Failed to encrypt local session secret"))?;
        let mut out = Vec::with_capacity(12 + ciphertext.len());
        out.extend_from_slice(&nonce_bytes);
        out.extend_from_slice(&ciphertext);
        Ok(out)
    }

    pub fn unprotect(data: &[u8]) -> Result<Vec<u8>> {
        if data.len() < 12 + 16 {
            return Err(anyhow!("Local session ciphertext is truncated"));
        }
        let key = derive_local_key();
        let cipher = Aes256Gcm::new_from_slice(&key)
            .map_err(|_| anyhow!("Failed to initialize local session cipher"))?;
        let (nonce_bytes, ciphertext) = data.split_at(12);
        let nonce = Nonce::from_slice(nonce_bytes);
        cipher
            .decrypt(nonce, ciphertext)
            .map_err(|_| anyhow!("Local session decryption failed (wrong user/machine or corrupted)"))
    }
}

/// Encrypts a secret string bound to the current OS user & machine
/// (Windows DPAPI on Windows; AES-256-GCM bound to user + machine UUID on macOS/Unix).
pub fn protect_string(plain: &str) -> Result<String> {
    #[cfg(windows)]
    {
        let cipher = win::protect(plain.as_bytes(), ENTROPY).map_err(|e| anyhow!(e))?;
        Ok(format!("{PREFIX}{}", hex_encode(&cipher)))
    }
    #[cfg(not(windows))]
    {
        let cipher = unix_local::protect(plain.as_bytes())?;
        Ok(format!("{LOCAL_PREFIX}{}", hex_encode(&cipher)))
    }
}

/// Decrypts a protected string produced by `protect_string`.
pub fn unprotect_string(encoded: &str) -> Result<String> {
    #[cfg(windows)]
    {
        let hex_part = encoded
            .strip_prefix(PREFIX)
            .ok_or_else(|| anyhow!("Missing DPAPI prefix"))?;
        let cipher = hex_decode(hex_part)?;
        let plain = win::unprotect(&cipher, ENTROPY).map_err(|e| anyhow!(e))?;
        String::from_utf8(plain).map_err(|e| anyhow!("Invalid UTF-8 in decrypted token: {e}"))
    }
    #[cfg(not(windows))]
    {
        let hex_part = encoded
            .strip_prefix(LOCAL_PREFIX)
            .ok_or_else(|| anyhow!("Missing local session encryption prefix"))?;
        let cipher = hex_decode(hex_part)?;
        let plain = unix_local::unprotect(&cipher)?;
        String::from_utf8(plain).map_err(|e| anyhow!("Invalid UTF-8 in decrypted token: {e}"))
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn hex_decode(s: &str) -> Result<Vec<u8>> {
    let bytes = s.as_bytes();
    if bytes.len() % 2 != 0 {
        return Err(anyhow!("Invalid hex length"));
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let hi = hex_val(pair[0])?;
        let lo = hex_val(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_val(b: u8) -> Result<u8> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(anyhow!("Invalid hex character")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_round_trip() {
        let secret = "2a4fb796ac639e9d1a910b80ab61e21b87a62be6d17663e2fe8759b2d5ce152f";
        let encrypted = protect_string(secret).expect("Session protect should succeed");
        #[cfg(windows)]
        assert!(encrypted.starts_with("dpapi:"));
        #[cfg(not(windows))]
        assert!(encrypted.starts_with("local:"));
        assert!(!encrypted.contains(secret));
        let decrypted = unprotect_string(&encrypted).expect("Session unprotect should succeed");
        assert_eq!(decrypted, secret);
    }

    #[test]
    fn dpapi_rejects_tampered_ciphertext() {
        let encrypted = protect_string("super_secret_token").expect("protect");
        let mut bytes = encrypted.into_bytes();
        let last = bytes.len() - 1;
        bytes[last] = if bytes[last] == b'0' { b'1' } else { b'0' };
        let tampered = String::from_utf8(bytes).unwrap();
        assert!(unprotect_string(&tampered).is_err());
    }
}
