use anyhow::{anyhow, Context, Result};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
#[cfg(not(target_os = "android"))]
use reqwest::Client;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
#[cfg(not(target_os = "android"))]
use std::time::Duration;
use uuid::Uuid;

use crate::crypto;
use crate::media::{PreparedImage, CHUNK_SIZE, MAX_DOC_BYTES};
use crate::models::{
    AuthSession, DeleteFileResponse, EditMessageResponse, FileDownloadInfo, FriendActionResponse,
    JoinRoomResponse, Message, MessageActionResponse, MyFilesOverview, Overview,
    PrivateRoomActionResponse, RoomBanItem, RoomMemberItem, RoomMessage, SearchUserItem,
    StorageReservation, UserIdentity,
};

#[derive(Debug, Clone)]
pub struct SupabaseClient {
    #[cfg(not(target_os = "android"))]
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

#[cfg(target_os = "android")]
mod android_http {
    use anyhow::{anyhow, Result};
    use jni::objects::{GlobalRef, JByteArray, JClass, JObject, JValue};
    use jni::JavaVM;
    use std::mem::ManuallyDrop;
    use std::sync::OnceLock;

    static NATIVE_HTTP_CLASS: OnceLock<GlobalRef> = OnceLock::new();

    pub fn execute_sync(
        method: String,
        url: String,
        headers: Vec<(String, String)>,
        body: Option<Vec<u8>>,
        timeout_ms: i32,
    ) -> Result<(u16, Vec<u8>)> {
        let ctx = ndk_context::android_context();
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }
            .map_err(|e| anyhow!("JNI JavaVM error: {e}"))?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|e| anyhow!("JNI attach thread error: {e}"))?;

        let cls_global = if let Some(cached) = NATIVE_HTTP_CLASS.get() {
            cached
        } else {
            let context_obj = ManuallyDrop::new(unsafe { JObject::from_raw(ctx.context().cast()) });
            let class_loader = env
                .call_method(&*context_obj, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
                .map_err(|e| {
                    let _ = env.exception_clear();
                    anyhow!("JNI getClassLoader error: {e}")
                })?
                .l()
                .map_err(|e| anyhow!("JNI classLoader cast error: {e}"))?;
            let cls_name = env
                .new_string("com.echat.mobile.NativeHttp")
                .map_err(|e| anyhow!("JNI new_string error: {e}"))?;
            let cls_obj = env
                .call_method(
                    &class_loader,
                    "loadClass",
                    "(Ljava/lang/String;)Ljava/lang/Class;",
                    &[JValue::Object(&cls_name)],
                )
                .map_err(|e| {
                    let _ = env.exception_clear();
                    anyhow!("JNI loadClass(NativeHttp) error: {e}")
                })?
                .l()
                .map_err(|e| anyhow!("JNI cls_obj cast error: {e}"))?;
            let global = env
                .new_global_ref(cls_obj)
                .map_err(|e| anyhow!("JNI new_global_ref error: {e}"))?;
            let _ = NATIVE_HTTP_CLASS.set(global);
            NATIVE_HTTP_CLASS
                .get()
                .ok_or_else(|| anyhow!("Failed to cache NativeHttp class"))?
        };

        let cls_local = env
            .new_local_ref(cls_global.as_obj())
            .map_err(|e| anyhow!("JNI new_local_ref error: {e}"))?;
        let cls = JClass::from(cls_local);

        let j_method = env
            .new_string(&method)
            .map_err(|e| anyhow!("JNI method string error: {e}"))?;
        let j_url = env
            .new_string(&url)
            .map_err(|e| anyhow!("JNI url string error: {e}"))?;
        let packed_headers = headers
            .into_iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join("\n");
        let j_headers = env
            .new_string(&packed_headers)
            .map_err(|e| anyhow!("JNI headers string error: {e}"))?;

        let j_body_obj: JObject = match body {
            Some(ref b) => {
                let arr = env
                    .byte_array_from_slice(b)
                    .map_err(|e| anyhow!("JNI body byte_array error: {e}"))?;
                JObject::from(arr)
            }
            None => JObject::null(),
        };

        let ret_val = env.call_static_method(
            &cls,
            "execute",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;[BI)[B",
            &[
                JValue::Object(&j_method),
                JValue::Object(&j_url),
                JValue::Object(&j_headers),
                JValue::Object(&j_body_obj),
                JValue::Int(timeout_ms),
            ],
        );

        let ret_obj = match ret_val {
            Ok(v) => v
                .l()
                .map_err(|e| anyhow!("JNI execute return cast error: {e}"))?,
            Err(e) => {
                if env.exception_check().unwrap_or(false) {
                    let _ = env.exception_describe();
                    let _ = env.exception_clear();
                }
                return Err(anyhow!("JNI NativeHttp.execute failed: {e}"));
            }
        };

        let j_arr = JByteArray::from(ret_obj);
        let raw = env
            .convert_byte_array(j_arr)
            .map_err(|e| anyhow!("JNI convert_byte_array error: {e}"))?;

        if raw.is_empty() {
            return Err(anyhow!("NativeHttp trả về phản hồi rỗng"));
        }
        if raw[0] == 1 && raw.len() >= 3 {
            let status = u16::from_be_bytes([raw[1], raw[2]]);
            Ok((status, raw[3..].to_vec()))
        } else if raw[0] == 0 {
            let err_msg = String::from_utf8_lossy(&raw[1..]).to_string();
            Err(anyhow!("{err_msg}"))
        } else {
            Err(anyhow!("NativeHttp phản hồi sai định dạng"))
        }
    }
}

impl SupabaseClient {
    pub fn new(base_url: String, anon_key: String) -> Result<Self> {
        #[cfg(not(target_os = "android"))]
        let http = Client::builder()
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(10))
            .user_agent("EChat-Mobile/0.11.0")
            .build()
            .context("Failed to initialize HTTP client")?;

