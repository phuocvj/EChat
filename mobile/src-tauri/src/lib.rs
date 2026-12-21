mod crypto;
mod media;
mod models;
mod supabase;

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{Manager, State};
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::models::{
    CommunityRoomSummary, DeleteFileResponse, EditMessageResponse, FriendActionResponse,
    JoinRoomResponse, Message, MessageActionResponse, MyFilesOverview, Overview,
    PrivateRoomActionResponse, RoomBanItem, RoomMemberItem, RoomMessage, SearchUserItem,
};
use crate::supabase::SupabaseClient;

const BUILTIN_SUPABASE_URL: &str = match option_env!("ECHAT_DEFAULT_SUPABASE_URL") {
    Some(v) => v,
    None => "",
};
const BUILTIN_SUPABASE_ANON_KEY: &str = match option_env!("ECHAT_DEFAULT_SUPABASE_ANON_KEY") {
    Some(v) => v,
    None => "",
};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StoredConfig {
    pub supabase_url: String,
    pub supabase_anon_key: String,
    #[serde(default)]
    pub room_kdf_domain: String,
}

impl StoredConfig {
    fn effective() -> Self {
        Self {
            supabase_url: BUILTIN_SUPABASE_URL.trim().to_string(),
            supabase_anon_key: BUILTIN_SUPABASE_ANON_KEY.trim().to_string(),
            room_kdf_domain: crypto::BUILTIN_ROOM_KDF_DOMAIN.trim().to_string(),
        }
    }

    fn is_configured(&self) -> bool {
        let u = self.supabase_url.trim();
        let k = self.supabase_anon_key.trim();
        !u.is_empty()
            && !k.is_empty()
            && (u.starts_with("https://") || u.starts_with("http://"))
            && !u.contains("YOUR-PROJECT-ID")
            && !k.contains("YOUR-SUPABASE-ANON")
    }

