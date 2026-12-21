use std::env;
use std::fs;

fn apply_kv(
    line: &str,
    supabase_url: &mut String,
    supabase_anon_key: &mut String,
    github_repo: &mut String,
    room_kdf_domain: &mut String,
) {
    if let Some((k, v)) = line.split_once('=') {
        let key = k.trim();
        let val = v.trim().trim_matches('"').trim_matches('\'');
        if val.is_empty() {
            return;
        }
        match key {
            "supabase_url" => *supabase_url = val.to_string(),
            "supabase_anon_key" => *supabase_anon_key = val.to_string(),
            "github_repo" => *github_repo = val.to_string(),
            "room_kdf_domain" => *room_kdf_domain = val.to_string(),
            _ => {}
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=../../Cargo.toml");
    println!("cargo:rerun-if-changed=../../echat.build.toml");
    println!("cargo:rerun-if-env-changed=ECHAT_BUILD_SUPABASE_URL");
    println!("cargo:rerun-if-env-changed=ECHAT_BUILD_SUPABASE_ANON_KEY");
    println!("cargo:rerun-if-env-changed=ECHAT_BUILD_GITHUB_REPO");
    println!("cargo:rerun-if-env-changed=ECHAT_BUILD_ROOM_KDF_DOMAIN");

    let mut supabase_url = String::new();
    let mut supabase_anon_key = String::new();
    let mut github_repo = String::new();
    let mut room_kdf_domain = String::from("echat-e2ee-v1-room-domain::v1");

    // 1. Optional defaults from root Cargo.toml [package.metadata.echat]
    if let Ok(manifest) = fs::read_to_string("../../Cargo.toml") {
        let mut in_section = false;
        for raw_line in manifest.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                in_section = line == "[package.metadata.echat]";
                continue;
            }
            if in_section {
                apply_kv(
                    line,
                    &mut supabase_url,
                    &mut supabase_anon_key,
                    &mut github_repo,
                    &mut room_kdf_domain,
                );
            }
        }
    }

    // 2. Local gitignored override file: ../../echat.build.toml
    if let Ok(local_cfg) = fs::read_to_string("../../echat.build.toml") {
        for raw_line in local_cfg.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
                continue;
            }
            apply_kv(
                line,
                &mut supabase_url,
                &mut supabase_anon_key,
                &mut github_repo,
                &mut room_kdf_domain,
            );
        }
    }

    // 3. Environment variable overrides
    if let Ok(v) = env::var("ECHAT_BUILD_SUPABASE_URL") {
        if !v.trim().is_empty() {
            supabase_url = v.trim().to_string();
        }
    }
    if let Ok(v) = env::var("ECHAT_BUILD_SUPABASE_ANON_KEY") {
        if !v.trim().is_empty() {
            supabase_anon_key = v.trim().to_string();
        }
    }
    if let Ok(v) = env::var("ECHAT_BUILD_GITHUB_REPO") {
        if !v.trim().is_empty() {
            github_repo = v.trim().to_string();
        }
    }
    if let Ok(v) = env::var("ECHAT_BUILD_ROOM_KDF_DOMAIN") {
        if !v.trim().is_empty() {
            room_kdf_domain = v.trim().to_string();
        }
    }

    println!("cargo:rustc-env=ECHAT_DEFAULT_SUPABASE_URL={supabase_url}");
    println!("cargo:rustc-env=ECHAT_DEFAULT_SUPABASE_ANON_KEY={supabase_anon_key}");
    println!("cargo:rustc-env=ECHAT_DEFAULT_GITHUB_REPO={github_repo}");
    println!("cargo:rustc-env=ECHAT_ROOM_KDF_DOMAIN={room_kdf_domain}");

    tauri_build::build()
}