        Ok(Self {
            #[cfg(not(target_os = "android"))]
            http,
            base_url: base_url.trim().trim_end_matches('/').to_string(),
            anon_key: anon_key.trim().to_string(),
        })
    }

    fn auth_headers(&self) -> Vec<(String, String)> {
        let mut headers = vec![("apikey".to_string(), self.anon_key.clone())];
        if !self.anon_key.starts_with("sb_") {
            headers.push((
                "Authorization".to_string(),
                format!("Bearer {}", self.anon_key),
            ));
        }
        headers
    }

    async fn send_http(
        &self,
        method: &str,
        url: &str,
        headers: Vec<(String, String)>,
        body: Option<Vec<u8>>,
        timeout_ms: i32,
    ) -> Result<(u16, Vec<u8>)> {
        #[cfg(target_os = "android")]
        {
            let m = method.to_string();
            let u = url.to_string();
            tokio::task::spawn_blocking(move || {
                android_http::execute_sync(m, u, headers, body, timeout_ms)
            })
            .await
            .context("HTTP worker task failed")?
        }

        #[cfg(not(target_os = "android"))]
        {
            let req_method = reqwest::Method::from_bytes(method.as_bytes())
                .context("Invalid HTTP method")?;
            let client = if timeout_ms > 20_000 {
                Client::builder()
                    .timeout(Duration::from_millis(timeout_ms as u64))
                    .connect_timeout(Duration::from_secs(12))
                    .user_agent("EChat-Mobile/0.11.0")
                    .build()
                    .context("Failed to initialize HTTP client")?
            } else {
                self.http.clone()
            };

            let mut req = client.request(req_method, url);
            for (k, v) in headers {
                req = req.header(k, v);
            }
            if let Some(b) = body {
                req = req.body(b);
            }
            let resp = req.send().await.map_err(|e| {
                let mut detail = e.to_string();
                let mut src = std::error::Error::source(&e);
                while let Some(s) = src {
                    detail.push_str(" -> ");
                    detail.push_str(&s.to_string());
                    src = s.source();
                }
                anyhow!("{detail}")
            })?;
            let status = resp.status().as_u16();
            let bytes = resp.bytes().await.context("Lỗi đọc dữ liệu phản hồi")?.to_vec();
            Ok((status, bytes))
        }
    }