    fn effective_room_domain(&self) -> &str {
        let d = self.room_kdf_domain.trim();
        if !d.is_empty() {
            d
        } else if !crypto::BUILTIN_ROOM_KDF_DOMAIN.trim().is_empty() {
            crypto::BUILTIN_ROOM_KDF_DOMAIN.trim()
        } else {
            crypto::DEFAULT_ROOM_KDF_DOMAIN
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredSession {
    user_id: Uuid,
    username: String,
    token: String,
    #[serde(default)]
    e2ee_public_key: Option<String>,
    #[serde(default)]
    e2ee_private_key_b64: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserSettings {
    #[serde(default = "default_ui_style")]
    pub chat_ui_style: String,
    #[serde(default = "default_true")]
    pub notifications_enabled: bool,
}

fn default_ui_style() -> String {
    "modern".to_string()
}

fn default_true() -> bool {
    true
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            chat_ui_style: "modern".to_string(),
            notifications_enabled: true,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PublicSession {
    pub user_id: Uuid,
    pub username: String,
    pub has_e2ee: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BootstrapResponse {
    pub configured: bool,
    pub has_builtin_config: bool,
    pub supabase_url: String,
    pub room_kdf_domain: String,
    pub session: Option<PublicSession>,
    pub settings: UserSettings,
}

#[derive(Debug, Clone, Serialize)]
pub struct DownloadedFilePayload {
    pub filename: String,
    pub mime_type: String,
    pub data_b64: String,
}

#[derive(Debug, Clone)]
struct ActiveSession {
    user_id: Uuid,
    username: String,
    token: String,
    e2ee_public_key: Option<String>,
    e2ee_private_key: Option<[u8; 32]>,
}

impl ActiveSession {
    fn to_public(&self) -> PublicSession {
        PublicSession {
            user_id: self.user_id,
            username: self.username.clone(),
            has_e2ee: self.e2ee_private_key.is_some(),
        }
    }
}

#[derive(Debug, Clone)]
struct RoomKeyInfo {
    room_key_seed: Option<String>,
    invite_code: Option<String>,
}

struct InnerState {
    data_dir: PathBuf,
    config: StoredConfig,
    settings: UserSettings,
    client: Option<SupabaseClient>,
    session: Option<ActiveSession>,
    peer_keys: HashMap<Uuid, String>,
    room_keys: HashMap<i32, RoomKeyInfo>,
    thumb_cache: HashMap<Uuid, String>,
}

pub struct AppState(Arc<RwLock<InnerState>>);

impl AppState {
    fn new(data_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&data_dir);
        let cfg_path = data_dir.join("config.json");
        let mut config = StoredConfig::effective();
        if let Ok(raw) = fs::read_to_string(&cfg_path) {
            if let Ok(disk) = serde_json::from_str::<StoredConfig>(&raw) {
                if disk.is_configured() {
                    config = disk;
                }
            }
        }

        let settings_path = data_dir.join("settings.json");
        let settings = fs::read_to_string(&settings_path)
            .ok()
            .and_then(|s| serde_json::from_str::<UserSettings>(&s).ok())
            .unwrap_or_default();

        let client = if config.is_configured() {
            SupabaseClient::new(config.supabase_url.clone(), config.supabase_anon_key.clone()).ok()
        } else {
            None
        };

        let session_path = data_dir.join("session.json");
        let session = fs::read_to_string(&session_path)
            .ok()
            .and_then(|s| serde_json::from_str::<StoredSession>(&s).ok())
            .map(|ss| ActiveSession {
                user_id: ss.user_id,
                username: ss.username,
                token: ss.token,
                e2ee_public_key: ss.e2ee_public_key,
                e2ee_private_key: ss
                    .e2ee_private_key_b64
                    .as_deref()
                    .and_then(|b| crypto::decode_private_key_b64(b).ok()),
            });

        Self(Arc::new(RwLock::new(InnerState {
            data_dir,
            config,
            settings,
            client,
            session,
            peer_keys: HashMap::new(),
            room_keys: HashMap::new(),
            thumb_cache: HashMap::new(),
        })))
    }
}

fn save_session_disk(data_dir: &PathBuf, session: Option<&ActiveSession>) {
    let path = data_dir.join("session.json");
    match session {
        Some(s) => {
            let stored = StoredSession {
                user_id: s.user_id,
                username: s.username.clone(),
                token: s.token.clone(),
                e2ee_public_key: s.e2ee_public_key.clone(),
                e2ee_private_key_b64: s
                    .e2ee_private_key
                    .as_ref()
                    .map(crypto::encode_private_key_b64),
            };
            if let Ok(json) = serde_json::to_string_pretty(&stored) {
                let _ = fs::write(path, json);
            }
        }
        None => {
            let _ = fs::remove_file(path);
        }
    }
}

fn compute_room_keys(
    domain: &str,
    room_id: i32,
    seed: Option<&str>,
    invite_code: Option<&str>,
) -> Option<([u8; 32], Option<[u8; 32]>)> {
    let seed = seed.map(str::trim).filter(|s| !s.is_empty())?;
    let primary = crypto::derive_room_key_with_domain(domain, room_id, seed, invite_code);
    let fallback = if domain != crypto::DEFAULT_ROOM_KDF_DOMAIN {
        Some(crypto::derive_room_key_with_domain(
            crypto::DEFAULT_ROOM_KDF_DOMAIN,
            room_id,
            seed,
            invite_code,
        ))
    } else {
        None
    };
    Some((primary, fallback))
}

fn decrypt_dm_msg(
    my_priv: Option<&[u8; 32]>,
    my_id: Uuid,
    peer_id: Uuid,
    peer_pub: Option<&str>,
    msg: &mut Message,
) {
    if let (Some(priv_key), Some(pub_b64)) = (my_priv, peer_pub) {
        if let Ok(dm_key) = crypto::derive_dm_key(priv_key, my_id, peer_id, pub_b64) {
            if !msg.is_recalled {
                msg.content = crypto::decrypt_text(&dm_key, &msg.content);
            }
            if let Some(rc) = msg.reply_to_content.as_mut() {
                if !msg.reply_to_recalled {
                    *rc = crypto::decrypt_text(&dm_key, rc);
                }
            }
        }
    }
}

fn decrypt_room_msg(
    domain: &str,
    room_id: i32,
    info: Option<&RoomKeyInfo>,
    msg: &mut RoomMessage,
) {
    if let Some((primary, fallback)) = info.and_then(|i| {
        compute_room_keys(
            domain,
            room_id,
            i.room_key_seed.as_deref(),
            i.invite_code.as_deref(),
        )
    }) {
        if !msg.is_recalled {
            msg.content = crypto::decrypt_room_text(&primary, fallback.as_ref(), &msg.content);
        }
        if let Some(rc) = msg.reply_to_content.as_mut() {
            if !msg.reply_to_recalled {
                *rc = crypto::decrypt_room_text(&primary, fallback.as_ref(), rc);
            }
        }
    }
}

async fn require_auth(state: &AppState) -> Result<(SupabaseClient, ActiveSession, String), String> {
    let guard = state.0.read().await;
    let client = guard
        .client
        .clone()
        .ok_or_else(|| "Chưa cấu hình máy chủ Supabase".to_string())?;
    let session = guard
        .session
        .clone()
        .ok_or_else(|| "Chưa đăng nhập".to_string())?;
    let domain = guard.config.effective_room_domain().to_string();
    Ok((client, session, domain))
}

#[tauri::command]
async fn get_bootstrap(state: State<'_, AppState>) -> Result<BootstrapResponse, String> {
    let (client, maybe_session, config, settings) = {
        let g = state.0.read().await;
        (
            g.client.clone(),
            g.session.clone(),
            g.config.clone(),
            g.settings.clone(),
        )
    };

    let mut valid_session = None;
    if let (Some(c), Some(mut sess)) = (client, maybe_session) {
        match c.me(&sess.token).await {
            Ok(me) => {
                sess.user_id = me.user_id;
                sess.username = me.username;
                if me.e2ee_public_key.is_some() {
                    sess.e2ee_public_key = me.e2ee_public_key;
                }
                let pub_s = sess.to_public();
                let mut g = state.0.write().await;
                g.session = Some(sess);
                valid_session = Some(pub_s);
            }
            Err(_) => {
                let mut g = state.0.write().await;
                g.session = None;
                save_session_disk(&g.data_dir, None);
            }
        }
    }

    let has_builtin = StoredConfig::effective().is_configured();
    Ok(BootstrapResponse {
        configured: config.is_configured(),
        has_builtin_config: has_builtin,
        supabase_url: config.supabase_url,
        room_kdf_domain: config.room_kdf_domain,
        session: valid_session,
        settings,
    })
}

#[tauri::command]
async fn save_server_config(
    state: State<'_, AppState>,
    supabase_url: String,
    supabase_anon_key: String,
    room_kdf_domain: Option<String>,
) -> Result<(), String> {
    let url = supabase_url.trim().trim_end_matches('/').to_string();
    let key = supabase_anon_key.trim().to_string();
    let domain = room_kdf_domain
        .unwrap_or_default()
        .trim()
        .to_string();

    if url.is_empty() || key.is_empty() {
        return Err("Vui lòng nhập đầy đủ Supabase URL và Anon Key".to_string());
    }

    let client = SupabaseClient::new(url.clone(), key.clone()).map_err(|e| e.to_string())?;
    client.ping().await.map_err(|e| format!("Không kết nối được Supabase: {e}"))?;

    let mut g = state.0.write().await;
    let new_cfg = StoredConfig {
        supabase_url: url,
        supabase_anon_key: key,
        room_kdf_domain: if domain.is_empty() {
            crypto::BUILTIN_ROOM_KDF_DOMAIN.to_string()
        } else {
            domain
        },
    };
    let path = g.data_dir.join("config.json");
    if let Ok(json) = serde_json::to_string_pretty(&new_cfg) {
        let _ = fs::write(path, json);
    }
    g.config = new_cfg;
    g.client = Some(client);
    Ok(())
}

#[tauri::command]
async fn save_settings(
    state: State<'_, AppState>,
    chat_ui_style: String,
    notifications_enabled: bool,
) -> Result<UserSettings, String> {
    let mut g = state.0.write().await;
    g.settings = UserSettings {
        chat_ui_style: if chat_ui_style == "basic" {
            "basic".to_string()
        } else {
            "modern".to_string()
        },
        notifications_enabled,
    };
    let path = g.data_dir.join("settings.json");
    if let Ok(json) = serde_json::to_string_pretty(&g.settings) {
        let _ = fs::write(path, json);
    }
    Ok(g.settings.clone())
}

#[tauri::command]
async fn login(
    state: State<'_, AppState>,
    username: String,
    password: String,
) -> Result<PublicSession, String> {
    let client = {
        let g = state.0.read().await;
        g.client
            .clone()
            .ok_or_else(|| "Chưa cấu hình máy chủ Supabase".to_string())?
    };

    let res = client
        .login(username.trim(), &password)
        .await
        .map_err(|e| e.to_string())?;

    let active = ActiveSession {
        user_id: res.user_id,
        username: res.username,
        token: res.token,
        e2ee_public_key: res.e2ee_public_key,
        e2ee_private_key: res.e2ee_private_key,
    };
    let pub_s = active.to_public();
    let mut g = state.0.write().await;
    save_session_disk(&g.data_dir, Some(&active));
    g.session = Some(active);
    Ok(pub_s)
}

#[tauri::command]
async fn register(
    state: State<'_, AppState>,
    username: String,
    password: String,
) -> Result<PublicSession, String> {
    let client = {
        let g = state.0.read().await;
        g.client
            .clone()
            .ok_or_else(|| "Chưa cấu hình máy chủ Supabase".to_string())?
    };

    let res = client
        .register(username.trim(), &password)
        .await
        .map_err(|e| e.to_string())?;

    let active = ActiveSession {
        user_id: res.user_id,
        username: res.username,
        token: res.token,
        e2ee_public_key: res.e2ee_public_key,
        e2ee_private_key: res.e2ee_private_key,
    };
    let pub_s = active.to_public();
    let mut g = state.0.write().await;
    save_session_disk(&g.data_dir, Some(&active));
    g.session = Some(active);
    Ok(pub_s)
}

#[tauri::command]
async fn logout(state: State<'_, AppState>) -> Result<(), String> {
    let (client, token) = {
        let g = state.0.read().await;
        (g.client.clone(), g.session.as_ref().map(|s| s.token.clone()))
    };
    if let (Some(c), Some(tok)) = (client, token) {
        let _ = c.logout(&tok).await;
    }
    let mut g = state.0.write().await;
    g.session = None;
    g.peer_keys.clear();
    g.room_keys.clear();
    g.thumb_cache.clear();
    save_session_disk(&g.data_dir, None);
    Ok(())
}

#[tauri::command]
async fn get_overview(state: State<'_, AppState>) -> Result<Overview, String> {
    let (client, session, domain) = require_auth(&state).await?;
    let mut ov = client
        .get_overview(&session.token)
        .await
        .map_err(|e| e.to_string())?;

    let mut new_peer_keys = HashMap::new();
    let mut new_room_keys = HashMap::new();

    for f in &mut ov.friends {
        if let Some(pk) = &f.public_key {
            new_peer_keys.insert(f.user_id, pk.clone());
            if let (Some(priv_key), Some(last)) = (session.e2ee_private_key.as_ref(), f.last_message.as_mut()) {
                if let Ok(dm_key) = crypto::derive_dm_key(priv_key, session.user_id, f.user_id, pk) {
                    *last = crypto::decrypt_text(&dm_key, last);
                }
            }
        }
    }

    let decrypt_rooms = |rooms: &mut [CommunityRoomSummary], map: &mut HashMap<i32, RoomKeyInfo>| {
        for r in rooms.iter_mut() {
            map.insert(
                r.id,
                RoomKeyInfo {
                    room_key_seed: r.room_key_seed.clone(),
                    invite_code: r.invite_code.clone(),
                },
            );
            if let Some(last) = r.last_message.as_mut() {
                if let Some((primary, fallback)) = compute_room_keys(
                    &domain,
                    r.id,
                    r.room_key_seed.as_deref(),
                    r.invite_code.as_deref(),
                ) {
                    *last = crypto::decrypt_room_text(&primary, fallback.as_ref(), last);
                }
            }
        }
    };

    decrypt_rooms(&mut ov.rooms, &mut new_room_keys);
    decrypt_rooms(&mut ov.private_rooms, &mut new_room_keys);

    let mut g = state.0.write().await;
    g.peer_keys.extend(new_peer_keys);
    g.room_keys.extend(new_room_keys);

    Ok(ov)
}

#[tauri::command]
async fn get_dm_messages(
    state: State<'_, AppState>,
    friend_id: Uuid,
    after_id: Option<i64>,
    before_id: Option<i64>,
    limit: Option<i32>,
) -> Result<Vec<Message>, String> {
    let (client, session, _) = require_auth(&state).await?;
    let mut msgs = client
        .get_messages(
            &session.token,
            friend_id,
            after_id.unwrap_or(0),
            before_id,
            limit.unwrap_or(60),
        )
        .await
        .map_err(|e| e.to_string())?;

    let peer_pub = {
        let g = state.0.read().await;
        g.peer_keys.get(&friend_id).cloned()
    };

    for m in &mut msgs {
        decrypt_dm_msg(
            session.e2ee_private_key.as_ref(),
            session.user_id,
            friend_id,
            peer_pub.as_deref(),
            m,
        );
    }

    Ok(msgs)
}

#[tauri::command]
async fn send_dm_message(
    state: State<'_, AppState>,
    friend_id: Uuid,
    content: String,
    attachment_ids: Option<Vec<Uuid>>,
    reply_to_id: Option<i64>,
) -> Result<Message, String> {
    let (client, session, _) = require_auth(&state).await?;
    let peer_pub = {
        let g = state.0.read().await;
        g.peer_keys.get(&friend_id).cloned()
    };

    let wire_content = if content.is_empty() {
        String::new()
    } else if let (Some(priv_key), Some(pub_b64)) = (session.e2ee_private_key.as_ref(), peer_pub.as_deref()) {
        let dm_key = crypto::derive_dm_key(priv_key, session.user_id, friend_id, pub_b64)
            .map_err(|e| e.to_string())?;
        crypto::encrypt_text(&dm_key, &content).map_err(|e| e.to_string())?
    } else {
        content
    };

    let ids = attachment_ids.unwrap_or_default();
    let mut msg = client
        .send_message_with_attachments(&session.token, friend_id, &wire_content, &ids, reply_to_id)
        .await
        .map_err(|e| e.to_string())?;

    decrypt_dm_msg(
        session.e2ee_private_key.as_ref(),
        session.user_id,
        friend_id,
        peer_pub.as_deref(),
        &mut msg,
    );
    Ok(msg)
}

#[tauri::command]
async fn get_room_messages(
    state: State<'_, AppState>,
    room_id: i32,
    after_id: Option<i64>,
    before_id: Option<i64>,
    limit: Option<i32>,
) -> Result<Vec<RoomMessage>, String> {
    let (client, session, domain) = require_auth(&state).await?;
    let mut msgs = client
        .get_room_messages(
            &session.token,
            room_id,
            after_id.unwrap_or(0),
            before_id,
            limit.unwrap_or(60),
        )
        .await
        .map_err(|e| e.to_string())?;

    let room_info = {
        let g = state.0.read().await;
        g.room_keys.get(&room_id).cloned()
    };

    for m in &mut msgs {
        decrypt_room_msg(&domain, room_id, room_info.as_ref(), m);
    }

    Ok(msgs)
}

#[tauri::command]
async fn send_room_message(
    state: State<'_, AppState>,
    room_id: i32,
    content: String,
    attachment_ids: Option<Vec<Uuid>>,
    reply_to_id: Option<i64>,
) -> Result<RoomMessage, String> {
    let (client, session, domain) = require_auth(&state).await?;
    let room_info = {
        let g = state.0.read().await;
        g.room_keys.get(&room_id).cloned()
    };

    let wire_content = if content.is_empty() {
        String::new()
    } else if let Some((primary, _)) = room_info.as_ref().and_then(|i| {
        compute_room_keys(
            &domain,
            room_id,
            i.room_key_seed.as_deref(),
            i.invite_code.as_deref(),
        )
    }) {
        crypto::encrypt_text(&primary, &content).map_err(|e| e.to_string())?
    } else {
        content
    };

    let ids = attachment_ids.unwrap_or_default();
    let mut msg = client
        .send_room_message_with_attachments(&session.token, room_id, &wire_content, &ids, reply_to_id)
        .await
        .map_err(|e| e.to_string())?;

    decrypt_room_msg(&domain, room_id, room_info.as_ref(), &mut msg);
    Ok(msg)
}

#[tauri::command]
async fn edit_message(
    state: State<'_, AppState>,
    is_room: bool,
    friend_id: Option<Uuid>,
    room_id: Option<i32>,
    message_id: i64,
    content: String,
) -> Result<EditMessageResponse, String> {
    let (client, session, domain) = require_auth(&state).await?;
    let wire_content = if is_room {
        let rid = room_id.ok_or_else(|| "Thiếu room_id".to_string())?;
        let room_info = state.0.read().await.room_keys.get(&rid).cloned();
        if let Some((primary, _)) = room_info.as_ref().and_then(|i| {
            compute_room_keys(&domain, rid, i.room_key_seed.as_deref(), i.invite_code.as_deref())
        }) {
            crypto::encrypt_text(&primary, &content).map_err(|e| e.to_string())?
        } else {
            content
        }
    } else {
        let fid = friend_id.ok_or_else(|| "Thiếu friend_id".to_string())?;
        let peer_pub = state.0.read().await.peer_keys.get(&fid).cloned();
        if let (Some(priv_key), Some(pub_b64)) = (session.e2ee_private_key.as_ref(), peer_pub.as_deref()) {
            let dm_key = crypto::derive_dm_key(priv_key, session.user_id, fid, pub_b64)
                .map_err(|e| e.to_string())?;
            crypto::encrypt_text(&dm_key, &content).map_err(|e| e.to_string())?
        } else {
            content
        }
    };

    client
        .edit_message(&session.token, is_room, message_id, &wire_content)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn recall_message(
    state: State<'_, AppState>,
    is_room: bool,
    message_id: i64,
) -> Result<MessageActionResponse, String> {
    let (client, session, _) = require_auth(&state).await?;
    client
        .recall_message(&session.token, is_room, message_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn delete_message(
    state: State<'_, AppState>,
    is_room: bool,
    message_id: i64,
    for_everyone: bool,
) -> Result<MessageActionResponse, String> {
    let (client, session, _) = require_auth(&state).await?;
    client
        .delete_message(&session.token, is_room, message_id, for_everyone)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_typing(
    state: State<'_, AppState>,
    dm_peer_id: Option<Uuid>,
    room_id: Option<i32>,
    is_typing: bool,
) -> Result<(), String> {
    let (client, session, _) = require_auth(&state).await?;
    client
        .set_typing(&session.token, dm_peer_id, room_id, is_typing)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn search_users(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<SearchUserItem>, String> {
    let (client, session, _) = require_auth(&state).await?;
    client
        .search_users(&session.token, query.trim())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn send_friend_request(
    state: State<'_, AppState>,
    target_user_id: Uuid,
) -> Result<FriendActionResponse, String> {
    let (client, session, _) = require_auth(&state).await?;
    client
        .send_friend_request(&session.token, target_user_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn respond_friend_request(
    state: State<'_, AppState>,
    friendship_id: Uuid,
    accept: bool,
) -> Result<FriendActionResponse, String> {
    let (client, session, _) = require_auth(&state).await?;
    client
        .respond_friend_request(&session.token, friendship_id, accept)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn remove_friend(state: State<'_, AppState>, friend_id: Uuid) -> Result<(), String> {
    let (client, session, _) = require_auth(&state).await?;
    client
        .remove_friend(&session.token, friend_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn join_room(state: State<'_, AppState>, room_id: i32) -> Result<JoinRoomResponse, String> {
    let (client, session, _) = require_auth(&state).await?;
    let res = client
        .join_room(&session.token, room_id)
        .await
        .map_err(|e| e.to_string())?;
    if res.room_key_seed.is_some() {
        let mut g = state.0.write().await;
        g.room_keys.insert(
            room_id,
            RoomKeyInfo {
                room_key_seed: res.room_key_seed.clone(),
                invite_code: None,
            },
        );
    }
    Ok(res)
}

#[tauri::command]
async fn leave_room(state: State<'_, AppState>, room_id: i32) -> Result<(), String> {
    let (client, session, _) = require_auth(&state).await?;
    client
        .leave_room(&session.token, room_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn create_private_room(
    state: State<'_, AppState>,
    name: String,
    description: String,
) -> Result<PrivateRoomActionResponse, String> {
    let (client, session, _) = require_auth(&state).await?;
    let res = client
        .create_private_room(&session.token, name.trim(), description.trim())
        .await
        .map_err(|e| e.to_string())?;
    let mut g = state.0.write().await;
    g.room_keys.insert(
        res.room_id,
        RoomKeyInfo {
            room_key_seed: res.room_key_seed.clone(),
            invite_code: Some(res.invite_code.clone()),
        },
    );
    Ok(res)
}

#[tauri::command]
async fn join_private_room(
    state: State<'_, AppState>,
    invite_code: String,
) -> Result<PrivateRoomActionResponse, String> {
    let (client, session, _) = require_auth(&state).await?;
    let res = client
        .join_private_room(&session.token, invite_code.trim())
        .await
        .map_err(|e| e.to_string())?;
    let mut g = state.0.write().await;
    g.room_keys.insert(
        res.room_id,
        RoomKeyInfo {
            room_key_seed: res.room_key_seed.clone(),
            invite_code: Some(res.invite_code.clone()),
        },
    );
    Ok(res)
}

#[tauri::command]
async fn get_room_members(
    state: State<'_, AppState>,
    room_id: i32,
) -> Result<Vec<RoomMemberItem>, String> {
    let (client, session, _) = require_auth(&state).await?;
    client
        .get_room_members(&session.token, room_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_room_bans(
    state: State<'_, AppState>,
    room_id: i32,
) -> Result<Vec<RoomBanItem>, String> {
    let (client, session, _) = require_auth(&state).await?;
    client
        .get_room_bans(&session.token, room_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_room_announcement(
    state: State<'_, AppState>,
    room_id: i32,
    announcement: String,
) -> Result<String, String> {
    let (client, session, _) = require_auth(&state).await?;
    client
        .set_room_announcement(&session.token, room_id, announcement.trim())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn kick_room_member(
    state: State<'_, AppState>,
    room_id: i32,
    target_user_id: Uuid,
) -> Result<(), String> {
    let (client, session, _) = require_auth(&state).await?;
    client
        .kick_room_member(&session.token, room_id, target_user_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn toggle_mute_room_member(
    state: State<'_, AppState>,
    room_id: i32,
    target_user_id: Uuid,
) -> Result<bool, String> {
    let (client, session, _) = require_auth(&state).await?;
    client
        .toggle_mute_room_member(&session.token, room_id, target_user_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn ban_room_member(
    state: State<'_, AppState>,
    room_id: i32,
    target_user_id: Uuid,
) -> Result<(), String> {
    let (client, session, _) = require_auth(&state).await?;
    client
        .ban_room_member(&session.token, room_id, target_user_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn unban_room_member(
    state: State<'_, AppState>,
    room_id: i32,
    target_user_id: Uuid,
) -> Result<(), String> {
    let (client, session, _) = require_auth(&state).await?;
    client
        .unban_room_member(&session.token, room_id, target_user_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn upload_image_b64(
    state: State<'_, AppState>,
    filename: String,
    mime_type: Option<String>,
    data_b64: String,
) -> Result<Uuid, String> {
    let (client, session, _) = require_auth(&state).await?;
    let bytes = B64
        .decode(data_b64.trim())
        .map_err(|e| format!("Lỗi giải mã dữ liệu ảnh: {e}"))?;
    let mime = mime_type
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| media::guess_mime(&filename).to_string());

    let prepared = tokio::task::spawn_blocking(move || {
        media::prepare_image_from_bytes(filename, mime, bytes)
    })
    .await
    .map_err(|e| format!("Lỗi nén ảnh: {e}"))?
    .map_err(|e| e.to_string())?;

    client
        .upload_prepared_image(&session.token, &prepared)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn upload_file_b64(
    state: State<'_, AppState>,
    filename: String,
    mime_type: Option<String>,
    data_b64: String,
) -> Result<Uuid, String> {
    let (client, session, _) = require_auth(&state).await?;
    let bytes = B64
        .decode(data_b64.trim())
        .map_err(|e| format!("Lỗi giải mã dữ liệu file: {e}"))?;
    let mime = mime_type
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| media::guess_mime(&filename).to_string());

    client
        .upload_document_bytes_to_storage(&session.token, &filename, &mime, bytes)
        .await
        .map_err(|e| e.to_string())
}

fn sniff_image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        "image/png"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "image/jpeg"
    }
}

#[tauri::command]
async fn get_attachment_thumb(
    state: State<'_, AppState>,
    attachment_id: Uuid,
) -> Result<String, String> {
    {
        let g = state.0.read().await;
        if let Some(cached) = g.thumb_cache.get(&attachment_id) {
            return Ok(cached.clone());
        }
    }
    let (client, session, _) = require_auth(&state).await?;
    let bytes = client
        .get_attachment_thumb(&session.token, attachment_id)
        .await
        .map_err(|e| e.to_string())?;
    let mime = sniff_image_mime(&bytes);
    let data_url = format!("data:{mime};base64,{}", B64.encode(&bytes));
    let mut g = state.0.write().await;
    if g.thumb_cache.len() > 150 {
        g.thumb_cache.clear();
    }
    g.thumb_cache.insert(attachment_id, data_url.clone());
    Ok(data_url)
}

#[tauri::command]
async fn download_attachment(
    state: State<'_, AppState>,
    attachment_id: Uuid,
) -> Result<DownloadedFilePayload, String> {
    let (client, session, _) = require_auth(&state).await?;
    let (filename, mime_type, bytes) = client
        .download_any_file(&session.token, attachment_id)
        .await
        .map_err(|e| e.to_string())?;
    Ok(DownloadedFilePayload {
        filename,
        mime_type,
        data_b64: B64.encode(&bytes),
    })
}

#[tauri::command]
async fn list_my_files(state: State<'_, AppState>) -> Result<MyFilesOverview, String> {
    let (client, session, _) = require_auth(&state).await?;
    client
        .list_my_files(&session.token)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn delete_my_file(
    state: State<'_, AppState>,
    attachment_id: Uuid,
) -> Result<DeleteFileResponse, String> {
    let (client, session, _) = require_auth(&state).await?;
    client
        .delete_my_file(&session.token, attachment_id)
        .await
        .map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| PathBuf::from("."));
            app.manage(AppState::new(data_dir));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_bootstrap,
            save_server_config,
            save_settings,
            login,
            register,
            logout,
            get_overview,
            get_dm_messages,
            send_dm_message,
            get_room_messages,
            send_room_message,
            edit_message,
            recall_message,
            delete_message,
            set_typing,
            search_users,
            send_friend_request,
            respond_friend_request,
            remove_friend,
            join_room,
            leave_room,
            create_private_room,
            join_private_room,
            get_room_members,
            get_room_bans,
            set_room_announcement,
            kick_room_member,
            toggle_mute_room_member,
            ban_room_member,
            unban_room_member,
            upload_image_b64,
            upload_file_b64,
            get_attachment_thumb,
            download_attachment,
            list_my_files,
            delete_my_file,
        ])
        .run(tauri::generate_context!())
        .expect("error while running EChat Mobile");
}
