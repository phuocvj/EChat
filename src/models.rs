use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use uuid::Uuid;

fn null_to_false<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(Option::<bool>::deserialize(d)?.unwrap_or(false))
}

fn null_to_empty<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthSession {
    pub user_id: Uuid,
    pub username: String,
    pub token: String,
    #[serde(default)]
    pub e2ee_public_key: Option<String>,
    #[serde(default)]
    pub e2ee_encrypted_private_key: Option<String>,
    #[serde(default)]
    pub e2ee_key_salt: Option<String>,
    #[serde(skip)]
    pub e2ee_private_key: Option<[u8; 32]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserIdentity {
    pub user_id: Uuid,
    pub username: String,
    #[serde(default)]
    pub e2ee_public_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FriendSummary {
    pub user_id: Uuid,
    pub username: String,
    pub is_online: bool,
    pub last_seen_at: DateTime<Utc>,
    pub unread_count: i64,
    pub last_message: Option<String>,
    pub last_message_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub public_key: Option<String>,
    #[serde(default)]
    pub peer_last_read_id: i64,
    #[serde(default, deserialize_with = "null_to_false")]
    pub is_typing: bool,
    #[serde(default)]
    pub chat_rev: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FriendRequestItem {
    pub friendship_id: Uuid,
    pub user_id: Uuid,
    pub username: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommunityRoomSummary {
    pub id: i32,
    pub name: String,
    pub description: String,
    pub max_members: i32,
    pub member_count: i32,
    pub online_count: i32,
    pub is_joined: bool,
    #[serde(default, deserialize_with = "null_to_false")]
    pub is_private: bool,
    #[serde(default)]
    pub invite_code: Option<String>,
    #[serde(default, deserialize_with = "null_to_false")]
    pub is_owner: bool,
    #[serde(default, deserialize_with = "null_to_false")]
    pub is_muted: bool,
    #[serde(default, deserialize_with = "null_to_empty")]
    pub announcement: String,
    pub unread_count: i64,
    pub last_message: Option<String>,
    pub last_sender: Option<String>,
    pub last_message_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub room_key_seed: Option<String>,
    #[serde(default)]
    pub peer_last_read_id: i64,
    #[serde(default)]
    pub typing_users: Vec<String>,
    #[serde(default)]
    pub chat_rev: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachmentMeta {
    pub id: Uuid,
    #[serde(default = "default_kind_image")]
    pub kind: String,
    pub filename: String,
    pub mime_type: String,
    #[serde(default)]
    pub width: i32,
    #[serde(default)]
    pub height: i32,
    #[serde(default)]
    pub original_size: i32,
    #[serde(default)]
    pub thumb_size: i32,
    #[serde(default = "default_one")]
    pub total_chunks: i32,
    #[serde(default)]
    pub storage_bucket: Option<String>,
    #[serde(default)]
    pub storage_path: Option<String>,
}

impl AttachmentMeta {
    pub fn is_image(&self) -> bool {
        self.kind != "file"
    }
}

fn default_kind_image() -> String {
    "image".to_string()
}

fn default_one() -> i32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageReservation {
    pub attachment_id: Uuid,
    pub storage_bucket: String,
    pub storage_path: String,
    pub used_bytes: i64,
    pub quota_bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileDownloadInfo {
    pub id: Uuid,
    #[serde(default = "default_kind_image")]
    pub kind: String,
    pub filename: String,
    pub mime_type: String,
    pub original_size: i32,
    #[serde(default)]
    pub storage_bucket: Option<String>,
    #[serde(default)]
    pub storage_path: Option<String>,
    #[serde(default)]
    pub total_chunks: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MyUploadedFile {
    pub id: Uuid,
    #[serde(default = "default_kind_image")]
    pub kind: String,
    pub filename: String,
    pub mime_type: String,
    pub original_size: i32,
    #[serde(default)]
    pub storage_bucket: Option<String>,
    #[serde(default)]
    pub storage_path: Option<String>,
    #[serde(default)]
    pub total_chunks: i32,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub context_label: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MyFilesOverview {
    pub used_bytes: i64,
    pub quota_bytes: i64,
    #[serde(default)]
    pub files: Vec<MyUploadedFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteFileResponse {
    pub ok: bool,
    pub filename: String,
    pub freed_bytes: i64,
    #[serde(default)]
    pub storage_bucket: Option<String>,
    #[serde(default)]
    pub storage_path: Option<String>,
    pub used_bytes: i64,
    pub quota_bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomMessage {
    #[serde(skip)]
    pub effect: crate::effects::Effect,
    pub id: i64,
    pub room_id: i32,
    pub sender_id: Uuid,
    pub sender_username: String,
    pub content: String,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub edited_at: Option<DateTime<Utc>>,
    #[serde(default, deserialize_with = "null_to_false")]
    pub is_recalled: bool,
    #[serde(default)]
    pub reply_to_id: Option<i64>,
    #[serde(default)]
    pub reply_to_sender_id: Option<Uuid>,
    #[serde(default)]
    pub reply_to_sender_username: Option<String>,
    #[serde(default)]
    pub reply_to_content: Option<String>,
    #[serde(default, deserialize_with = "null_to_false")]
    pub reply_to_recalled: bool,
    #[serde(default, deserialize_with = "null_to_false")]
    pub reply_to_has_attachments: bool,
    #[serde(default)]
    pub attachments: Vec<AttachmentMeta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomMemberItem {
    pub user_id: Uuid,
    pub username: String,
    pub is_online: bool,
    pub is_self: bool,
    #[serde(default, deserialize_with = "null_to_false")]
    pub is_owner: bool,
    #[serde(default, deserialize_with = "null_to_false")]
    pub is_muted: bool,
    pub relation: String,
    pub joined_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomBanItem {
    pub user_id: Uuid,
    pub username: String,
    pub banned_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoinRoomResponse {
    pub status: String,
    pub room_id: i32,
    pub member_count: i32,
    pub max_members: i32,
    #[serde(default)]
    pub room_key_seed: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrivateRoomActionResponse {
    pub room_id: i32,
    pub name: String,
    pub invite_code: String,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub member_count: Option<i32>,
    #[serde(default)]
    pub max_members: Option<i32>,
    #[serde(default)]
    pub room_key_seed: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Overview {
    pub friends: Vec<FriendSummary>,
    pub incoming_requests: Vec<FriendRequestItem>,
    pub outgoing_requests: Vec<FriendRequestItem>,
    #[serde(default)]
    pub rooms: Vec<CommunityRoomSummary>,
    #[serde(default)]
    pub private_rooms: Vec<CommunityRoomSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserRelation {
    None,
    Friends,
    Outgoing,
    Incoming,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchUserItem {
    pub user_id: Uuid,
    pub username: String,
    pub is_online: bool,
    pub friendship_id: Option<Uuid>,
    pub relation: UserRelation,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    #[serde(skip)]
    pub effect: crate::effects::Effect,
    pub id: i64,
    pub sender_id: Uuid,
    pub receiver_id: Uuid,
    pub content: String,
    pub created_at: DateTime<Utc>,
    pub read_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub edited_at: Option<DateTime<Utc>>,
    #[serde(default, deserialize_with = "null_to_false")]
    pub is_recalled: bool,
    #[serde(default)]
    pub reply_to_id: Option<i64>,
    #[serde(default)]
    pub reply_to_sender_id: Option<Uuid>,
    #[serde(default)]
    pub reply_to_sender_username: Option<String>,
    #[serde(default)]
    pub reply_to_content: Option<String>,
    #[serde(default, deserialize_with = "null_to_false")]
    pub reply_to_recalled: bool,
    #[serde(default, deserialize_with = "null_to_false")]
    pub reply_to_has_attachments: bool,
    #[serde(default)]
    pub attachments: Vec<AttachmentMeta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageObjectRef {
    pub storage_bucket: String,
    pub storage_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageActionResponse {
    #[serde(default)]
    pub ok: bool,
    pub message_id: i64,
    #[serde(default)]
    pub for_everyone: bool,
    #[serde(default)]
    pub storage_objects: Vec<StorageObjectRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EditMessageResponse {
    #[serde(default)]
    pub ok: bool,
    pub message_id: i64,
    pub edited_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FriendActionResponse {
    pub status: String,
    pub friendship_id: Option<Uuid>,
}

// ============================================================================
// Social Net (Menu #4): Posts, 3-Level Nested Comments & UpVote/DownVote
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialPost {
    pub id: i64,
    pub author_id: Uuid,
    pub author_username: String,
    #[serde(default, deserialize_with = "null_to_empty")]
    pub content: String,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub updated_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub upvotes: i32,
    #[serde(default)]
    pub downvotes: i32,
    #[serde(default)]
    pub score: i32,
    #[serde(default)]
    pub my_vote: i8,
    #[serde(default)]
    pub comment_count: i32,
    #[serde(default)]
    pub attachments: Vec<AttachmentMeta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialComment {
    pub id: i64,
    pub post_id: i64,
    pub author_id: Uuid,
    pub author_username: String,
    #[serde(default)]
    pub parent_id: Option<i64>,
    #[serde(default)]
    pub root_id: Option<i64>,
    #[serde(default = "default_depth_one")]
    pub depth: u8,
    pub content: String,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub updated_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub upvotes: i32,
    #[serde(default)]
    pub downvotes: i32,
    #[serde(default)]
    pub score: i32,
    #[serde(default)]
    pub my_vote: i8,
}

fn default_depth_one() -> u8 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialVotePostResponse {
    pub post_id: i64,
    pub upvotes: i32,
    pub downvotes: i32,
    pub score: i32,
    pub my_vote: i8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialVoteCommentResponse {
    pub post_id: i64,
    pub comment_id: i64,
    pub upvotes: i32,
    pub downvotes: i32,
    pub score: i32,
    pub my_vote: i8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialCreateCommentResponse {
    pub comment: SocialComment,
    pub post_comment_count: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialDeleteCommentResponse {
    #[serde(default)]
    pub ok: bool,
    pub post_id: i64,
    pub comment_id: i64,
    pub post_comment_count: i32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overview_handles_null_is_owner_and_announcement() {
        let json = r#"{
            "friends": [],
            "incoming_requests": [],
            "outgoing_requests": [],
            "rooms": [{
                "id": 1,
                "name": "Máy chủ 1",
                "description": "Test",
                "max_members": 500,
                "member_count": 0,
                "online_count": 0,
                "is_joined": false,
                "is_private": false,
                "invite_code": null,
                "is_owner": null,
                "is_muted": null,
                "announcement": null,
                "unread_count": 0,
                "last_message": null,
                "last_sender": null,
                "last_message_at": null
            }],
            "private_rooms": []
        }"#;
        let ov: Overview = serde_json::from_str(json).expect("must deserialize with null bools");
        assert_eq!(ov.rooms.len(), 1);
        assert!(!ov.rooms[0].is_owner);
        assert!(!ov.rooms[0].is_muted);
        assert_eq!(ov.rooms[0].announcement, "");
    }
}