    async fn rpc<T: DeserializeOwned>(&self, fn_name: &str, payload: Value) -> Result<T> {
        let url = format!("{}/rest/v1/rpc/{}", self.base_url, fn_name);
        let mut headers = self.auth_headers();
        headers.push(("Content-Type".to_string(), "application/json".to_string()));
        let body = serde_json::to_vec(&payload).context("Failed to serialize RPC payload")?;

        let (status, resp_bytes) = self
            .send_http("POST", &url, headers, Some(body), 25_000)
            .await
            .map_err(|e| anyhow!("Lỗi mạng khi gọi {fn_name}: {e}"))?;

        let body_text = String::from_utf8_lossy(&resp_bytes).to_string();

        if !(200..300).contains(&status) {
            if let Ok(err) = serde_json::from_str::<SupabaseErrorBody>(&body_text) {
                if let Some(msg) = err.message {
                    if msg.contains("Could not find the function") {
                        return Err(anyhow!(
                            "Chưa cài đặt schema Supabase. Hãy chạy supabase/schema.sql trong SQL Editor."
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
            if status == 404 {
                return Err(anyhow!("Không tìm thấy RPC {fn_name} (404)."));
            }
            return Err(anyhow!(
                "Supabase HTTP {} ({})",
                status,
                body_text.chars().take(160).collect::<String>()
            ));
        }

        serde_json::from_str::<T>(&body_text)
            .with_context(|| format!("Lỗi đọc phản hồi từ {fn_name}"))
    }

    pub async fn ping(&self) -> Result<()> {
        let val: Value = self.rpc("echat_ping", json!({})).await?;
        if val.get("ok").and_then(Value::as_bool) == Some(true) {
            Ok(())
        } else {
            Err(anyhow!("Phản hồi echat_ping không hợp lệ"))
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
            .context("Không thể đọc dữ liệu đăng nhập")?;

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
        before_id: Option<i64>,
        limit: i32,
    ) -> Result<Vec<Message>> {
        let mut obj = serde_json::Map::new();
        obj.insert("p_token".into(), json!(token));
        obj.insert("p_friend_id".into(), json!(friend_id));
        obj.insert(
            "p_after_id".into(),
            json!(if before_id.is_some() { 0 } else { after_id }),
        );
        obj.insert("p_limit".into(), json!(limit));
        if let Some(bid) = before_id {
            obj.insert("p_before_id".into(), json!(bid));
        }
        self.rpc("echat_get_messages", Value::Object(obj)).await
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
        before_id: Option<i64>,
        limit: i32,
    ) -> Result<Vec<RoomMessage>> {
        let mut obj = serde_json::Map::new();
        obj.insert("p_token".into(), json!(token));
        obj.insert("p_room_id".into(), json!(room_id));
        obj.insert(
            "p_after_id".into(),
            json!(if before_id.is_some() { 0 } else { after_id }),
        );
        obj.insert("p_limit".into(), json!(limit));
        if let Some(bid) = before_id {
            obj.insert("p_before_id".into(), json!(bid));
        }
        self.rpc("echat_get_room_messages", Value::Object(obj))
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

    pub async fn upload_prepared_image(&self, token: &str, img: &PreparedImage) -> Result<Uuid> {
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
        }

        Ok(att_id)
    }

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

    pub async fn download_attachment_original(
        &self,
        token: &str,
        attachment_id: Uuid,
        total_chunks: i32,
    ) -> Result<Vec<u8>> {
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
        }
        Ok(full)
    }

    pub async fn upload_document_bytes_to_storage(
        &self,
        token: &str,
        filename: &str,
        mime_type: &str,
        raw_bytes: Vec<u8>,
    ) -> Result<Uuid> {
        if raw_bytes.is_empty() {
            return Err(anyhow!("File rỗng (0 B)"));
        }
        if raw_bytes.len() > MAX_DOC_BYTES {
            return Err(anyhow!("File vượt quá giới hạn 50 MB"));
        }

        let reservation: StorageReservation = self
            .rpc(
                "echat_reserve_storage_file",
                json!({
                    "p_token": token,
                    "p_filename": filename,
                    "p_mime_type": mime_type,
                    "p_file_size": raw_bytes.len() as i32
                }),
            )
            .await?;

        let storage_url = format!(
            "{}/storage/v1/object/{}/{}",
            self.base_url, reservation.storage_bucket, reservation.storage_path
        );

        let mut headers = self.auth_headers();
        headers.push(("Content-Type".to_string(), mime_type.to_string()));
        headers.push(("x-upsert".to_string(), "true".to_string()));

        let (status, resp_bytes) = self
            .send_http("POST", &storage_url, headers, Some(raw_bytes), 180_000)
            .await
            .map_err(|e| anyhow!("Lỗi mạng khi tải file lên Storage: {e}"))?;

        if !(200..300).contains(&status) {
            let err_txt = String::from_utf8_lossy(&resp_bytes);
            return Err(anyhow!(
                "Storage từ chối tải file (HTTP {status}): {}",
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

    pub async fn download_any_file(
        &self,
        token: &str,
        attachment_id: Uuid,
    ) -> Result<(String, String, Vec<u8>)> {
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
            let headers = self.auth_headers();
            let (status, bytes) = self
                .send_http("GET", &url, headers, None, 180_000)
                .await
                .map_err(|e| anyhow!("Lỗi mạng khi tải file từ Storage: {e}"))?;
            if !(200..300).contains(&status) {
                return Err(anyhow!("Không thể tải file từ Storage (HTTP {status})"));
            }
            Ok((info.filename, info.mime_type, bytes))
        } else {
            let bytes = self
                .download_attachment_original(token, attachment_id, info.total_chunks)
                .await?;
            Ok((info.filename, info.mime_type, bytes))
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
            let _ = self
                .send_http("DELETE", &url, self.auth_headers(), None, 20_000)
                .await;
        }
    }

    pub async fn list_my_files(&self, token: &str) -> Result<MyFilesOverview> {
        self.rpc("echat_list_my_files", json!({ "p_token": token }))
            .await
    }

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
            let _ = self
                .send_http("DELETE", &url, self.auth_headers(), None, 20_000)
                .await;
        }

        Ok(res)
    }
}
