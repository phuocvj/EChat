use anyhow::{anyhow, Context, Result};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use reqwest::Client;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

use crate::crypto;
use crate::media::{PreparedFile, PreparedImage, CHUNK_SIZE};
use crate::models::{
    AuthSession, DeleteFileResponse, EditMessageResponse, FileDownloadInfo, FriendActionResponse,
    JoinRoomResponse, Message, MessageActionResponse, MyFilesOverview, Overview,
    PrivateRoomActionResponse, RoomBanItem, RoomMemberItem, RoomMessage, SearchUserItem,
    SocialComment, SocialCreateCommentResponse, SocialDeleteCommentResponse, SocialPost,
    SocialVoteCommentResponse, SocialVotePostResponse, StorageReservation, UserIdentity,
};

#[derive(Debug, Clone)]
pub struct SupabaseClient {
    http: Client,
    base_url: String,
    anon_key: String,
}

#[derive(Debug, Deserialize)]
struct SupabaseErrorBody {
    message: Option<String>,
    hint: Option<String>,
    details: Option<String>,
}

impl SupabaseClient {
    pub fn new(base_url: String, anon_key: String) -> Result<Self> {
        let http = Client::builder()
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(8))
            .build()
            .context("Failed to initialize HTTP client")?;

        Ok(Self {
            http,
            base_url: base_url.trim().trim_end_matches('/').to_string(),
            anon_key: anon_key.trim().to_string(),
        })
    }

    async fn rpc<T: DeserializeOwned>(&self, fn_name: &str, payload: Value) -> Result<T> {
        let url = format!("{}/rest/v1/rpc/{}", self.base_url, fn_name);
        let mut req = self
            .http
            .post(&url)
            .header("apikey", &self.anon_key)
            .header("Content-Type", "application/json");
        // Send Bearer Authorization for legacy JWT anon keys; sb_publishable_* keys use apikey header.
        if !self.anon_key.starts_with("sb_") {
            req = req.header("Authorization", format!("Bearer {}", self.anon_key));
        }

        let resp = req
            .json(&payload)
            .send()
            .await
            .with_context(|| format!("Network error calling {fn_name}"))?;

        let status = resp.status();
        let body_text = resp.text().await.unwrap_or_default();

        if !status.is_success() {
            if let Ok(err) = serde_json::from_str::<SupabaseErrorBody>(&body_text) {
                if let Some(msg) = err.message {
                    if msg.contains("Could not find the function") {
                        return Err(anyhow!(
                            "Supabase schema not installed yet. Run supabase/schema.sql in SQL Editor."
                        ));
                    }
                    let clean = msg.strip_prefix("UNAUTHORIZED: ").unwrap_or(&msg);
                    return Err(anyhow!("{}", clean));
                }
                if let Some(hint) = err.hint {
                    return Err(anyhow!("{}", hint));
                }
                if let Some(details) = err.details {
                    return Err(anyhow!("{}", details));
                }
            }
            if status.as_u16() == 404 {
                return Err(anyhow!(
                    "RPC {fn_name} not found (404). Please run supabase/schema.sql in Supabase SQL Editor."
                ));
            }
            return Err(anyhow!(
                "Supabase HTTP {} ({})",
                status.as_u16(),
                body_text.chars().take(160).collect::<String>()
            ));
        }

        serde_json::from_str::<T>(&body_text)
            .with_context(|| format!("Failed to parse response from {fn_name}"))
    }

    pub async fn ping(&self) -> Result<()> {
        let val: Value = self.rpc("echat_ping", json!({})).await?;
        if val.get("ok").and_then(Value::as_bool) == Some(true) {
            Ok(())
        } else {
            Err(anyhow!("Unexpected response from echat_ping"))
        }
    }

    pub async fn register(&self, username: &str, password: &str) -> Result<AuthSession> {
        let mut session: AuthSession = self
            .rpc(
                "echat_register",
                json!({
                    "p_username": username,
                    "p_password": password
                }),
            )
            .await?;

        // Generate X25519 identity keypair and wrap private key with user's password locally
        let pw = password.to_string();
        let bundle = tokio::task::spawn_blocking(move || crypto::generate_and_wrap_keypair(&pw))
            .await
            .context("E2EE keygen task failed")??;

        self.set_e2ee_keys(
            &session.token,
            &bundle.public_key_b64,
            &bundle.encrypted_private_key_b64,
            &bundle.key_salt_b64,
        )
        .await?;

        session.e2ee_public_key = Some(bundle.public_key_b64);
        session.e2ee_encrypted_private_key = Some(bundle.encrypted_private_key_b64);
        session.e2ee_key_salt = Some(bundle.key_salt_b64);
        session.e2ee_private_key = Some(bundle.private_key);
        Ok(session)
    }

    pub async fn login(&self, username: &str, password: &str) -> Result<AuthSession> {
        let val: Value = self
            .rpc(
                "echat_login",
                json!({
                    "p_username": username,
                    "p_password": password
                }),
            )
            .await?;

        if let Some(err_msg) = val.get("error").and_then(Value::as_str) {
            return Err(anyhow!("{}", err_msg));
        }

        let mut session = serde_json::from_value::<AuthSession>(val)
            .context("Failed to parse login response")?;

        if let (Some(enc_priv), Some(salt)) = (
            session.e2ee_encrypted_private_key.clone(),
            session.e2ee_key_salt.clone(),
        ) {
            let pw = password.to_string();
            let priv_key = tokio::task::spawn_blocking(move || {
                crypto::unwrap_private_key(&pw, &enc_priv, &salt)
            })
            .await
            .context("E2EE unwrap task failed")??;
            session.e2ee_private_key = Some(priv_key);
        } else {
            // Existing user logging into v0.6.0 for the first time: initialize E2EE keypair automatically
            let pw = password.to_string();
            let bundle =
                tokio::task::spawn_blocking(move || crypto::generate_and_wrap_keypair(&pw))
                    .await
                    .context("E2EE keygen task failed")??;
            self.set_e2ee_keys(
                &session.token,
                &bundle.public_key_b64,
                &bundle.encrypted_private_key_b64,
                &bundle.key_salt_b64,
            )
            .await?;
            session.e2ee_public_key = Some(bundle.public_key_b64);
            session.e2ee_encrypted_private_key = Some(bundle.encrypted_private_key_b64);
            session.e2ee_key_salt = Some(bundle.key_salt_b64);
            session.e2ee_private_key = Some(bundle.private_key);
        }

        Ok(session)
    }

    pub async fn set_e2ee_keys(
        &self,
        token: &str,
        public_key: &str,
        encrypted_private_key: &str,
        key_salt: &str,
    ) -> Result<()> {
        let _: Value = self
            .rpc(
                "echat_set_e2ee_keys",
                json!({
                    "p_token": token,
                    "p_public_key": public_key,
                    "p_encrypted_private_key": encrypted_private_key,
                    "p_key_salt": key_salt
                }),
            )
            .await?;
        Ok(())
    }

    pub async fn logout(&self, token: &str) -> Result<()> {
        let _: Value = self
            .rpc("echat_logout", json!({ "p_token": token }))
            .await?;
        Ok(())
    }

    pub async fn me(&self, token: &str) -> Result<UserIdentity> {
        self.rpc("echat_me", json!({ "p_token": token })).await
    }

    pub async fn get_overview(&self, token: &str) -> Result<Overview> {
        self.rpc("echat_get_overview", json!({ "p_token": token }))
            .await
    }

    pub async fn search_users(&self, token: &str, query: &str) -> Result<Vec<SearchUserItem>> {
        self.rpc(
            "echat_search_users",
            json!({
                "p_token": token,
                "p_query": query
            }),
        )
        .await
    }

    pub async fn send_friend_request(
        &self,
        token: &str,
        target_user_id: Uuid,
    ) -> Result<FriendActionResponse> {
        self.rpc(
            "echat_send_friend_request",
            json!({
                "p_token": token,
                "p_target_user_id": target_user_id
            }),
        )
        .await
    }

    pub async fn respond_friend_request(
        &self,
        token: &str,
        friendship_id: Uuid,
        accept: bool,
    ) -> Result<FriendActionResponse> {
        self.rpc(
            "echat_respond_friend_request",
            json!({
                "p_token": token,
                "p_friendship_id": friendship_id,
                "p_accept": accept
            }),
        )
        .await
    }

    pub async fn remove_friend(&self, token: &str, friend_id: Uuid) -> Result<()> {
        let _: Value = self
            .rpc(
                "echat_remove_friend",
                json!({
                    "p_token": token,
                    "p_friend_id": friend_id
                }),
            )
            .await?;
        Ok(())
    }

    pub async fn get_messages(
        &self,
        token: &str,
        friend_id: Uuid,
        after_id: i64,
        limit: i32,
    ) -> Result<Vec<Message>> {
        self.rpc(
            "echat_get_messages",
            json!({
                "p_token": token,
                "p_friend_id": friend_id,
                "p_after_id": after_id,
                "p_limit": limit
            }),
        )
        .await
    }

    pub async fn get_messages_before(
        &self,
        token: &str,
        friend_id: Uuid,
        before_id: i64,
        limit: i32,
    ) -> Result<Vec<Message>> {
        self.rpc(
            "echat_get_messages",
            json!({
                "p_token": token,
                "p_friend_id": friend_id,
                "p_after_id": 0,
                "p_limit": limit,
                "p_before_id": before_id
            }),
        )
        .await
    }

    pub async fn send_message(
        &self,
        token: &str,
        friend_id: Uuid,
        content: &str,
        reply_to_id: Option<i64>,
    ) -> Result<Message> {
        self.send_message_with_attachments(token, friend_id, content, &[], reply_to_id)
            .await
    }

    pub async fn send_message_with_attachments(
        &self,
        token: &str,
        friend_id: Uuid,
        content: &str,
        attachment_ids: &[Uuid],
        reply_to_id: Option<i64>,
    ) -> Result<Message> {
        let mut obj = serde_json::Map::new();
        obj.insert("p_token".into(), json!(token));
        obj.insert("p_friend_id".into(), json!(friend_id));
        obj.insert("p_content".into(), json!(content));
        if !attachment_ids.is_empty() {
            obj.insert("p_attachment_ids".into(), json!(attachment_ids));
        }
        if let Some(rid) = reply_to_id {
            obj.insert("p_reply_to_id".into(), json!(rid));
        }
        self.rpc("echat_send_message", Value::Object(obj)).await
    }

    pub async fn join_room(&self, token: &str, room_id: i32) -> Result<JoinRoomResponse> {
        self.rpc(
            "echat_join_room",
            json!({
                "p_token": token,
                "p_room_id": room_id
            }),
        )
        .await
    }

    pub async fn leave_room(&self, token: &str, room_id: i32) -> Result<()> {
        let _: Value = self
            .rpc(
                "echat_leave_room",
                json!({
                    "p_token": token,
                    "p_room_id": room_id
                }),
            )
            .await?;
        Ok(())
    }

    pub async fn get_room_messages(
        &self,
        token: &str,
        room_id: i32,
        after_id: i64,
        limit: i32,
    ) -> Result<Vec<RoomMessage>> {
        self.rpc(
            "echat_get_room_messages",
            json!({
                "p_token": token,
                "p_room_id": room_id,
                "p_after_id": after_id,
                "p_limit": limit
            }),
        )
        .await
    }

    pub async fn get_room_messages_before(
        &self,
        token: &str,
        room_id: i32,
        before_id: i64,
        limit: i32,
    ) -> Result<Vec<RoomMessage>> {
        self.rpc(
            "echat_get_room_messages",
            json!({
                "p_token": token,
                "p_room_id": room_id,
                "p_after_id": 0,
                "p_limit": limit,
                "p_before_id": before_id
            }),
        )
        .await
    }

    pub async fn send_room_message(
        &self,
        token: &str,
        room_id: i32,
        content: &str,
        reply_to_id: Option<i64>,
    ) -> Result<RoomMessage> {
        self.send_room_message_with_attachments(token, room_id, content, &[], reply_to_id)
            .await
    }

    pub async fn send_room_message_with_attachments(
        &self,
        token: &str,
        room_id: i32,
        content: &str,
        attachment_ids: &[Uuid],
        reply_to_id: Option<i64>,
    ) -> Result<RoomMessage> {
        let mut obj = serde_json::Map::new();
        obj.insert("p_token".into(), json!(token));
        obj.insert("p_room_id".into(), json!(room_id));
        obj.insert("p_content".into(), json!(content));
        if !attachment_ids.is_empty() {
            obj.insert("p_attachment_ids".into(), json!(attachment_ids));
        }
        if let Some(rid) = reply_to_id {
            obj.insert("p_reply_to_id".into(), json!(rid));
        }
        self.rpc("echat_send_room_message", Value::Object(obj))
            .await
    }

    pub async fn get_room_members(&self, token: &str, room_id: i32) -> Result<Vec<RoomMemberItem>> {
        self.rpc(
            "echat_get_room_members",
            json!({
                "p_token": token,
                "p_room_id": room_id
            }),
        )
        .await
    }

    pub async fn create_private_room(
        &self,
        token: &str,
        name: &str,
        description: &str,
    ) -> Result<PrivateRoomActionResponse> {
        self.rpc(
            "echat_create_private_room",
            json!({
                "p_token": token,
                "p_name": name,
                "p_description": description
            }),
        )
        .await
    }

    pub async fn join_private_room(
        &self,
        token: &str,
        invite_code: &str,
    ) -> Result<PrivateRoomActionResponse> {
        self.rpc(
            "echat_join_private_room",
            json!({
                "p_token": token,
                "p_invite_code": invite_code
            }),
        )
        .await
    }

    pub async fn kick_room_member(
        &self,
        token: &str,
        room_id: i32,
        target_user_id: Uuid,
    ) -> Result<()> {
        let _: Value = self
            .rpc(
                "echat_room_kick_member",
                json!({
                    "p_token": token,
                    "p_room_id": room_id,
                    "p_target_user_id": target_user_id
                }),
            )
            .await?;
        Ok(())
    }

    pub async fn toggle_mute_room_member(
        &self,
        token: &str,
        room_id: i32,
        target_user_id: Uuid,
    ) -> Result<bool> {
        let val: Value = self
            .rpc(
                "echat_room_toggle_mute",
                json!({
                    "p_token": token,
                    "p_room_id": room_id,
                    "p_target_user_id": target_user_id
                }),
            )
            .await?;
        Ok(val.get("is_muted").and_then(Value::as_bool).unwrap_or(false))
    }

    pub async fn ban_room_member(
        &self,
        token: &str,
        room_id: i32,
        target_user_id: Uuid,
    ) -> Result<()> {
        let _: Value = self
            .rpc(
                "echat_room_ban_member",
                json!({
                    "p_token": token,
                    "p_room_id": room_id,
                    "p_target_user_id": target_user_id
                }),
            )
            .await?;
        Ok(())
    }

    pub async fn unban_room_member(
        &self,
        token: &str,
        room_id: i32,
        target_user_id: Uuid,
    ) -> Result<()> {
        let _: Value = self
            .rpc(
                "echat_room_unban_member",
                json!({
                    "p_token": token,
                    "p_room_id": room_id,
                    "p_target_user_id": target_user_id
                }),
            )
            .await?;
        Ok(())
    }

    pub async fn get_room_bans(&self, token: &str, room_id: i32) -> Result<Vec<RoomBanItem>> {
        self.rpc(
            "echat_get_room_bans",
            json!({
                "p_token": token,
                "p_room_id": room_id
            }),
        )
        .await
    }

    pub async fn set_room_announcement(
        &self,
        token: &str,
        room_id: i32,
        announcement: &str,
    ) -> Result<String> {
        let val: Value = self
            .rpc(
                "echat_room_set_announcement",
                json!({
                    "p_token": token,
                    "p_room_id": room_id,
                    "p_announcement": announcement
                }),
            )
            .await?;
        Ok(val
            .get("announcement")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string())
    }

    /// Upload an optimized preview + chunked original-quality bytes for one image.
    pub async fn upload_prepared_image<F>(
        &self,
        token: &str,
        img: &PreparedImage,
        mut on_chunk: F,
    ) -> Result<Uuid>
    where
        F: FnMut(usize, usize),
    {
        let total_chunks = img.total_chunks();
        let thumb_b64 = B64.encode(&img.thumb_bytes);

        let created: Value = self
            .rpc(
                "echat_create_attachment",
                json!({
                    "p_token": token,
                    "p_filename": img.filename,
                    "p_mime_type": img.mime_type,
                    "p_width": img.width as i32,
                    "p_height": img.height as i32,
                    "p_original_size": img.original_bytes.len() as i32,
                    "p_total_chunks": total_chunks as i32,
                    "p_thumb_b64": thumb_b64
                }),
            )
            .await?;

        let att_id_str = created
            .get("attachment_id")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("Missing attachment_id from server"))?;
        let att_id = Uuid::parse_str(att_id_str).context("Invalid attachment UUID")?;

        for (idx, chunk) in img.original_bytes.chunks(CHUNK_SIZE).enumerate() {
            let chunk_b64 = B64.encode(chunk);
            let _: Value = self
                .rpc(
                    "echat_upload_attachment_chunk",
                    json!({
                        "p_token": token,
                        "p_attachment_id": att_id,
                        "p_chunk_index": idx as i32,
                        "p_chunk_b64": chunk_b64
                    }),
                )
                .await?;
            on_chunk(idx + 1, total_chunks);
        }

        Ok(att_id)
    }

    /// Fetch the compact optimized JPEG preview for fast viewing inside the TUI.
    pub async fn get_attachment_thumb(&self, token: &str, attachment_id: Uuid) -> Result<Vec<u8>> {
        let val: Value = self
            .rpc(
                "echat_get_attachment_thumb",
                json!({
                    "p_token": token,
                    "p_attachment_id": attachment_id
                }),
            )
            .await?;
        let b64 = val
            .get("thumb_b64")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("Missing thumb_b64"))?;
        let clean: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
        B64.decode(clean)
            .context("Failed to decode thumbnail base64")
    }

    /// Download all binary chunks and reassemble the 100% lossless original-quality image file.
    pub async fn download_attachment_original<F>(
        &self,
        token: &str,
        attachment_id: Uuid,
        total_chunks: i32,
        mut on_chunk: F,
    ) -> Result<Vec<u8>>
    where
        F: FnMut(usize, usize),
    {
        let total = total_chunks.max(1) as usize;
        let mut full = Vec::new();
        for idx in 0..total {
            let val: Value = self
                .rpc(
                    "echat_get_attachment_chunk",
                    json!({
                        "p_token": token,
                        "p_attachment_id": attachment_id,
                        "p_chunk_index": idx as i32
                    }),
                )
                .await?;
            let b64 = val
                .get("chunk_b64")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("Missing chunk_b64 for chunk {idx}"))?;
            let clean: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
            let bytes = B64
                .decode(clean)
                .with_context(|| format!("Failed to decode chunk {idx}"))?;
            full.extend_from_slice(&bytes);
            on_chunk(idx + 1, total);
        }
        Ok(full)
    }

    /// Reserve quota (100 MB/user), upload document directly to Supabase Storage (`echat-files`),
    /// and finalize the attachment record.
    pub async fn upload_document_to_storage(
        &self,
        token: &str,
        file: &PreparedFile,
    ) -> Result<Uuid> {
        let reservation: StorageReservation = self
            .rpc(
                "echat_reserve_storage_file",
                json!({
                    "p_token": token,
                    "p_filename": file.filename,
                    "p_mime_type": file.mime_type,
                    "p_file_size": file.size_bytes as i32
                }),
            )
            .await?;

        let raw_bytes = std::fs::read(&file.path)
            .with_context(|| format!("Không đọc được file {}", file.path.display()))?;

        let storage_url = format!(
            "{}/storage/v1/object/{}/{}",
            self.base_url, reservation.storage_bucket, reservation.storage_path
        );

        let upload_http = Client::builder()
            .timeout(Duration::from_secs(180))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .context("Failed to initialize upload client")?;

        let mut req = upload_http
            .post(&storage_url)
            .header("apikey", &self.anon_key)
            .header("Content-Type", &file.mime_type)
            .header("x-upsert", "true");
        if !self.anon_key.starts_with("sb_") {
            req = req.header("Authorization", format!("Bearer {}", self.anon_key));
        }

        let resp = req
            .body(raw_bytes)
            .send()
            .await
            .context("Lỗi mạng khi tải file lên Storage")?;

        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let err_txt = resp.text().await.unwrap_or_default();
            return Err(anyhow!(
                "Storage từ chối tải file (HTTP {code}): {}",
                err_txt.chars().take(160).collect::<String>()
            ));
        }

        let _: Value = self
            .rpc(
                "echat_finalize_storage_file",
                json!({
                    "p_token": token,
                    "p_attachment_id": reservation.attachment_id
                }),
            )
            .await?;

        Ok(reservation.attachment_id)
    }

    /// Download a document from Supabase Storage (or fallback to DB chunks for images).
    pub async fn download_any_file(
        &self,
        token: &str,
        attachment_id: Uuid,
    ) -> Result<(String, Vec<u8>)> {
        let info: FileDownloadInfo = self
            .rpc(
                "echat_get_file_download",
                json!({
                    "p_token": token,
                    "p_attachment_id": attachment_id
                }),
            )
            .await?;

        if let (Some(bucket), Some(path)) = (info.storage_bucket, info.storage_path) {
            let url = format!("{}/storage/v1/object/{}/{}", self.base_url, bucket, path);
            let dl_http = Client::builder()
                .timeout(Duration::from_secs(180))
                .connect_timeout(Duration::from_secs(10))
                .build()
                .context("Failed to initialize download client")?;

            let mut req = dl_http.get(&url).header("apikey", &self.anon_key);
            if !self.anon_key.starts_with("sb_") {
                req = req.header("Authorization", format!("Bearer {}", self.anon_key));
            }
            let resp = req.send().await.context("Lỗi mạng khi tải file từ Storage")?;
            if !resp.status().is_success() {
                return Err(anyhow!(
                    "Không thể tải file từ Storage (HTTP {})",
                    resp.status().as_u16()
                ));
            }
            let bytes = resp.bytes().await.context("Lỗi đọc dữ liệu file")?.to_vec();
            Ok((info.filename, bytes))
        } else {
            let bytes = self
                .download_attachment_original(token, attachment_id, info.total_chunks, |_, _| {})
                .await?;
            Ok((info.filename, bytes))
        }
    }

    pub async fn set_typing(
        &self,
        token: &str,
        dm_peer_id: Option<Uuid>,
        room_id: Option<i32>,
        is_typing: bool,
    ) -> Result<()> {
        let _: Value = self
            .rpc(
                "echat_set_typing",
                json!({
                    "p_token": token,
                    "p_dm_peer_id": dm_peer_id,
                    "p_room_id": room_id,
                    "p_is_typing": is_typing
                }),
            )
            .await?;
        Ok(())
    }

    pub async fn edit_message(
        &self,
        token: &str,
        is_room: bool,
        message_id: i64,
        content: &str,
    ) -> Result<EditMessageResponse> {
        self.rpc(
            "echat_edit_message",
            json!({
                "p_token": token,
                "p_is_room": is_room,
                "p_message_id": message_id,
                "p_content": content
            }),
        )
        .await
    }

    pub async fn recall_message(
        &self,
        token: &str,
        is_room: bool,
        message_id: i64,
    ) -> Result<MessageActionResponse> {
        let res: MessageActionResponse = self
            .rpc(
                "echat_recall_message",
                json!({
                    "p_token": token,
                    "p_is_room": is_room,
                    "p_message_id": message_id
                }),
            )
            .await?;
        self.cleanup_storage_objects(&res.storage_objects).await;
        Ok(res)
    }

    pub async fn delete_message(
        &self,
        token: &str,
        is_room: bool,
        message_id: i64,
        for_everyone: bool,
    ) -> Result<MessageActionResponse> {
        let res: MessageActionResponse = self
            .rpc(
                "echat_delete_message",
                json!({
                    "p_token": token,
                    "p_is_room": is_room,
                    "p_message_id": message_id,
                    "p_for_everyone": for_everyone
                }),
            )
            .await?;
        self.cleanup_storage_objects(&res.storage_objects).await;
        Ok(res)
    }

    async fn cleanup_storage_objects(&self, objs: &[crate::models::StorageObjectRef]) {
        for obj in objs {
            let url = format!(
                "{}/storage/v1/object/{}/{}",
                self.base_url, obj.storage_bucket, obj.storage_path
            );
            let mut req = self.http.delete(&url).header("apikey", &self.anon_key);
            if !self.anon_key.starts_with("sb_") {
                req = req.header("Authorization", format!("Bearer {}", self.anon_key));
            }
            let _ = req.send().await;
        }
    }

    pub async fn list_my_files(&self, token: &str) -> Result<MyFilesOverview> {
        self.rpc("echat_list_my_files", json!({ "p_token": token }))
            .await
    }

    /// Delete user's uploaded file from Postgres (immediately frees 100 MB quota)
    /// and unlink the physical object from Supabase Storage.
    pub async fn delete_my_file(
        &self,
        token: &str,
        attachment_id: Uuid,
    ) -> Result<DeleteFileResponse> {
        let res: DeleteFileResponse = self
            .rpc(
                "echat_delete_my_file",
                json!({
                    "p_token": token,
                    "p_attachment_id": attachment_id
                }),
            )
            .await?;

        if let (Some(bucket), Some(path)) = (&res.storage_bucket, &res.storage_path) {
            let url = format!("{}/storage/v1/object/{}/{}", self.base_url, bucket, path);
            let mut req = self.http.delete(&url).header("apikey", &self.anon_key);
            if !self.anon_key.starts_with("sb_") {
                req = req.header("Authorization", format!("Bearer {}", self.anon_key));
            }
            let _ = req.send().await;
        }

        Ok(res)
    }

    // ========================================================================
    // Social Net (Menu #4) RPCs
    // ========================================================================

    pub async fn social_get_posts(
        &self,
        token: &str,
        before_id: Option<i64>,
        limit: i32,
        sort: &str,
        author_only: bool,
        offset: i32,
    ) -> Result<Vec<SocialPost>> {
        let mut obj = serde_json::Map::new();
        obj.insert("p_token".into(), json!(token));
        obj.insert("p_limit".into(), json!(limit));
        obj.insert("p_sort".into(), json!(sort));
        obj.insert("p_author_only".into(), json!(author_only));
        obj.insert("p_offset".into(), json!(offset));
        if let Some(bid) = before_id {
            obj.insert("p_before_id".into(), json!(bid));
        }
        self.rpc("echat_social_get_posts", Value::Object(obj)).await
    }

    pub async fn social_create_post(
        &self,
        token: &str,
        content: &str,
        attachment_ids: &[Uuid],
    ) -> Result<SocialPost> {
        let mut obj = serde_json::Map::new();
        obj.insert("p_token".into(), json!(token));
        obj.insert("p_content".into(), json!(content));
        if !attachment_ids.is_empty() {
            obj.insert("p_attachment_ids".into(), json!(attachment_ids));
        }
        self.rpc("echat_social_create_post", Value::Object(obj))
            .await
    }

    pub async fn social_delete_post(&self, token: &str, post_id: i64) -> Result<()> {
        let _: Value = self
            .rpc(
                "echat_social_delete_post",
                json!({
                    "p_token": token,
                    "p_post_id": post_id
                }),
            )
            .await?;
        Ok(())
    }

    pub async fn social_vote_post(
        &self,
        token: &str,
        post_id: i64,
        vote: i8,
    ) -> Result<SocialVotePostResponse> {
        self.rpc(
            "echat_social_vote_post",
            json!({
                "p_token": token,
                "p_post_id": post_id,
                "p_vote": vote
            }),
        )
        .await
    }

    pub async fn social_get_comments(
        &self,
        token: &str,
        post_id: i64,
    ) -> Result<Vec<SocialComment>> {
        self.rpc(
            "echat_social_get_comments",
            json!({
                "p_token": token,
                "p_post_id": post_id
            }),
        )
        .await
    }

    pub async fn social_create_comment(
        &self,
        token: &str,
        post_id: i64,
        content: &str,
        parent_id: Option<i64>,
    ) -> Result<SocialCreateCommentResponse> {
        let mut obj = serde_json::Map::new();
        obj.insert("p_token".into(), json!(token));
        obj.insert("p_post_id".into(), json!(post_id));
        obj.insert("p_content".into(), json!(content));
        if let Some(pid) = parent_id {
            obj.insert("p_parent_id".into(), json!(pid));
        }
        self.rpc("echat_social_create_comment", Value::Object(obj))
            .await
    }

    pub async fn social_delete_comment(
        &self,
        token: &str,
        comment_id: i64,
    ) -> Result<SocialDeleteCommentResponse> {
        self.rpc(
            "echat_social_delete_comment",
            json!({
                "p_token": token,
                "p_comment_id": comment_id
            }),
        )
        .await
    }

    pub async fn social_vote_comment(
        &self,
        token: &str,
        comment_id: i64,
        vote: i8,
    ) -> Result<SocialVoteCommentResponse> {
        self.rpc(
            "echat_social_vote_comment",
            json!({
                "p_token": token,
                "p_comment_id": comment_id,
                "p_vote": vote
            }),
        )
        .await
    }
}
