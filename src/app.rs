use crate::effects::Effect;
use chrono::{DateTime, Utc};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use ratatui::text::Line;
use ratatui_image::picker::{Picker, ProtocolType};
use ratatui_image::protocol::{Protocol, StatefulProtocol};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::clipboard::{self, ClipboardContent};
use crate::config::{
    clear_session_token, load_settings, save_config, save_session, save_settings, AppConfig,
    SavedSession, UserSettings,
};
use crate::crypto;
use crate::input::TextInput;
use crate::media::{
    self, PreparedFile, PreparedImage, MAX_FILES_PER_SEND, MAX_IMAGES_PER_SEND,
};
use crate::models::{
    AttachmentMeta, AuthSession, CommunityRoomSummary, FriendRequestItem, FriendSummary,
    JoinRoomResponse, Message, MyFilesOverview, Overview, PrivateRoomActionResponse, RoomBanItem,
    RoomMemberItem, RoomMessage, SearchUserItem, SocialComment, SocialCreateCommentResponse,
    SocialDeleteCommentResponse, SocialPost, SocialVoteCommentResponse, SocialVotePostResponse,
    UserRelation,
};
use crate::notify::{self, Notifier};
use crate::social::{SocialFeedFilter, SocialState, SOCIAL_PAGE_SIZE};
use crate::supabase::SupabaseClient;
use crate::theme::Theme;
use crate::ui::chat::ChatLayoutCache;
use crate::updater::{self, ReleaseInfo, CURRENT_VERSION};

pub const HISTORY_PAGE_SIZE: i32 = 60;

#[derive(Debug, Clone)]
pub enum UpdateState {
    Idle,
    Checking,
    Available(ReleaseInfo),
    Downloading {
        release: ReleaseInfo,
        downloaded: u64,
        total: u64,
    },
    Installed {
        version: String,
        exe_path: PathBuf,
    },
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    Setup,
    Auth,
    Chat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupField {
    Url,
    AnonKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMode {
    Login,
    Register,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthField {
    Username,
    Password,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatFocus {
    Sidebar,
    Composer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarTab {
    Friends,
    Rooms,
    Private,
    Social,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MembersTab {
    Members,
    Banned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateRoomField {
    Name,
    Description,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestsTab {
    Incoming,
    Outgoing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmAction {
    RemoveFriend { user_id: Uuid, username: String },
    LeaveRoom { room_id: i32, name: String },
    DeleteSocialPost { post_id: i64 },
    DeleteSocialComment { post_id: i64, comment_id: i64 },
    Logout,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Overlay {
    None,
    Search,
    Requests,
    RoomMembers,
    CreatePrivateRoom,
    JoinPrivateRoom,
    SetAnnouncement,
    SendImages,
    ImageViewer,
    SendFiles,
    MyFiles,
    Settings,
    Confirm(ConfirmAction),
    DeleteMessage,
    Effects(usize),
    SocialMenu(usize),
    Help,
}

#[derive(Debug, Clone)]
pub struct MessageActionTarget {
    pub message_id: i64,
    pub is_room: bool,
    pub friend_id: Option<Uuid>,
    pub room_id: Option<i32>,
    pub preview: String,
    pub full_content: String,
}

#[derive(Debug, Clone)]
pub struct ViewerImageItem {
    pub meta: AttachmentMeta,
    pub sender_label: String,
    pub created_at: DateTime<Utc>,
    pub batch_id: i64,
    pub batch_pos: usize,
    pub batch_total: usize,
}

#[derive(Debug, Clone)]
pub struct ReplyTarget {
    pub message_id: i64,
    pub sender_label: String,
    pub preview: String,
}

#[derive(Debug, Clone)]
pub struct StatusNotice {
    pub text: String,
    pub is_error: bool,
    pub expires_at: Instant,
}

#[derive(Debug, Clone, Default)]
pub struct Hitboxes {
    pub sidebar_area: Rect,
    pub tab_friends: Rect,
    pub tab_rooms: Rect,
    pub tab_private: Rect,
    pub tab_social: Rect,
    pub sidebar_friends_area: Rect,
    pub btn_search: Rect,
    pub btn_requests: Rect,
    pub btn_create_private: Rect,
    pub btn_join_private: Rect,
    pub btn_join_room: Rect,
    pub btn_pick_images: Rect,
    pub btn_pick_files: Rect,
    pub btn_effects: Rect,
    pub effect_rows: Vec<(Rect, Effect)>,
    pub btn_paste_clipboard: Rect,
    pub chat_messages_area: Rect,
    pub chat_messages_inner: Rect,
    pub chat_jump_bottom_btn: Rect,
    pub chat_composer_area: Rect,
    pub chat_image_hitboxes: Vec<(Rect, Uuid)>,
    pub chat_file_hitboxes: Vec<(Rect, Uuid)>,
    pub chat_msg_hitboxes: Vec<(Rect, String)>,
    pub chat_msg_reply_hitboxes: Vec<(Rect, ReplyTarget)>,
    pub chat_edit_hitboxes: Vec<(Rect, MessageActionTarget)>,
    pub chat_recall_hitboxes: Vec<(Rect, MessageActionTarget)>,
    pub chat_delete_hitboxes: Vec<(Rect, MessageActionTarget)>,
    pub btn_cancel_reply: Rect,
    pub delete_btn_for_me: Rect,
    pub delete_btn_for_all: Rect,
    pub delete_btn_cancel: Rect,
    pub my_files_list_area: Rect,
    pub my_files_btn_download: Rect,
    pub my_files_btn_open: Rect,
    pub my_files_btn_delete: Rect,
    pub my_files_btn_refresh: Rect,
    pub viewer_preview_area: Rect,
    pub viewer_btn_prev: Rect,
    pub viewer_btn_next: Rect,
    pub viewer_btn_zoom_in: Rect,
    pub viewer_btn_zoom_out: Rect,
    pub viewer_btn_hd: Rect,
    pub viewer_btn_download: Rect,
    pub auth_tab_login: Rect,
    pub auth_tab_register: Rect,
    pub auth_user_field: Rect,
    pub auth_pass_field: Rect,
    pub auth_submit_btn: Rect,
    pub auth_config_btn: Rect,
    pub setup_url_field: Rect,
    pub setup_key_field: Rect,
    pub setup_submit_btn: Rect,
    pub search_results_area: Rect,
    pub requests_list_area: Rect,
    pub room_members_list_area: Rect,
    pub status_update_badge: Rect,
    pub status_notify_badge: Rect,
    pub status_ui_style_badge: Rect,
    pub status_help_badge: Rect,
    pub settings_list_area: Rect,
    pub settings_btn_test: Rect,
}

pub enum BackendEvent {
    PingResult {
        url: String,
        key: String,
        result: Result<(), String>,
    },
    SessionResumed {
        result: Result<AuthSession, String>,
    },
    AuthResult {
        mode: AuthMode,
        result: Result<AuthSession, String>,
    },
    OverviewLoaded {
        result: Result<Overview, String>,
    },
    MessagesLoaded {
        friend_id: Uuid,
        incremental: bool,
        result: Result<Vec<Message>, String>,
    },
    OlderMessagesLoaded {
        friend_id: Uuid,
        result: Result<Vec<Message>, String>,
    },
    MessageSent {
        friend_id: Uuid,
        result: Result<Message, String>,
    },
    SearchResults {
        query: String,
        result: Result<Vec<SearchUserItem>, String>,
    },
    FriendRequestSent {
        username: String,
        result: Result<String, String>,
    },
    FriendRequestResponded {
        message: String,
        result: Result<(), String>,
    },
    FriendRemoved {
        username: String,
        result: Result<(), String>,
    },
    RoomJoined {
        room_name: String,
        result: Result<JoinRoomResponse, String>,
    },
    RoomLeft {
        room_id: i32,
        room_name: String,
        result: Result<(), String>,
    },
    RoomMessagesLoaded {
        room_id: i32,
        incremental: bool,
        result: Result<Vec<RoomMessage>, String>,
    },
    OlderRoomMessagesLoaded {
        room_id: i32,
        result: Result<Vec<RoomMessage>, String>,
    },
    RoomMessageSent {
        room_id: i32,
        result: Result<RoomMessage, String>,
    },
    MessageRecalled {
        is_room: bool,
        friend_id: Option<Uuid>,
        room_id: Option<i32>,
        message_id: i64,
        result: Result<(), String>,
    },
    MessageDeleted {
        is_room: bool,
        friend_id: Option<Uuid>,
        room_id: Option<i32>,
        message_id: i64,
        for_everyone: bool,
        result: Result<(), String>,
    },
    MessageEdited {
        is_room: bool,
        friend_id: Option<Uuid>,
        room_id: Option<i32>,
        message_id: i64,
        new_content: String,
        result: Result<DateTime<Utc>, String>,
    },
    RoomMembersLoaded {
        room_id: i32,
        result: Result<Vec<RoomMemberItem>, String>,
    },
    RoomBansLoaded {
        room_id: i32,
        result: Result<Vec<RoomBanItem>, String>,
    },
    PrivateRoomCreated {
        result: Result<PrivateRoomActionResponse, String>,
    },
    PrivateRoomJoined {
        result: Result<PrivateRoomActionResponse, String>,
    },
    RoomModerationDone {
        room_id: i32,
        success_msg: String,
        result: Result<(), String>,
    },
    RoomAnnouncementUpdated {
        room_id: i32,
        result: Result<String, String>,
    },
    ImagesPrepared {
        added: Vec<PreparedImage>,
        errors: Vec<String>,
    },
    ImageTransferProgress {
        text: String,
    },
    ImageBatchSent {
        result: Result<String, String>,
    },
    ThumbLoaded {
        attachment_id: Uuid,
        result: Result<Vec<u8>, String>,
    },
    OriginalDownloaded {
        attachment_id: Uuid,
        open_after: bool,
        result: Result<PathBuf, String>,
    },
    BatchDownloaded {
        count: usize,
        result: Result<PathBuf, String>,
    },
    FilesPrepared {
        added: Vec<PreparedFile>,
        errors: Vec<String>,
    },
    FileTransferProgress {
        text: String,
    },
    FileBatchSent {
        result: Result<String, String>,
    },
    FileDownloaded {
        open_after: bool,
        result: Result<PathBuf, String>,
    },
    MyFilesLoaded {
        result: Result<MyFilesOverview, String>,
    },
    MyFileDeleted {
        attachment_id: Uuid,
        result: Result<(String, i64, i64, i64), String>,
    },
    UpdateChecked {
        manual: bool,
        result: Result<Option<ReleaseInfo>, String>,
    },
    UpdateProgress {
        downloaded: u64,
        total: u64,
    },
    UpdateFinished {
        version: String,
        result: Result<(PathBuf, PathBuf), String>,
    },
    SocialPostsLoaded {
        filter: SocialFeedFilter,
        append: bool,
        result: Result<Vec<SocialPost>, String>,
    },
    SocialImagesPrepared {
        added: Vec<PreparedImage>,
        errors: Vec<String>,
    },
    SocialUploadProgress {
        text: String,
    },
    SocialPostCreated {
        result: Result<SocialPost, String>,
    },
    SocialPostDeleted {
        post_id: i64,
        result: Result<(), String>,
    },
    SocialPostVoted {
        post_id: i64,
        result: Result<SocialVotePostResponse, String>,
    },
    SocialCommentsLoaded {
        post_id: i64,
        result: Result<Vec<SocialComment>, String>,
    },
    SocialCommentCreated {
        post_id: i64,
        result: Result<SocialCreateCommentResponse, String>,
    },
    SocialCommentDeleted {
        post_id: i64,
        comment_id: i64,
        result: Result<SocialDeleteCommentResponse, String>,
    },
    SocialCommentVoted {
        post_id: i64,
        comment_id: i64,
        result: Result<SocialVoteCommentResponse, String>,
    },
}

pub struct App {
    pub should_quit: bool,
    pub theme: Theme,
    pub config: AppConfig,
    pub config_path: PathBuf,
    pub client: Option<SupabaseClient>,
    pub screen: Screen,

    // Setup state
    pub setup_url: TextInput,
    pub setup_key: TextInput,
    pub setup_field: SetupField,

    // Auth state
    pub auth_mode: AuthMode,
    pub auth_field: AuthField,
    pub auth_username: TextInput,
    pub auth_password: TextInput,
    pub session: Option<AuthSession>,

    // Chat state
    pub chat_focus: ChatFocus,
    pub sidebar_tab: SidebarTab,
    pub overlay: Overlay,
    pub overview: Overview,
    pub selected_friend_idx: usize,
    pub active_friend_id: Option<Uuid>,
    pub messages_by_friend: HashMap<Uuid, Vec<Message>>,
    pub selected_room_idx: usize,
    pub active_room_id: Option<i32>,
    pub selected_private_idx: usize,
    pub active_private_room_id: Option<i32>,
    pub room_messages: HashMap<i32, Vec<RoomMessage>>,
    pub room_members: Vec<RoomMemberItem>,
    pub room_bans: Vec<RoomBanItem>,
    pub room_members_tab: MembersTab,
    pub room_members_selected: usize,
    pub room_members_loading: bool,
    pub composer_effect: Effect,
    pub composer: TextInput,
    pub chat_scroll_from_bottom: usize,
    pub sidebar_scroll: usize,
    pub rooms_scroll: usize,
    pub private_scroll: usize,
    pub initial_tab_chosen: bool,

    // Private room & announcement modals
    pub create_room_name: TextInput,
    pub create_room_desc: TextInput,
    pub create_room_field: CreateRoomField,
    pub join_code_input: TextInput,
    pub announcement_input: TextInput,

    // Multi-image upload & gallery viewer state
    pub pending_images: Vec<PreparedImage>,
    pub pending_image_selected: usize,
    pub image_caption_input: TextInput,
    pub image_upload_busy: bool,
    pub image_transfer_status: Option<String>,
    pub viewer_items: Vec<ViewerImageItem>,
    pub viewer_index: usize,
    pub viewer_zoom_pct: u16,
    pub viewer_pan_x_pct: i16,
    pub viewer_pan_y_pct: i16,
    pub viewer_image_state: Option<((Uuid, u16, i16, i16), StatefulProtocol)>,
    pub thumb_cache: HashMap<Uuid, Vec<u8>>,
    pub thumb_cache_rev: u64,
    pub thumb_in_flight: HashSet<Uuid>,
    pub thumb_failed: HashSet<Uuid>,
    pub inline_thumb_lines: HashMap<(Uuid, u16, u16), Vec<Line<'static>>>,
    pub inline_image_protocols: HashMap<(Uuid, u16, u16), Protocol>,
    pub downloaded_paths: HashMap<Uuid, PathBuf>,
    pub image_picker: Picker,

    // Document files upload & 100 MB storage quota manager
    pub pending_files: Vec<PreparedFile>,
    pub pending_file_selected: usize,
    pub file_caption_input: TextInput,
    pub file_upload_busy: bool,
    pub file_transfer_status: Option<String>,
    pub my_files: MyFilesOverview,
    pub my_files_selected: usize,
    pub my_files_scroll: usize,
    pub my_files_loading: bool,

    // Search overlay state
    pub search_input: TextInput,
    pub search_results: Vec<SearchUserItem>,
    pub search_selected: usize,
    pub search_loading: bool,

    // Requests overlay state
    pub requests_tab: RequestsTab,
    pub requests_selected: usize,

    // Async & status
    pub busy_label: Option<String>,
    pub status: Option<StatusNotice>,
    pub connected: bool,
    pub poll_in_flight: bool,
    pub last_poll: Instant,
    pub hitboxes: Hitboxes,
    pub tx: mpsc::UnboundedSender<BackendEvent>,

    // Auto-updater state
    pub update_state: UpdateState,
    pub show_update_modal: bool,
    pub restart_after_exit: Option<PathBuf>,
    pub installed_old_path: Option<PathBuf>,

    // Desktop notifications & settings
    pub settings: UserSettings,
    pub settings_selected: usize,
    pub window_focused: bool,
    pub notifier: Notifier,
    notify_baseline_ready: bool,
    last_seen_dm_ts: HashMap<Uuid, DateTime<Utc>>,
    last_seen_room_ts: HashMap<i32, DateTime<Utc>>,
    last_friend_online: HashMap<Uuid, bool>,
    pub last_incoming_req_count: usize,
    last_toast_at: Option<Instant>,
    room_keys: HashMap<i32, [u8; 32]>,
    room_fallback_keys: HashMap<i32, [u8; 32]>,

    // In-app mouse drag text selection & copy
    pub chat_drag_anchor: Option<(u16, u16)>,
    pub chat_selection: Option<((u16, u16), (u16, u16))>,
    pub chat_screen_rows: Vec<(u16, Vec<(u16, String)>)>,

    // Infinite scroll pagination & O(1) render layout cache
    pub chat_max_scroll: usize,
    pub dm_has_more: HashMap<Uuid, bool>,
    pub room_has_more: HashMap<i32, bool>,
    pub dm_loading_older: HashSet<Uuid>,
    pub room_loading_older: HashSet<i32>,
    pub chat_layout_cache: ChatLayoutCache,

    // Reply / Quote message state
    pub replying_to: Option<ReplyTarget>,
    last_chat_click: Option<(Instant, (u16, u16))>,
    last_composer_click: Option<Instant>,

    // Live typing indicator heartbeat state
    typing_active: bool,
    last_typing_sent: Option<Instant>,
    last_typing_key_at: Option<Instant>,
    typing_target: Option<(Option<Uuid>, Option<i32>)>,

    // Edit, Recall & Delete message state + live revision tracking + hover actions
    pub editing_message: Option<MessageActionTarget>,
    pub delete_target: Option<MessageActionTarget>,
    pub delete_choice: usize,
    pub mouse_pos: Option<(u16, u16)>,
    pub hovered_action_hint: Option<&'static str>,
    dm_chat_revs: HashMap<Uuid, i64>,
    room_chat_revs: HashMap<i32, i64>,

    // Social Net (Menu #4) state
    pub social: SocialState,
}

impl App {
    pub fn new(
        config: AppConfig,
        config_path: PathBuf,
        saved_session: SavedSession,
        tx: mpsc::UnboundedSender<BackendEvent>,
    ) -> Self {
        let server_ready = config.is_server_configured();
        let client = if server_ready {
            SupabaseClient::new(config.normalized_url(), config.supabase_anon_key.clone()).ok()
        } else {
            None
        };

        let setup_url = TextInput::from_string(config.supabase_url.clone());
        let setup_key = TextInput::from_string(config.supabase_anon_key.clone());
        let saved_user = saved_session.username.clone().unwrap_or_default();

        let screen = if server_ready {
            Screen::Auth
        } else {
            Screen::Setup
        };

        let mut app = Self {
            should_quit: false,
            theme: Theme::default(),
            config,
            config_path,
            client,
            screen,
            setup_url,
            setup_key,
            setup_field: SetupField::Url,
            auth_mode: AuthMode::Login,
            auth_field: AuthField::Username,
            auth_username: TextInput::from_string(saved_user),
            auth_password: TextInput::default(),
            session: None,
            chat_focus: ChatFocus::Sidebar,
            sidebar_tab: SidebarTab::Friends,
            overlay: Overlay::None,
            overview: Overview::default(),
            selected_friend_idx: 0,
            active_friend_id: None,
            messages_by_friend: HashMap::new(),
            selected_room_idx: 0,
            active_room_id: None,
            selected_private_idx: 0,
            active_private_room_id: None,
            room_messages: HashMap::new(),
            room_members: Vec::new(),
            room_bans: Vec::new(),
            room_members_tab: MembersTab::Members,
            room_members_selected: 0,
            room_members_loading: false,
            composer_effect: Effect::Plain,
            composer: TextInput::default(),
            chat_scroll_from_bottom: 0,
            sidebar_scroll: 0,
            rooms_scroll: 0,
            private_scroll: 0,
            initial_tab_chosen: false,
            create_room_name: TextInput::default(),
            create_room_desc: TextInput::default(),
            create_room_field: CreateRoomField::Name,
            join_code_input: TextInput::default(),
            announcement_input: TextInput::default(),
            pending_images: Vec::new(),
            pending_image_selected: 0,
            image_caption_input: TextInput::default(),
            image_upload_busy: false,
            image_transfer_status: None,
            viewer_items: Vec::new(),
            viewer_index: 0,
            viewer_zoom_pct: 100,
            viewer_pan_x_pct: 0,
            viewer_pan_y_pct: 0,
            viewer_image_state: None,
            thumb_cache: HashMap::new(),
            thumb_cache_rev: 0,
            thumb_in_flight: HashSet::new(),
            thumb_failed: HashSet::new(),
            inline_thumb_lines: HashMap::new(),
            inline_image_protocols: HashMap::new(),
            downloaded_paths: HashMap::new(),
            image_picker: Picker::from_fontsize((10, 20)),
            pending_files: Vec::new(),
            pending_file_selected: 0,
            file_caption_input: TextInput::default(),
            file_upload_busy: false,
            file_transfer_status: None,
            my_files: MyFilesOverview {
                used_bytes: 0,
                quota_bytes: 100 * 1024 * 1024,
                files: Vec::new(),
            },
            my_files_selected: 0,
            my_files_scroll: 0,
            my_files_loading: false,
            search_input: TextInput::default(),
            search_results: Vec::new(),
            search_selected: 0,
            search_loading: false,
            requests_tab: RequestsTab::Incoming,
            requests_selected: 0,
            busy_label: None,
            status: None,
            connected: false,
            poll_in_flight: false,
            last_poll: Instant::now() - Duration::from_secs(10),
            hitboxes: Hitboxes::default(),
            tx,
            update_state: UpdateState::Idle,
            show_update_modal: false,
            restart_after_exit: None,
            installed_old_path: None,
            settings: load_settings(),
            settings_selected: 0,
            window_focused: true,
            notifier: Notifier::new(),
            notify_baseline_ready: false,
            last_seen_dm_ts: HashMap::new(),
            last_seen_room_ts: HashMap::new(),
            last_friend_online: HashMap::new(),
            last_incoming_req_count: 0,
            last_toast_at: None,
            room_keys: HashMap::new(),
            room_fallback_keys: HashMap::new(),
            chat_drag_anchor: None,
            chat_selection: None,
            chat_screen_rows: Vec::new(),
            chat_max_scroll: 0,
            dm_has_more: HashMap::new(),
            room_has_more: HashMap::new(),
            dm_loading_older: HashSet::new(),
            room_loading_older: HashSet::new(),
            chat_layout_cache: ChatLayoutCache::default(),
            replying_to: None,
            last_chat_click: None,
            last_composer_click: None,
            typing_active: false,
            last_typing_sent: None,
            last_typing_key_at: None,
            typing_target: None,
            editing_message: None,
            delete_target: None,
            delete_choice: 0,
            mouse_pos: None,
            hovered_action_hint: None,
            dm_chat_revs: HashMap::new(),
            room_chat_revs: HashMap::new(),
            social: SocialState::default(),
        };

        // Attempt auto-resume only when BOTH DPAPI-protected token AND E2EE private key exist
        if server_ready {
            if let (Some(token), Some(e2ee_key)) =
                (saved_session.token, saved_session.e2ee_private_key)
            {
                if !token.trim().is_empty() {
                    app.try_resume_session(token, e2ee_key);
                }
            }
        }

        // Silent background check for GitHub Release updates on startup
        if app.config.normalized_github_repo().is_some() {
            app.check_for_updates(false);
        }

        app
    }

    pub fn set_status(&mut self, text: impl Into<String>, is_error: bool) {
        self.status = Some(StatusNotice {
            text: text.into(),
            is_error,
            expires_at: Instant::now() + Duration::from_secs(if is_error { 6 } else { 4 }),
        });
    }

    pub fn active_status(&self) -> Option<&StatusNotice> {
        self.status.as_ref().filter(|s| Instant::now() < s.expires_at)
    }

    pub fn active_friend(&self) -> Option<&FriendSummary> {
        let id = self.active_friend_id?;
        self.overview.friends.iter().find(|f| f.user_id == id)
    }

    pub fn active_messages(&self) -> &[Message] {
        self.active_friend_id
            .and_then(|id| self.messages_by_friend.get(&id))
            .map_or(&[], Vec::as_slice)
    }

    pub fn active_room(&self) -> Option<&CommunityRoomSummary> {
        match self.sidebar_tab {
            SidebarTab::Rooms => {
                let id = self.active_room_id?;
                self.overview.rooms.iter().find(|r| r.id == id)
            }
            SidebarTab::Private => {
                let id = self.active_private_room_id?;
                self.overview.private_rooms.iter().find(|r| r.id == id)
            }
            SidebarTab::Friends | SidebarTab::Social => None,
        }
    }

    pub fn active_room_messages(&self) -> &[RoomMessage] {
        self.active_room()
            .and_then(|r| self.room_messages.get(&r.id))
            .map_or(&[], Vec::as_slice)
    }

    pub fn total_room_unread(&self) -> i64 {
        self.overview.rooms.iter().map(|r| r.unread_count).sum()
    }

    pub fn total_private_unread(&self) -> i64 {
        self.overview
            .private_rooms
            .iter()
            .map(|r| r.unread_count)
            .sum()
    }

    pub fn total_friend_unread(&self) -> i64 {
        self.overview.friends.iter().map(|f| f.unread_count).sum()
    }

    pub fn current_requests(&self) -> &[FriendRequestItem] {
        match self.requests_tab {
            RequestsTab::Incoming => &self.overview.incoming_requests,
            RequestsTab::Outgoing => &self.overview.outgoing_requests,
        }
    }

    pub fn on_tick(&mut self) {
        if let Some(s) = &self.status {
            if Instant::now() >= s.expires_at {
                self.status = None;
            }
        }

        if self.screen == Screen::Chat
            && !self.poll_in_flight
            && self.last_poll.elapsed() >= Duration::from_millis(1500)
        {
            self.trigger_poll();
        }

        if self.screen == Screen::Chat && self.overlay == Overlay::None {
            self.maybe_trigger_infinite_scroll();
            if self.sidebar_tab == SidebarTab::Social {
                self.maybe_trigger_social_infinite_scroll();
            }
            self.prefetch_active_chat_thumbs();
        }

        if self.typing_active {
            let idle = self
                .last_typing_key_at
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(3500));
            if self.screen != Screen::Chat
                || self.chat_focus != ChatFocus::Composer
                || self.composer.is_empty()
                || idle
            {
                self.stop_typing_if_needed();
            }
        }
    }

    fn try_resume_session(&mut self, token: String, e2ee_private_key: [u8; 32]) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let tx = self.tx.clone();
        self.busy_label = Some("Restoring encrypted session...".into());
        tokio::spawn(async move {
            let result = match client.me(&token).await {
                Ok(me) if me.e2ee_public_key.is_some() => Ok(AuthSession {
                    user_id: me.user_id,
                    username: me.username,
                    token,
                    e2ee_public_key: me.e2ee_public_key,
                    e2ee_encrypted_private_key: None,
                    e2ee_key_salt: None,
                    e2ee_private_key: Some(e2ee_private_key),
                }),
                Ok(_) => Err("Cần đăng nhập lại để khởi tạo khóa mã hóa E2EE".to_string()),
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(BackendEvent::SessionResumed { result });
        });
    }

    pub fn trigger_poll(&mut self) {
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        self.poll_in_flight = true;
        self.last_poll = Instant::now();

        let tx = self.tx.clone();
        let tab = self.sidebar_tab;
        let active_friend = self.active_friend_id;
        let last_msg_id = active_friend
            .and_then(|fid| self.messages_by_friend.get(&fid))
            .and_then(|msgs| msgs.last())
            .map_or(0, |m| m.id);

        let active_joined_room = self
            .active_room()
            .filter(|r| r.is_joined)
            .map(|r| r.id);
        let last_room_msg_id = active_joined_room
            .and_then(|rid| self.room_messages.get(&rid))
            .and_then(|msgs| msgs.last())
            .map_or(0, |m| m.id);

        tokio::spawn(async move {
            let overview_res = client
                .get_overview(&session.token)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::OverviewLoaded {
                result: overview_res,
            });

            match tab {
                SidebarTab::Friends => {
                    if let Some(friend_id) = active_friend {
                        let incremental = last_msg_id > 0;
                        let msg_res = client
                            .get_messages(&session.token, friend_id, last_msg_id, HISTORY_PAGE_SIZE)
                            .await
                            .map_err(|e| e.to_string());
                        let _ = tx.send(BackendEvent::MessagesLoaded {
                            friend_id,
                            incremental,
                            result: msg_res,
                        });
                    }
                }
                SidebarTab::Rooms | SidebarTab::Private => {
                    if let Some(room_id) = active_joined_room {
                        let incremental = last_room_msg_id > 0;
                        let msg_res = client
                            .get_room_messages(&session.token, room_id, last_room_msg_id, HISTORY_PAGE_SIZE)
                            .await
                            .map_err(|e| e.to_string());
                        let _ = tx.send(BackendEvent::RoomMessagesLoaded {
                            room_id,
                            incremental,
                            result: msg_res,
                        });
                    }
                }
                SidebarTab::Social => {}
            }
        });
    }

    pub fn load_room_messages_for(&mut self, room_id: i32, force_full: bool) {
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        let after_id = if force_full {
            0
        } else {
            self.room_messages
                .get(&room_id)
                .and_then(|v| v.last())
                .map_or(0, |m| m.id)
        };
        let incremental = after_id > 0;
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = client
                .get_room_messages(&session.token, room_id, after_id, HISTORY_PAGE_SIZE)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::RoomMessagesLoaded {
                room_id,
                incremental,
                result,
            });
        });
    }

    pub fn load_older_room_messages_for(&mut self, room_id: i32) {
        if self.room_loading_older.contains(&room_id)
            || !self.room_has_more.get(&room_id).copied().unwrap_or(true)
        {
            return;
        }
        let Some(oldest_id) = self
            .room_messages
            .get(&room_id)
            .and_then(|v| v.first())
            .map(|m| m.id)
        else {
            return;
        };
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        self.room_loading_older.insert(room_id);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = client
                .get_room_messages_before(&session.token, room_id, oldest_id, HISTORY_PAGE_SIZE)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::OlderRoomMessagesLoaded { room_id, result });
        });
    }

    pub fn load_messages_for(&mut self, friend_id: Uuid, force_full: bool) {
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        let after_id = if force_full {
            0
        } else {
            self.messages_by_friend
                .get(&friend_id)
                .and_then(|v| v.last())
                .map_or(0, |m| m.id)
        };
        let incremental = after_id > 0;
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = client
                .get_messages(&session.token, friend_id, after_id, HISTORY_PAGE_SIZE)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::MessagesLoaded {
                friend_id,
                incremental,
                result,
            });
        });
    }

    pub fn load_older_messages_for(&mut self, friend_id: Uuid) {
        if self.dm_loading_older.contains(&friend_id)
            || !self.dm_has_more.get(&friend_id).copied().unwrap_or(true)
        {
            return;
        }
        let Some(oldest_id) = self
            .messages_by_friend
            .get(&friend_id)
            .and_then(|v| v.first())
            .map(|m| m.id)
        else {
            return;
        };
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        self.dm_loading_older.insert(friend_id);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = client
                .get_messages_before(&session.token, friend_id, oldest_id, HISTORY_PAGE_SIZE)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::OlderMessagesLoaded { friend_id, result });
        });
    }

    pub fn maybe_trigger_infinite_scroll(&mut self) {
        // Prefetch next older page when within 14 lines of the top (seamless infinite scroll)
        let near_top = self.chat_scroll_from_bottom > 0
            && self.chat_scroll_from_bottom.saturating_add(14) >= self.chat_max_scroll;
        if !near_top {
            return;
        }
        match self.sidebar_tab {
            SidebarTab::Friends => {
                if let Some(fid) = self.active_friend_id {
                    self.load_older_messages_for(fid);
                }
            }
            SidebarTab::Rooms | SidebarTab::Private => {
                if let Some(room) = self.active_room().filter(|r| r.is_joined) {
                    let rid = room.id;
                    self.load_older_room_messages_for(rid);
                }
            }
            SidebarTab::Social => {}
        }
    }

    pub fn active_has_more_older(&self) -> bool {
        match self.sidebar_tab {
            SidebarTab::Friends => self
                .active_friend_id
                .and_then(|fid| self.dm_has_more.get(&fid).copied())
                .unwrap_or(false),
            SidebarTab::Rooms | SidebarTab::Private => self
                .active_room()
                .and_then(|r| self.room_has_more.get(&r.id).copied())
                .unwrap_or(false),
            SidebarTab::Social => false,
        }
    }

    pub fn active_is_loading_older(&self) -> bool {
        match self.sidebar_tab {
            SidebarTab::Friends => self
                .active_friend_id
                .is_some_and(|fid| self.dm_loading_older.contains(&fid)),
            SidebarTab::Rooms | SidebarTab::Private => self
                .active_room()
                .is_some_and(|r| self.room_loading_older.contains(&r.id)),
            SidebarTab::Social => false,
        }
    }

    pub fn handle_backend_event(&mut self, ev: BackendEvent) {
        match ev {
            BackendEvent::PingResult { url, key, result } => {
                self.busy_label = None;
                match result {
                    Ok(()) => {
                        self.config.supabase_url = url.clone();
                        self.config.supabase_anon_key = key.clone();
                        if let Err(e) = save_config(&self.config_path, &self.config) {
                            self.set_status(format!("Connected, but save failed: {e}"), true);
                        } else {
                            self.set_status(
                                format!("Connected! Saved {}", self.config_path.display()),
                                false,
                            );
                        }
                        self.client = SupabaseClient::new(url, key).ok();
                        self.connected = true;
                        self.screen = Screen::Auth;
                    }
                    Err(e) => {
                        self.connected = false;
                        self.set_status(format!("Connection failed: {e}"), true);
                    }
                }
            }
            BackendEvent::SessionResumed { result } => {
                self.busy_label = None;
                match result {
                    Ok(session) => {
                        self.connected = true;
                        self.enter_chat(session, false);
                    }
                    Err(_) => {
                        // Clear expired/invalid encrypted token silently and let user log in
                        clear_session_token(Some(self.auth_username.as_str()));
                        self.screen = Screen::Auth;
                    }
                }
            }
            BackendEvent::AuthResult { mode, result } => {
                self.busy_label = None;
                match result {
                    Ok(session) => {
                        self.connected = true;
                        self.auth_password.clear();
                        let _ = save_session(
                            &session.username,
                            Some(&session.token),
                            session.e2ee_private_key.as_ref(),
                        );

                        let msg = match mode {
                            AuthMode::Login => {
                                format!("Welcome back, @{}! (🔐 E2EE active)", session.username)
                            }
                            AuthMode::Register => {
                                format!(
                                    "Account @{} created with 🔐 E2EE keys!",
                                    session.username
                                )
                            }
                        };
                        self.set_status(msg, false);
                        self.enter_chat(session, true);
                    }
                    Err(e) => {
                        self.set_status(e, true);
                    }
                }
            }
            BackendEvent::OverviewLoaded { result } => {
                self.poll_in_flight = false;
                match result {
                    Ok(mut overview) => {
                        self.connected = true;
                        self.decrypt_overview(&mut overview);
                        self.check_overview_notifications(&overview);

                        // Detect recall / delete-for-everyone mutations in any conversation via chat_rev
                        let mut reload_active_dm: Option<Uuid> = None;
                        let mut reload_active_room: Option<i32> = None;
                        for f in &overview.friends {
                            let prev = self.dm_chat_revs.insert(f.user_id, f.chat_rev);
                            if let Some(prev_rev) = prev {
                                if f.chat_rev > prev_rev {
                                    if self.sidebar_tab == SidebarTab::Friends
                                        && self.active_friend_id == Some(f.user_id)
                                    {
                                        reload_active_dm = Some(f.user_id);
                                    } else {
                                        self.messages_by_friend.remove(&f.user_id);
                                    }
                                }
                            }
                        }
                        for r in overview.rooms.iter().chain(overview.private_rooms.iter()) {
                            let prev = self.room_chat_revs.insert(r.id, r.chat_rev);
                            if let Some(prev_rev) = prev {
                                if r.chat_rev > prev_rev {
                                    let is_active = match self.sidebar_tab {
                                        SidebarTab::Rooms => self.active_room_id == Some(r.id),
                                        SidebarTab::Private => {
                                            self.active_private_room_id == Some(r.id)
                                        }
                                        SidebarTab::Friends | SidebarTab::Social => false,
                                    };
                                    if is_active {
                                        reload_active_room = Some(r.id);
                                    } else {
                                        self.room_messages.remove(&r.id);
                                    }
                                }
                            }
                        }

                        self.overview = overview;

                        if let Some(fid) = reload_active_dm {
                            self.load_messages_for(fid, true);
                        }
                        if let Some(rid) = reload_active_room {
                            self.load_room_messages_for(rid, true);
                        }

                        // Keep selection synced with active_friend_id
                        if let Some(active_id) = self.active_friend_id {
                            if let Some(pos) = self
                                .overview
                                .friends
                                .iter()
                                .position(|f| f.user_id == active_id)
                            {
                                self.selected_friend_idx = pos;
                            } else {
                                self.active_friend_id = None;
                                self.selected_friend_idx = 0;
                            }
                        }

                        if self.active_friend_id.is_none() && !self.overview.friends.is_empty() {
                            self.selected_friend_idx =
                                self.selected_friend_idx.min(self.overview.friends.len() - 1);
                            let fid = self.overview.friends[self.selected_friend_idx].user_id;
                            self.active_friend_id = Some(fid);
                            self.load_messages_for(fid, true);
                        }

                        // Sync community rooms selection
                        if let Some(active_rid) = self.active_room_id {
                            if let Some(pos) =
                                self.overview.rooms.iter().position(|r| r.id == active_rid)
                            {
                                self.selected_room_idx = pos;
                            } else {
                                self.active_room_id = None;
                                self.selected_room_idx = 0;
                            }
                        }

                        if self.active_room_id.is_none() && !self.overview.rooms.is_empty() {
                            self.selected_room_idx =
                                self.selected_room_idx.min(self.overview.rooms.len() - 1);
                            let rid = self.overview.rooms[self.selected_room_idx].id;
                            let joined = self.overview.rooms[self.selected_room_idx].is_joined;
                            self.active_room_id = Some(rid);
                            if joined {
                                self.load_room_messages_for(rid, true);
                            }
                        }

                        // Sync private rooms selection
                        if let Some(active_pid) = self.active_private_room_id {
                            if let Some(pos) = self
                                .overview
                                .private_rooms
                                .iter()
                                .position(|r| r.id == active_pid)
                            {
                                self.selected_private_idx = pos;
                            } else {
                                // User left or was kicked/banned from this private room
                                self.active_private_room_id = None;
                                self.selected_private_idx = 0;
                                if self.sidebar_tab == SidebarTab::Private {
                                    self.chat_focus = ChatFocus::Sidebar;
                                }
                            }
                        }

                        if self.active_private_room_id.is_none()
                            && !self.overview.private_rooms.is_empty()
                        {
                            self.selected_private_idx = self
                                .selected_private_idx
                                .min(self.overview.private_rooms.len() - 1);
                            let rid = self.overview.private_rooms[self.selected_private_idx].id;
                            self.active_private_room_id = Some(rid);
                            self.load_room_messages_for(rid, true);
                        }

                        // On first load, if user has no friends yet, open Community Servers tab
                        if !self.initial_tab_chosen {
                            self.initial_tab_chosen = true;
                            if self.overview.friends.is_empty() && !self.overview.rooms.is_empty() {
                                self.sidebar_tab = SidebarTab::Rooms;
                            }
                        }

                        let req_len = self.current_requests().len();
                        if req_len == 0 {
                            self.requests_selected = 0;
                        } else if self.requests_selected >= req_len {
                            self.requests_selected = req_len - 1;
                        }
                    }
                    Err(e) => {
                        self.connected = false;
                        if e.contains("Invalid or expired session") {
                            self.force_logout("Session expired. Please log in again.");
                        } else {
                            self.set_status(format!("Sync error: {e}"), true);
                        }
                    }
                }
            }
            BackendEvent::MessagesLoaded {
                friend_id,
                incremental,
                result,
            } => {
                if let Ok(mut incoming) = result {
                    for msg in &mut incoming {
                        self.decrypt_dm_message(friend_id, msg);
                    }
                    if incremental {
                        let my_id = self.session.as_ref().map(|s| s.user_id);
                        let peer_name = self
                            .overview
                            .friends
                            .iter()
                            .find(|f| f.user_id == friend_id)
                            .map(|f| f.username.clone())
                            .unwrap_or_else(|| "user".to_string());
                        let entry = self.messages_by_friend.entry(friend_id).or_default();
                        let mut added = 0usize;
                        let mut notify_candidate: Option<(String, String)> = None;
                        for msg in incoming {
                            if !entry.iter().any(|existing| existing.id == msg.id) {
                                if Some(msg.sender_id) != my_id {
                                    self.last_seen_dm_ts.insert(friend_id, msg.created_at);
                                    if self.settings.notify_dm {
                                        let body = format_notification_body(
                                            &msg.content,
                                            &msg.attachments,
                                        );
                                        notify_candidate =
                                            Some((format!("EChat • @{peer_name}"), body));
                                    }
                                }
                                entry.push(msg);
                                added += 1;
                            }
                        }
                        if let Some((title, body)) = notify_candidate {
                            self.maybe_notify(&title, &body);
                        }
                        if added > 0 && self.chat_scroll_from_bottom == 0 {
                            self.chat_scroll_from_bottom = 0;
                        }
                    } else {
                        let has_more = incoming.len() >= HISTORY_PAGE_SIZE as usize;
                        self.dm_has_more.insert(friend_id, has_more);
                        self.messages_by_friend.insert(friend_id, incoming);
                    }
                    // Clear unread badge locally for the active friend
                    if self.active_friend_id == Some(friend_id) {
                        if let Some(f) = self
                            .overview
                            .friends
                            .iter_mut()
                            .find(|f| f.user_id == friend_id)
                        {
                            f.unread_count = 0;
                        }
                    }
                }
            }
            BackendEvent::OlderMessagesLoaded { friend_id, result } => {
                self.dm_loading_older.remove(&friend_id);
                if let Ok(mut older) = result {
                    let has_more = older.len() >= HISTORY_PAGE_SIZE as usize;
                    self.dm_has_more.insert(friend_id, has_more);
                    for msg in &mut older {
                        self.decrypt_dm_message(friend_id, msg);
                    }
                    if !older.is_empty() {
                        let existing = self.messages_by_friend.entry(friend_id).or_default();
                        let existing_ids: HashSet<i64> = existing.iter().map(|m| m.id).collect();
                        let mut merged: Vec<Message> = older
                            .into_iter()
                            .filter(|m| !existing_ids.contains(&m.id))
                            .collect();
                        merged.append(existing);
                        *existing = merged;
                    }
                }
            }
            BackendEvent::MessageSent { friend_id, result } => match result {
                Ok(mut msg) => {
                    self.decrypt_dm_message(friend_id, &mut msg);
                    let entry = self.messages_by_friend.entry(friend_id).or_default();
                    if !entry.iter().any(|m| m.id == msg.id) {
                        entry.push(msg.clone());
                    }
                    if let Some(f) = self
                        .overview
                        .friends
                        .iter_mut()
                        .find(|f| f.user_id == friend_id)
                    {
                        f.last_message = Some(msg.content);
                        f.last_message_at = Some(msg.created_at);
                    }
                    self.chat_scroll_from_bottom = 0;
                }
                Err(e) => {
                    self.set_status(format!("Send failed: {e}"), true);
                }
            },
            BackendEvent::SearchResults { query, result } => {
                if query == self.search_input.as_str() {
                    self.search_loading = false;
                    match result {
                        Ok(items) => {
                            self.search_results = items;
                            if self.search_results.is_empty() {
                                self.search_selected = 0;
                            } else {
                                self.search_selected =
                                    self.search_selected.min(self.search_results.len() - 1);
                            }
                        }
                        Err(e) => {
                            self.set_status(format!("Search failed: {e}"), true);
                        }
                    }
                }
            }
            BackendEvent::FriendRequestSent { username, result } => match result {
                Ok(status) => {
                    let text = match status.as_str() {
                        "accepted" => format!("You and @{username} are now friends!"),
                        "already_friends" => format!("Already friends with @{username}"),
                        _ => format!("Friend request sent to @{username}"),
                    };
                    self.set_status(text, false);
                    self.trigger_search();
                    self.trigger_poll();
                }
                Err(e) => self.set_status(e, true),
            },
            BackendEvent::FriendRequestResponded { message, result } => match result {
                Ok(()) => {
                    self.set_status(message, false);
                    self.trigger_poll();
                }
                Err(e) => self.set_status(e, true),
            },
            BackendEvent::FriendRemoved { username, result } => match result {
                Ok(()) => {
                    self.set_status(format!("Removed @{username} from friends"), false);
                    self.trigger_poll();
                }
                Err(e) => self.set_status(e, true),
            },
            BackendEvent::RoomJoined { room_name, result } => {
                self.busy_label = None;
                match result {
                    Ok(resp) => {
                        let rid = resp.room_id;
                        if let Some(seed) = &resp.room_key_seed {
                            self.cache_room_key(rid, seed, None);
                        }
                        if let Some(r) = self.overview.rooms.iter_mut().find(|r| r.id == rid) {
                            r.is_joined = true;
                            r.member_count = resp.member_count;
                            if resp.room_key_seed.is_some() {
                                r.room_key_seed = resp.room_key_seed.clone();
                            }
                        }
                        self.set_status(
                            format!(
                                "Đã tham gia {} ({}/{})",
                                room_name, resp.member_count, resp.max_members
                            ),
                            false,
                        );
                        self.load_room_messages_for(rid, true);
                        self.trigger_poll();
                    }
                    Err(e) => self.set_status(e, true),
                }
            }
            BackendEvent::RoomLeft {
                room_id,
                room_name,
                result,
            } => match result {
                Ok(()) => {
                    self.room_messages.remove(&room_id);
                    if let Some(r) = self.overview.rooms.iter_mut().find(|r| r.id == room_id) {
                        r.is_joined = false;
                        r.unread_count = 0;
                        r.member_count = r.member_count.saturating_sub(1);
                    }
                    self.overview.private_rooms.retain(|r| r.id != room_id);
                    if self.active_private_room_id == Some(room_id) {
                        self.active_private_room_id = None;
                    }
                    if self.chat_focus == ChatFocus::Composer {
                        self.chat_focus = ChatFocus::Sidebar;
                    }
                    self.set_status(format!("Đã rời khỏi {room_name}"), false);
                    self.trigger_poll();
                }
                Err(e) => self.set_status(e, true),
            },
            BackendEvent::RoomMessagesLoaded {
                room_id,
                incremental,
                result,
            } => {
                if let Ok(mut incoming) = result {
                    for msg in &mut incoming {
                        self.decrypt_room_message(room_id, msg);
                    }
                    if incremental {
                        let my_id = self.session.as_ref().map(|s| s.user_id);
                        let room_info = self
                            .overview
                            .rooms
                            .iter()
                            .chain(self.overview.private_rooms.iter())
                            .find(|r| r.id == room_id)
                            .map(|r| (r.name.clone(), r.is_private));
                        let entry = self.room_messages.entry(room_id).or_default();
                        let mut notify_candidate: Option<(String, String)> = None;
                        for msg in incoming {
                            if !entry.iter().any(|existing| existing.id == msg.id) {
                                if Some(msg.sender_id) != my_id {
                                    self.last_seen_room_ts.insert(room_id, msg.created_at);
                                    if let Some((rname, is_priv)) = &room_info {
                                        let allowed = if *is_priv {
                                            self.settings.notify_private
                                        } else {
                                            self.settings.notify_servers
                                        };
                                        if allowed {
                                            let prefix = if *is_priv { "🔒 " } else { "#" };
                                            let body = format!(
                                                "@{}: {}",
                                                msg.sender_username,
                                                format_notification_body(
                                                    &msg.content,
                                                    &msg.attachments
                                                )
                                            );
                                            notify_candidate =
                                                Some((format!("EChat • {prefix}{rname}"), body));
                                        }
                                    }
                                }
                                entry.push(msg);
                            }
                        }
                        if let Some((title, body)) = notify_candidate {
                            self.maybe_notify(&title, &body);
                        }
                    } else {
                        let has_more = incoming.len() >= HISTORY_PAGE_SIZE as usize;
                        self.room_has_more.insert(room_id, has_more);
                        self.room_messages.insert(room_id, incoming);
                    }
                    if self.active_room().is_some_and(|r| r.id == room_id) {
                        if let Some(r) = self.overview.rooms.iter_mut().find(|r| r.id == room_id) {
                            r.unread_count = 0;
                        }
                        if let Some(r) = self
                            .overview
                            .private_rooms
                            .iter_mut()
                            .find(|r| r.id == room_id)
                        {
                            r.unread_count = 0;
                        }
                    }
                }
            }
            BackendEvent::OlderRoomMessagesLoaded { room_id, result } => {
                self.room_loading_older.remove(&room_id);
                if let Ok(mut older) = result {
                    let has_more = older.len() >= HISTORY_PAGE_SIZE as usize;
                    self.room_has_more.insert(room_id, has_more);
                    for msg in &mut older {
                        self.decrypt_room_message(room_id, msg);
                    }
                    if !older.is_empty() {
                        let existing = self.room_messages.entry(room_id).or_default();
                        let existing_ids: HashSet<i64> = existing.iter().map(|m| m.id).collect();
                        let mut merged: Vec<RoomMessage> = older
                            .into_iter()
                            .filter(|m| !existing_ids.contains(&m.id))
                            .collect();
                        merged.append(existing);
                        *existing = merged;
                    }
                }
            }
            BackendEvent::RoomMessageSent { room_id, result } => match result {
                Ok(mut msg) => {
                    self.decrypt_room_message(room_id, &mut msg);
                    let entry = self.room_messages.entry(room_id).or_default();
                    if !entry.iter().any(|m| m.id == msg.id) {
                        entry.push(msg.clone());
                    }
                    if let Some(r) = self
                        .overview
                        .rooms
                        .iter_mut()
                        .chain(self.overview.private_rooms.iter_mut())
                        .find(|r| r.id == room_id)
                    {
                        r.last_message = Some(msg.content);
                        r.last_sender = Some(msg.sender_username);
                        r.last_message_at = Some(msg.created_at);
                    }
                    self.chat_scroll_from_bottom = 0;
                }
                Err(e) => {
                    self.set_status(format!("Send failed: {e}"), true);
                }
            },
            BackendEvent::MessageRecalled {
                is_room,
                friend_id,
                room_id,
                message_id,
                result,
            } => match result {
                Ok(()) => {
                    if is_room {
                        if let Some(rid) = room_id {
                            if let Some(list) = self.room_messages.get_mut(&rid) {
                                for m in list.iter_mut() {
                                    if m.id == message_id {
                                        m.is_recalled = true;
                                        m.content.clear();
                                        m.attachments.clear();
                                    }
                                    if m.reply_to_id == Some(message_id) {
                                        m.reply_to_recalled = true;
                                        m.reply_to_content = Some(String::new());
                                        m.reply_to_has_attachments = false;
                                    }
                                }
                            }
                        }
                    } else if let Some(fid) = friend_id {
                        if let Some(list) = self.messages_by_friend.get_mut(&fid) {
                            for m in list.iter_mut() {
                                if m.id == message_id {
                                    m.is_recalled = true;
                                    m.content.clear();
                                    m.attachments.clear();
                                }
                                if m.reply_to_id == Some(message_id) {
                                    m.reply_to_recalled = true;
                                    m.reply_to_content = Some(String::new());
                                    m.reply_to_has_attachments = false;
                                }
                            }
                        }
                    }
                    if self.replying_to.as_ref().is_some_and(|r| r.message_id == message_id) {
                        self.replying_to = None;
                    }
                    self.chat_layout_cache.invalidate();
                    self.set_status("✓ Đã thu hồi tin nhắn", false);
                    self.trigger_poll();
                }
                Err(e) => self.set_status(format!("Thu hồi thất bại: {e}"), true),
            },
            BackendEvent::MessageDeleted {
                is_room,
                friend_id,
                room_id,
                message_id,
                for_everyone,
                result,
            } => match result {
                Ok(()) => {
                    if is_room {
                        if let Some(rid) = room_id {
                            if let Some(list) = self.room_messages.get_mut(&rid) {
                                list.retain(|m| m.id != message_id);
                            }
                        }
                    } else if let Some(fid) = friend_id {
                        if let Some(list) = self.messages_by_friend.get_mut(&fid) {
                            list.retain(|m| m.id != message_id);
                        }
                    }
                    if self.replying_to.as_ref().is_some_and(|r| r.message_id == message_id) {
                        self.replying_to = None;
                    }
                    if self.editing_message.as_ref().is_some_and(|e| e.message_id == message_id) {
                        self.cancel_edit_message();
                    }
                    self.chat_layout_cache.invalidate();
                    if for_everyone {
                        self.set_status("✓ Đã xóa tin nhắn cho tất cả mọi người", false);
                    } else {
                        self.set_status("✓ Đã xóa tin nhắn ở phía bạn", false);
                    }
                    self.trigger_poll();
                }
                Err(e) => self.set_status(format!("Xóa tin nhắn thất bại: {e}"), true),
            },
            BackendEvent::MessageEdited {
                is_room,
                friend_id,
                room_id,
                message_id,
                new_content,
                result,
            } => match result {
                Ok(edited_at) => {
                    if is_room {
                        if let Some(rid) = room_id {
                            if let Some(list) = self.room_messages.get_mut(&rid) {
                                for m in list.iter_mut() {
                                    if m.id == message_id {
                                        m.content = new_content.clone();
                                        m.edited_at = Some(edited_at);
                                    }
                                    if m.reply_to_id == Some(message_id) {
                                        m.reply_to_content = Some(new_content.clone());
                                    }
                                }
                            }
                        }
                    } else if let Some(fid) = friend_id {
                        if let Some(list) = self.messages_by_friend.get_mut(&fid) {
                            for m in list.iter_mut() {
                                if m.id == message_id {
                                    m.content = new_content.clone();
                                    m.edited_at = Some(edited_at);
                                }
                                if m.reply_to_id == Some(message_id) {
                                    m.reply_to_content = Some(new_content.clone());
                                }
                            }
                        }
                    }
                    self.chat_layout_cache.invalidate();
                    self.set_status("✓ Đã chỉnh sửa tin nhắn", false);
                    self.trigger_poll();
                }
                Err(e) => self.set_status(format!("Chỉnh sửa thất bại: {e}"), true),
            },
            BackendEvent::RoomMembersLoaded { room_id, result } => {
                if self.active_room().is_some_and(|r| r.id == room_id) {
                    self.room_members_loading = false;
                    match result {
                        Ok(members) => {
                            self.room_members = members;
                            if self.room_members_tab == MembersTab::Members {
                                if self.room_members.is_empty() {
                                    self.room_members_selected = 0;
                                } else {
                                    self.room_members_selected =
                                        self.room_members_selected.min(self.room_members.len() - 1);
                                }
                            }
                        }
                        Err(e) => self.set_status(format!("Failed to load members: {e}"), true),
                    }
                }
            }
            BackendEvent::RoomBansLoaded { room_id, result } => {
                if self.active_room().is_some_and(|r| r.id == room_id) {
                    if let Ok(bans) = result {
                        self.room_bans = bans;
                        if self.room_members_tab == MembersTab::Banned {
                            if self.room_bans.is_empty() {
                                self.room_members_selected = 0;
                            } else {
                                self.room_members_selected =
                                    self.room_members_selected.min(self.room_bans.len() - 1);
                            }
                        }
                    }
                }
            }
            BackendEvent::PrivateRoomCreated { result } => {
                self.busy_label = None;
                match result {
                    Ok(resp) => {
                        if let Some(seed) = &resp.room_key_seed {
                            self.cache_room_key(resp.room_id, seed, Some(&resp.invite_code));
                        }
                        self.overlay = Overlay::None;
                        self.sidebar_tab = SidebarTab::Private;
                        self.active_private_room_id = Some(resp.room_id);
                        self.set_status(
                            format!(
                                "Đã tạo phòng \"{}\" • Mã mời: {} (chia sẻ để bạn bè vào!)",
                                resp.name, resp.invite_code
                            ),
                            false,
                        );
                        self.load_room_messages_for(resp.room_id, true);
                        self.trigger_poll();
                    }
                    Err(e) => self.set_status(e, true),
                }
            }
            BackendEvent::PrivateRoomJoined { result } => {
                self.busy_label = None;
                match result {
                    Ok(resp) => {
                        if let Some(seed) = &resp.room_key_seed {
                            self.cache_room_key(resp.room_id, seed, Some(&resp.invite_code));
                        }
                        self.overlay = Overlay::None;
                        self.sidebar_tab = SidebarTab::Private;
                        self.active_private_room_id = Some(resp.room_id);
                        self.set_status(
                            format!(
                                "Đã tham gia phòng riêng \"{}\" (Mã: {})",
                                resp.name, resp.invite_code
                            ),
                            false,
                        );
                        self.load_room_messages_for(resp.room_id, true);
                        self.trigger_poll();
                    }
                    Err(e) => self.set_status(e, true),
                }
            }
            BackendEvent::RoomModerationDone {
                room_id,
                success_msg,
                result,
            } => match result {
                Ok(()) => {
                    self.set_status(success_msg, false);
                    self.refresh_room_members_and_bans(room_id);
                    self.trigger_poll();
                }
                Err(e) => self.set_status(e, true),
            },
            BackendEvent::RoomAnnouncementUpdated { room_id, result } => {
                self.busy_label = None;
                match result {
                    Ok(text) => {
                        self.overlay = Overlay::None;
                        if let Some(r) = self
                            .overview
                            .rooms
                            .iter_mut()
                            .chain(self.overview.private_rooms.iter_mut())
                            .find(|r| r.id == room_id)
                        {
                            r.announcement = text.clone();
                        }
                        if text.is_empty() {
                            self.set_status("Đã gỡ thông báo ghim của phòng", false);
                        } else {
                            self.set_status("Đã cập nhật thông báo ghim trên đầu phòng!", false);
                        }
                        self.trigger_poll();
                    }
                    Err(e) => self.set_status(e, true),
                }
            }
            BackendEvent::ImagesPrepared { added, errors } => {
                self.busy_label = None;
                self.image_transfer_status = None;
                let mut added_count = 0usize;
                for img in added {
                    if self.pending_images.len() >= MAX_IMAGES_PER_SEND {
                        break;
                    }
                    self.pending_images.push(img);
                    added_count += 1;
                }
                if !self.pending_images.is_empty() {
                    self.pending_image_selected =
                        self.pending_image_selected.min(self.pending_images.len() - 1);
                }
                if !errors.is_empty() {
                    self.set_status(errors[0].clone(), true);
                } else if added_count > 0 {
                    self.set_status(
                        format!(
                            "Đã thêm {added_count} ảnh ({}/{MAX_IMAGES_PER_SEND})",
                            self.pending_images.len()
                        ),
                        false,
                    );
                }
            }
            BackendEvent::ImageTransferProgress { text } => {
                self.image_transfer_status = Some(text);
            }
            BackendEvent::ImageBatchSent { result } => {
                self.image_upload_busy = false;
                self.image_transfer_status = None;
                match result {
                    Ok(msg) => {
                        self.pending_images.clear();
                        self.pending_image_selected = 0;
                        self.image_caption_input.clear();
                        self.overlay = Overlay::None;
                        self.set_status(msg, false);
                        self.trigger_poll();
                    }
                    Err(e) => {
                        self.set_status(format!("Gửi ảnh thất bại: {e}"), true);
                    }
                }
            }
            BackendEvent::ThumbLoaded {
                attachment_id,
                result,
            } => {
                self.thumb_in_flight.remove(&attachment_id);
                match result {
                    Ok(bytes) => {
                        self.thumb_failed.remove(&attachment_id);
                        self.thumb_cache.insert(attachment_id, bytes);
                        self.thumb_cache_rev = self.thumb_cache_rev.wrapping_add(1);
                    }
                    Err(e) => {
                        self.thumb_failed.insert(attachment_id);
                        if self.overlay == Overlay::ImageViewer {
                            self.set_status(format!("Không tải được preview: {e}"), true);
                        }
                    }
                }
            }
            BackendEvent::OriginalDownloaded {
                attachment_id,
                open_after,
                result,
            } => {
                self.image_transfer_status = None;
                match result {
                    Ok(path) => {
                        self.downloaded_paths.insert(attachment_id, path.clone());
                        self.set_status(
                            format!("✓ Đã tải ảnh gốc: {}", path.display()),
                            false,
                        );
                        if open_after {
                            media::open_file_in_os(&path);
                        }
                    }
                    Err(e) => self.set_status(format!("Tải ảnh gốc thất bại: {e}"), true),
                }
            }
            BackendEvent::BatchDownloaded { count, result } => {
                self.image_transfer_status = None;
                match result {
                    Ok(dir) => {
                        self.set_status(
                            format!("✓ Đã tải toàn bộ {count} ảnh gốc vào {}", dir.display()),
                            false,
                        );
                    }
                    Err(e) => self.set_status(format!("Tải nhóm ảnh thất bại: {e}"), true),
                }
            }
            BackendEvent::FilesPrepared { added, errors } => {
                self.busy_label = None;
                self.file_transfer_status = None;
                let mut added_count = 0usize;
                for f in added {
                    if self.pending_files.len() >= MAX_FILES_PER_SEND {
                        break;
                    }
                    self.pending_files.push(f);
                    added_count += 1;
                }
                if !self.pending_files.is_empty() {
                    self.pending_file_selected =
                        self.pending_file_selected.min(self.pending_files.len() - 1);
                }
                if !errors.is_empty() {
                    self.set_status(errors[0].clone(), true);
                } else if added_count > 0 {
                    self.set_status(
                        format!(
                            "Đã thêm {added_count} file ({}/{MAX_FILES_PER_SEND})",
                            self.pending_files.len()
                        ),
                        false,
                    );
                }
            }
            BackendEvent::FileTransferProgress { text } => {
                self.file_transfer_status = Some(text);
            }
            BackendEvent::FileBatchSent { result } => {
                self.file_upload_busy = false;
                self.file_transfer_status = None;
                match result {
                    Ok(msg) => {
                        self.pending_files.clear();
                        self.pending_file_selected = 0;
                        self.file_caption_input.clear();
                        self.overlay = Overlay::None;
                        self.set_status(msg, false);
                        self.trigger_poll();
                        self.refresh_my_files();
                    }
                    Err(e) => {
                        self.set_status(format!("Gửi file thất bại: {e}"), true);
                    }
                }
            }
            BackendEvent::FileDownloaded { open_after, result } => {
                self.busy_label = None;
                self.file_transfer_status = None;
                match result {
                    Ok(path) => {
                        self.set_status(format!("✓ Đã tải file: {}", path.display()), false);
                        if open_after {
                            media::open_file_in_os(&path);
                        }
                    }
                    Err(e) => self.set_status(format!("Tải file thất bại: {e}"), true),
                }
            }
            BackendEvent::MyFilesLoaded { result } => {
                self.my_files_loading = false;
                match result {
                    Ok(overview) => {
                        self.my_files = overview;
                        if self.my_files.files.is_empty() {
                            self.my_files_selected = 0;
                            self.my_files_scroll = 0;
                        } else {
                            self.my_files_selected =
                                self.my_files_selected.min(self.my_files.files.len() - 1);
                        }
                    }
                    Err(e) => {
                        if self.overlay == Overlay::MyFiles {
                            self.set_status(format!("Không tải được danh sách file: {e}"), true);
                        }
                    }
                }
            }
            BackendEvent::MyFileDeleted {
                attachment_id,
                result,
            } => {
                self.busy_label = None;
                match result {
                    Ok((filename, freed_bytes, used_bytes, quota_bytes)) => {
                        self.my_files.files.retain(|f| f.id != attachment_id);
                        self.my_files.used_bytes = used_bytes;
                        self.my_files.quota_bytes = quota_bytes;
                        if self.my_files.files.is_empty() {
                            self.my_files_selected = 0;
                            self.my_files_scroll = 0;
                        } else {
                            self.my_files_selected =
                                self.my_files_selected.min(self.my_files.files.len() - 1);
                        }
                        let free_left = (quota_bytes - used_bytes).max(0) as usize;
                        self.set_status(
                            format!(
                                "✓ Đã xóa {filename} (giải phóng {} • còn trống {})",
                                media::format_bytes(freed_bytes.max(0) as usize),
                                media::format_bytes(free_left)
                            ),
                            false,
                        );
                        self.trigger_poll();
                    }
                    Err(e) => self.set_status(format!("Xóa file thất bại: {e}"), true),
                }
            }
            BackendEvent::UpdateChecked { manual, result } => match result {
                Ok(Some(release)) => {
                    let ver = release.version.clone();
                    self.update_state = UpdateState::Available(release);
                    if manual {
                        self.show_update_modal = true;
                    } else {
                        self.set_status(
                            format!("Có bản cập nhật mới v{ver}! Nhấn U để cập nhật."),
                            false,
                        );
                    }
                }
                Ok(None) => {
                    self.update_state = UpdateState::Idle;
                    if manual {
                        self.show_update_modal = false;
                        self.set_status(
                            format!("Bạn đang dùng bản mới nhất (v{CURRENT_VERSION})"),
                            false,
                        );
                    }
                }
                Err(e) => {
                    if manual {
                        self.update_state = UpdateState::Error(e);
                        self.show_update_modal = true;
                    } else {
                        self.update_state = UpdateState::Idle;
                    }
                }
            },
            BackendEvent::UpdateProgress { downloaded, total } => {
                if let UpdateState::Downloading {
                    downloaded: d,
                    total: t,
                    ..
                } = &mut self.update_state
                {
                    *d = downloaded;
                    *t = total;
                }
            }
            BackendEvent::UpdateFinished { version, result } => match result {
                Ok((exe_path, old_path)) => {
                    self.installed_old_path = Some(old_path);
                    self.update_state = UpdateState::Installed { version, exe_path };
                    self.show_update_modal = true;
                }
                Err(e) => {
                    self.update_state = UpdateState::Error(e);
                    self.show_update_modal = true;
                }
            },
            BackendEvent::SocialPostsLoaded {
                filter,
                append,
                result,
            } => {
                if filter != self.social.filter {
                    return;
                }
                self.social.loading_initial = false;
                self.social.loading_more = false;
                match result {
                    Ok(mut posts) => {
                        self.social.loaded_once = true;
                        let page_full = (posts.len() as i32) >= SOCIAL_PAGE_SIZE;
                        self.social.has_more = page_full;
                        if append {
                            let existing: HashSet<i64> =
                                self.social.posts.iter().map(|p| p.id).collect();
                            for p in posts.drain(..) {
                                if !existing.contains(&p.id) {
                                    self.social.posts.push(p);
                                }
                            }
                        } else {
                            self.social.posts = posts;
                        }
                        if self.social.selected_post_id.is_none()
                            || !self
                                .social
                                .posts
                                .iter()
                                .any(|p| Some(p.id) == self.social.selected_post_id)
                        {
                            self.social.selected_post_id = self.social.posts.first().map(|p| p.id);
                        }
                    }
                    Err(e) => {
                        self.set_status(format!("Lỗi tải bảng tin Social Net: {e}"), true);
                    }
                }
            }
            BackendEvent::SocialImagesPrepared { added, errors } => {
                self.busy_label = None;
                let mut added_count = 0usize;
                for img in added {
                    if self.social.pending_images.len() >= MAX_IMAGES_PER_SEND {
                        break;
                    }
                    self.social.pending_images.push(img);
                    added_count += 1;
                }
                if !errors.is_empty() {
                    self.set_status(errors[0].clone(), true);
                } else if added_count > 0 {
                    self.set_status(
                        format!(
                            "Đã đính kèm {added_count} ảnh vào bài viết ({}/{MAX_IMAGES_PER_SEND})",
                            self.social.pending_images.len()
                        ),
                        false,
                    );
                }
            }
            BackendEvent::SocialUploadProgress { text } => {
                self.social.upload_status = Some(text);
            }
            BackendEvent::SocialPostCreated { result } => {
                self.social.uploading_post = false;
                self.social.upload_status = None;
                match result {
                    Ok(post) => {
                        let new_id = post.id;
                        self.social.post_input.clear();
                        self.social.pending_images.clear();
                        self.social.posts.retain(|p| p.id != new_id);
                        self.social.posts.insert(0, post);
                        self.social.selected_post_id = Some(new_id);
                        self.social.feed_scroll = 0;
                        self.chat_focus = ChatFocus::Sidebar;
                        self.set_status("✓ Đã đăng bài viết mới lên Social Net!", false);
                    }
                    Err(e) => {
                        self.set_status(format!("Đăng bài thất bại: {e}"), true);
                    }
                }
            }
            BackendEvent::SocialPostDeleted { post_id, result } => match result {
                Ok(()) => {
                    self.social.posts.retain(|p| p.id != post_id);
                    self.social.comments_by_post.remove(&post_id);
                    if self.social.opened_post_id == Some(post_id) {
                        self.social_close_post();
                    }
                    if self.social.selected_post_id == Some(post_id) {
                        self.social.selected_post_id = self.social.posts.first().map(|p| p.id);
                    }
                    self.set_status(format!("✓ Đã xóa bài viết #{post_id}"), false);
                }
                Err(e) => self.set_status(format!("Xóa bài viết thất bại: {e}"), true),
            },
            BackendEvent::SocialPostVoted { post_id, result } => match result {
                Ok(resp) => {
                    if let Some(post) = self.social.posts.iter_mut().find(|p| p.id == post_id) {
                        post.upvotes = resp.upvotes;
                        post.downvotes = resp.downvotes;
                        post.score = resp.score;
                        post.my_vote = resp.my_vote;
                    }
                }
                Err(e) => self.set_status(format!("Vote thất bại: {e}"), true),
            },
            BackendEvent::SocialCommentsLoaded { post_id, result } => {
                self.social.comments_loading = false;
                match result {
                    Ok(comments) => {
                        let count = comments.len() as i32;
                        if let Some(post) = self.social.posts.iter_mut().find(|p| p.id == post_id) {
                            post.comment_count = count;
                        }
                        self.social.comments_by_post.insert(post_id, comments);
                    }
                    Err(e) => self.set_status(format!("Lỗi tải bình luận: {e}"), true),
                }
            }
            BackendEvent::SocialCommentCreated { post_id, result } => {
                self.social.sending_comment = false;
                match result {
                    Ok(resp) => {
                        let new_cid = resp.comment.id;
                        let depth = resp.comment.depth;
                        self.social.comment_input.clear();
                        self.social.replying_comment = None;
                        self.social
                            .comments_by_post
                            .entry(post_id)
                            .or_default()
                            .push(resp.comment);
                        if let Some(post) = self.social.posts.iter_mut().find(|p| p.id == post_id) {
                            post.comment_count = resp.post_comment_count;
                        }
                        self.social.selected_comment_id = Some(new_cid);
                        self.set_status(format!("✓ Đã gửi bình luận (Cấp {depth})!"), false);
                    }
                    Err(e) => self.set_status(format!("Gửi bình luận thất bại: {e}"), true),
                }
            }
            BackendEvent::SocialCommentDeleted {
                post_id,
                comment_id,
                result,
            } => match result {
                Ok(resp) => {
                    if let Some(post) = self.social.posts.iter_mut().find(|p| p.id == post_id) {
                        post.comment_count = resp.post_comment_count;
                    }
                    if self.social.selected_comment_id == Some(comment_id) {
                        self.social.selected_comment_id = None;
                    }
                    // Reload comments so any cascaded nested replies are cleanly removed
                    self.social_load_comments(post_id);
                    self.set_status("✓ Đã xóa bình luận!", false);
                }
                Err(e) => self.set_status(format!("Xóa bình luận thất bại: {e}"), true),
            },
            BackendEvent::SocialCommentVoted {
                post_id,
                comment_id,
                result,
            } => match result {
                Ok(resp) => {
                    if let Some(list) = self.social.comments_by_post.get_mut(&post_id) {
                        if let Some(c) = list.iter_mut().find(|c| c.id == comment_id) {
                            c.upvotes = resp.upvotes;
                            c.downvotes = resp.downvotes;
                            c.score = resp.score;
                            c.my_vote = resp.my_vote;
                        }
                    }
                }
                Err(e) => self.set_status(format!("Vote bình luận thất bại: {e}"), true),
            },
        }
    }

    pub fn open_update_modal(&mut self) {
        match &self.update_state {
            UpdateState::Available(_)
            | UpdateState::Downloading { .. }
            | UpdateState::Installed { .. } => {
                self.show_update_modal = true;
            }
            UpdateState::Checking => {
                self.show_update_modal = true;
            }
            UpdateState::Idle | UpdateState::Error(_) => {
                if self.config.normalized_github_repo().is_none() {
                    self.set_status(
                        "Chưa cấu hình github_repo trong Cargo.toml / echat.toml",
                        true,
                    );
                    return;
                }
                self.show_update_modal = true;
                self.check_for_updates(true);
            }
        }
    }

    pub fn check_for_updates(&mut self, manual: bool) {
        let Some(repo) = self.config.normalized_github_repo() else {
            if manual {
                self.update_state = UpdateState::Error(
                    "Chưa cấu hình github_repo (ví dụ: owner/EChat) trong Cargo.toml".into(),
                );
            }
            return;
        };
        if matches!(
            self.update_state,
            UpdateState::Checking | UpdateState::Downloading { .. }
        ) {
            return;
        }
        self.update_state = UpdateState::Checking;
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = updater::check_latest_release(&repo)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::UpdateChecked { manual, result });
        });
    }

    fn start_download_update(&mut self, release: ReleaseInfo) {
        let version = release.version.clone();
        let total = release.asset_size;
        self.update_state = UpdateState::Downloading {
            release: release.clone(),
            downloaded: 0,
            total,
        };
        let tx = self.tx.clone();
        let progress_tx = self.tx.clone();
        tokio::spawn(async move {
            let mut last_emit = Instant::now() - Duration::from_secs(1);
            let result = updater::download_and_install(&release, |downloaded, total| {
                if last_emit.elapsed() >= Duration::from_millis(80) || (total > 0 && downloaded >= total) {
                    last_emit = Instant::now();
                    let _ = progress_tx.send(BackendEvent::UpdateProgress { downloaded, total });
                }
            })
            .await
            .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::UpdateFinished { version, result });
        });
    }

    fn handle_update_modal_key(&mut self, key: KeyEvent) {
        match self.update_state.clone() {
            UpdateState::Idle => match key.code {
                KeyCode::Enter => self.check_for_updates(true),
                KeyCode::Esc => self.show_update_modal = false,
                _ => {}
            },
            UpdateState::Checking => {
                if key.code == KeyCode::Esc {
                    self.show_update_modal = false;
                }
            }
            UpdateState::Available(release) => match key.code {
                KeyCode::Enter => self.start_download_update(release),
                KeyCode::Esc => self.show_update_modal = false,
                _ => {}
            },
            UpdateState::Downloading { .. } => {
                // Keep modal open until download completes so swap is predictable
            }
            UpdateState::Installed { exe_path, .. } => match key.code {
                KeyCode::Enter => {
                    self.restart_after_exit = Some(exe_path);
                    self.should_quit = true;
                }
                KeyCode::Esc => {
                    self.show_update_modal = false;
                }
                _ => {}
            },
            UpdateState::Error(_) => match key.code {
                KeyCode::Enter | KeyCode::Char('r') => self.check_for_updates(true),
                KeyCode::Esc => self.show_update_modal = false,
                _ => {}
            },
        }
    }

    fn enter_chat(&mut self, session: AuthSession, clear_cache: bool) {
        if clear_cache {
            self.messages_by_friend.clear();
            self.room_messages.clear();
            self.room_members.clear();
            self.room_bans.clear();
            self.overview = Overview::default();
            self.active_friend_id = None;
            self.selected_friend_idx = 0;
            self.active_room_id = None;
            self.selected_room_idx = 0;
            self.active_private_room_id = None;
            self.selected_private_idx = 0;
            self.initial_tab_chosen = false;
            self.pending_files.clear();
            self.pending_file_selected = 0;
            self.file_caption_input.clear();
            self.my_files = MyFilesOverview {
                used_bytes: 0,
                quota_bytes: 100 * 1024 * 1024,
                files: Vec::new(),
            };
            self.my_files_selected = 0;
            self.my_files_scroll = 0;
            self.notify_baseline_ready = false;
            self.last_seen_dm_ts.clear();
            self.last_seen_room_ts.clear();
            self.last_friend_online.clear();
            self.last_incoming_req_count = 0;
            self.room_keys.clear();
            self.room_fallback_keys.clear();
            self.dm_has_more.clear();
            self.room_has_more.clear();
            self.dm_loading_older.clear();
            self.room_loading_older.clear();
            self.chat_layout_cache.invalidate();
            self.replying_to = None;
            self.editing_message = None;
            self.delete_target = None;
            self.dm_chat_revs.clear();
            self.room_chat_revs.clear();
            self.social.reset();
        }
        self.session = Some(session);
        self.screen = Screen::Chat;
        self.chat_focus = ChatFocus::Sidebar;
        self.overlay = Overlay::None;
        self.trigger_poll();
    }

    fn force_logout(&mut self, notice: &str) {
        let last_username = self.session.as_ref().map(|s| s.username.clone());
        if let (Some(client), Some(session)) = (self.client.clone(), self.session.take()) {
            tokio::spawn(async move {
                let _ = client.logout(&session.token).await;
            });
        }
        clear_session_token(last_username.as_deref());
        self.overview = Overview::default();
        self.messages_by_friend.clear();
        self.room_messages.clear();
        self.room_members.clear();
        self.room_bans.clear();
        self.active_friend_id = None;
        self.active_room_id = None;
        self.active_private_room_id = None;
        self.initial_tab_chosen = false;
        self.pending_files.clear();
        self.pending_file_selected = 0;
        self.file_caption_input.clear();
        self.my_files = MyFilesOverview {
            used_bytes: 0,
            quota_bytes: 100 * 1024 * 1024,
            files: Vec::new(),
        };
        self.my_files_selected = 0;
        self.my_files_scroll = 0;
        self.notify_baseline_ready = false;
        self.last_seen_dm_ts.clear();
        self.last_seen_room_ts.clear();
        self.last_friend_online.clear();
        self.last_incoming_req_count = 0;
        self.room_keys.clear();
        self.room_fallback_keys.clear();
        self.chat_drag_anchor = None;
        self.chat_selection = None;
        self.chat_screen_rows.clear();
        self.dm_has_more.clear();
        self.room_has_more.clear();
        self.dm_loading_older.clear();
        self.room_loading_older.clear();
        self.chat_layout_cache.invalidate();
        self.replying_to = None;
        self.editing_message = None;
        self.delete_target = None;
        self.dm_chat_revs.clear();
        self.room_chat_revs.clear();
        self.social.reset();
        self.last_chat_click = None;
        self.typing_active = false;
        self.last_typing_sent = None;
        self.last_typing_key_at = None;
        self.typing_target = None;
        self.overlay = Overlay::None;
        self.screen = Screen::Auth;
        self.set_status(notice, false);
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        // Cmd+C (on terminals reporting SUPER) copies active selection without quitting
        if key.modifiers.contains(KeyModifiers::SUPER)
            && matches!(key.code, KeyCode::Char('c') | KeyCode::Char('C'))
        {
            if self.try_copy_active_input_selection() {
                return;
            }
            if self.screen == Screen::Chat
                && self.overlay == Overlay::None
                && self.chat_selection.is_some()
            {
                self.copy_chat_selection(true);
            }
            return;
        }

        // Cmd+Q quits EChat on macOS terminals that forward SUPER
        if key.modifiers.contains(KeyModifiers::SUPER)
            && matches!(key.code, KeyCode::Char('q') | KeyCode::Char('Q'))
        {
            self.should_quit = true;
            return;
        }

        // Ctrl+C copies highlighted text in any active input or chat transcript; otherwise quits EChat
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('c') | KeyCode::Char('C'))
        {
            if self.try_copy_active_input_selection() {
                return;
            }
            if self.screen == Screen::Chat
                && self.overlay == Overlay::None
                && self.chat_selection.is_some()
            {
                self.copy_chat_selection(true);
                return;
            }
            self.should_quit = true;
            return;
        }

        if self.show_update_modal {
            self.handle_update_modal_key(key);
            return;
        }

        // F1 or Ctrl+/ toggles the compact Feature / Keybindings menu anywhere inside Chat
        let is_ctrl_slash = key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('/') | KeyCode::Char('_'));
        if self.screen == Screen::Chat && (key.code == KeyCode::F(1) || is_ctrl_slash) {
            self.overlay = if self.overlay == Overlay::Help {
                Overlay::None
            } else {
                Overlay::Help
            };
            return;
        }

        match self.screen {
            Screen::Setup => self.handle_setup_key(key),
            Screen::Auth => self.handle_auth_key(key),
            Screen::Chat => self.handle_chat_key(key),
        }
    }

    fn handle_setup_key(&mut self, key: KeyEvent) {
        if self.busy_label.is_some() {
            return;
        }
        match key.code {
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Down | KeyCode::Up => {
                self.setup_field = match self.setup_field {
                    SetupField::Url => SetupField::AnonKey,
                    SetupField::AnonKey => SetupField::Url,
                };
            }
            KeyCode::Esc => {
                if self.config.is_server_configured() {
                    self.screen = Screen::Auth;
                } else {
                    self.should_quit = true;
                }
            }
            KeyCode::Enter => {
                if self.setup_field == SetupField::Url && self.setup_key.is_empty() {
                    self.setup_field = SetupField::AnonKey;
                } else {
                    self.submit_setup();
                }
            }
            _ => {
                let input = match self.setup_field {
                    SetupField::Url => &mut self.setup_url,
                    SetupField::AnonKey => &mut self.setup_key,
                };
                apply_text_key(input, key);
            }
        }
    }

    pub fn submit_setup(&mut self) {
        let url = self.setup_url.as_str().trim().trim_end_matches('/').to_string();
        let key = self.setup_key.as_str().trim().to_string();

        if !url.starts_with("https://") && !url.starts_with("http://") {
            self.set_status("Supabase URL must start with https://", true);
            return;
        }
        if key.len() < 20 {
            self.set_status("Please paste a valid Supabase Anon Key", true);
            return;
        }

        let client = match SupabaseClient::new(url.clone(), key.clone()) {
            Ok(c) => c,
            Err(e) => {
                self.set_status(format!("Invalid client config: {e}"), true);
                return;
            }
        };

        self.busy_label = Some("Testing Supabase connection...".into());
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = client.ping().await.map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::PingResult { url, key, result });
        });
    }

    fn handle_auth_key(&mut self, key: KeyEvent) {
        if self.busy_label.is_some() {
            return;
        }
        match key.code {
            KeyCode::F(1) => {
                self.setup_url = TextInput::from_string(self.config.supabase_url.clone());
                self.setup_key = TextInput::from_string(self.config.supabase_anon_key.clone());
                self.setup_field = SetupField::Url;
                self.screen = Screen::Setup;
            }
            KeyCode::Char('s') | KeyCode::Char('S')
                if key.modifiers.contains(KeyModifiers::CONTROL) =>
            {
                self.setup_url = TextInput::from_string(self.config.supabase_url.clone());
                self.setup_key = TextInput::from_string(self.config.supabase_anon_key.clone());
                self.setup_field = SetupField::Url;
                self.screen = Screen::Setup;
            }
            KeyCode::Char(',') if key.modifiers.contains(KeyModifiers::SUPER) => {
                self.setup_url = TextInput::from_string(self.config.supabase_url.clone());
                self.setup_key = TextInput::from_string(self.config.supabase_anon_key.clone());
                self.setup_field = SetupField::Url;
                self.screen = Screen::Setup;
            }
            KeyCode::F(2) => {
                self.toggle_auth_mode();
            }
            KeyCode::F(3) => {
                self.open_update_modal();
            }
            KeyCode::Char('u') | KeyCode::Char('U')
                if key.modifiers.contains(KeyModifiers::CONTROL) =>
            {
                self.open_update_modal();
            }
            KeyCode::Char('t') | KeyCode::Char('T')
                if key.modifiers.contains(KeyModifiers::CONTROL) =>
            {
                self.toggle_auth_mode();
            }
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Down | KeyCode::Up => {
                self.auth_field = match self.auth_field {
                    AuthField::Username => AuthField::Password,
                    AuthField::Password => AuthField::Username,
                };
            }
            KeyCode::Enter => {
                if self.auth_field == AuthField::Username && self.auth_password.is_empty() {
                    self.auth_field = AuthField::Password;
                } else {
                    self.submit_auth();
                }
            }
            KeyCode::Esc => {
                self.should_quit = true;
            }
            _ => {
                let input = match self.auth_field {
                    AuthField::Username => &mut self.auth_username,
                    AuthField::Password => &mut self.auth_password,
                };
                apply_text_key(input, key);
            }
        }
    }

    fn toggle_auth_mode(&mut self) {
        self.auth_mode = match self.auth_mode {
            AuthMode::Login => AuthMode::Register,
            AuthMode::Register => AuthMode::Login,
        };
    }

    pub fn submit_auth(&mut self) {
        let username = self.auth_username.as_str().trim().to_string();
        let password = self.auth_password.as_str().to_string();

        if username.chars().count() < 3 || username.chars().count() > 24 {
            self.set_status("Username must be 3-24 characters", true);
            return;
        }
        if !username
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-')
        {
            self.set_status("Username: letters, numbers, _, ., - only", true);
            return;
        }
        if password.chars().count() < 4 {
            self.set_status("Password must be at least 4 characters", true);
            return;
        }

        let Some(client) = self.client.clone() else {
            self.screen = Screen::Setup;
            return;
        };

        let mode = self.auth_mode;
        self.busy_label = Some(match mode {
            AuthMode::Login => "Signing in...".into(),
            AuthMode::Register => "Creating account...".into(),
        });

        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = match mode {
                AuthMode::Login => client.login(&username, &password).await,
                AuthMode::Register => client.register(&username, &password).await,
            }
            .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::AuthResult { mode, result });
        });
    }

    fn open_effects(&mut self) {
        self.overlay = Overlay::Effects(self.composer_effect as usize);
    }

    fn select_effect(&mut self, effect: Effect) {
        self.composer_effect = effect;
        self.chat_focus = ChatFocus::Composer;
        self.overlay = Overlay::None;
    }

    fn handle_chat_key(&mut self, key: KeyEvent) {
        if self.sidebar_tab == SidebarTab::Social && key.code == KeyCode::F(2) {
            self.overlay = if matches!(self.overlay, Overlay::SocialMenu(_)) {
                Overlay::None
            } else {
                Overlay::SocialMenu(0)
            };
            return;
        }
        let is_effects_shortcut = key.code == KeyCode::F(4)
            || (key.modifiers.contains(KeyModifiers::CONTROL)
                && matches!(key.code, KeyCode::Char('t') | KeyCode::Char('T')));
        if self.overlay == Overlay::None && is_effects_shortcut && self.can_send_in_active_chat() {
            self.open_effects();
            return;
        }
        match self.overlay.clone() {
            Overlay::Help => {
                self.overlay = Overlay::None;
                return;
            }
            Overlay::Confirm(action) => {
                match key.code {
                    KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                        self.overlay = Overlay::None;
                        self.execute_confirm(action);
                    }
                    KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                        self.overlay = Overlay::None;
                    }
                    _ => {}
                }
                return;
            }
            Overlay::Search => {
                self.handle_search_key(key);
                return;
            }
            Overlay::Requests => {
                self.handle_requests_key(key);
                return;
            }
            Overlay::RoomMembers => {
                self.handle_room_members_key(key);
                return;
            }
            Overlay::CreatePrivateRoom => {
                self.handle_create_private_room_key(key);
                return;
            }
            Overlay::JoinPrivateRoom => {
                self.handle_join_private_room_key(key);
                return;
            }
            Overlay::SetAnnouncement => {
                self.handle_set_announcement_key(key);
                return;
            }
            Overlay::SendImages => {
                self.handle_send_images_key(key);
                return;
            }
            Overlay::ImageViewer => {
                self.handle_image_viewer_key(key);
                return;
            }
            Overlay::SendFiles => {
                self.handle_send_files_key(key);
                return;
            }
            Overlay::MyFiles => {
                self.handle_my_files_key(key);
                return;
            }
            Overlay::Settings => {
                self.handle_settings_key(key);
                return;
            }
            Overlay::Effects(index) => {
                match key.code {
                    KeyCode::Up => self.overlay = Overlay::Effects(index.saturating_sub(1)),
                    KeyCode::Down => self.overlay = Overlay::Effects((index + 1).min(Effect::ALL.len() - 1)),
                    KeyCode::Enter => self.select_effect(Effect::ALL[index]),
                    KeyCode::Esc => self.overlay = Overlay::None,
                    _ => {}
                }
                return;
            }
            Overlay::SocialMenu(index) => {
                let entries = self.social_menu_entries();
                let len = entries.len();
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => {
                        let prev = if index == 0 {
                            len.saturating_sub(1)
                        } else {
                            index - 1
                        };
                        self.overlay = Overlay::SocialMenu(prev);
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        let next = if len == 0 { 0 } else { (index + 1) % len };
                        self.overlay = Overlay::SocialMenu(next);
                    }
                    KeyCode::Enter => {
                        if let Some(entry) = entries.get(index) {
                            self.execute_social_menu_action(entry.action);
                        } else {
                            self.overlay = Overlay::None;
                        }
                    }
                    KeyCode::Esc | KeyCode::Char('q') => self.overlay = Overlay::None,
                    _ => {}
                }
                return;
            }
            Overlay::DeleteMessage => {
                self.handle_delete_message_key(key);
                return;
            }
            Overlay::None => {}
        }

        match self.chat_focus {
            ChatFocus::Composer => {
                if self.sidebar_tab == SidebarTab::Social {
                    self.handle_social_composer_key(key);
                } else {
                    self.handle_composer_key(key);
                }
            }
            ChatFocus::Sidebar => self.handle_normal_chat_key(key),
        }
    }

    fn handle_normal_chat_key(&mut self, key: KeyEvent) {
        if self.sidebar_tab == SidebarTab::Social {
            match key.code {
                KeyCode::Char('?') => {
                    self.overlay = Overlay::Help;
                    return;
                }
                KeyCode::Char('q') => {
                    self.should_quit = true;
                    return;
                }
                KeyCode::Char('1') => {
                    self.switch_sidebar_tab(SidebarTab::Friends);
                    return;
                }
                KeyCode::Char('2') => {
                    self.switch_sidebar_tab(SidebarTab::Rooms);
                    return;
                }
                KeyCode::Char('3') => {
                    self.switch_sidebar_tab(SidebarTab::Private);
                    return;
                }
                KeyCode::Char('4') => {
                    return;
                }
                KeyCode::Char('h') | KeyCode::Left => {
                    if self.social.opened_post_id.is_some() {
                        self.social_close_post();
                    } else {
                        self.switch_sidebar_tab(SidebarTab::Friends);
                    }
                    return;
                }
                KeyCode::Char('/') | KeyCode::Char('s') => {
                    self.open_search_overlay();
                    return;
                }
                KeyCode::Char('f') => {
                    self.open_requests_overlay();
                    return;
                }
                KeyCode::Char('M') => {
                    self.open_my_files_overlay();
                    return;
                }
                KeyCode::Char('S') | KeyCode::Char(',') => {
                    self.open_settings_overlay();
                    return;
                }
                KeyCode::Char('U') => {
                    self.open_update_modal();
                    return;
                }
                KeyCode::Char('L') => {
                    self.overlay = Overlay::Confirm(ConfirmAction::Logout);
                    return;
                }
                _ => {
                    self.handle_social_normal_key(key);
                    return;
                }
            }
        }
        match key.code {
            KeyCode::Char('?') => self.overlay = Overlay::Help,
            KeyCode::Esc => {
                self.chat_selection = None;
                self.chat_drag_anchor = None;
            }
            KeyCode::Char('y') => {
                if self.chat_selection.is_some() {
                    self.copy_chat_selection(true);
                }
            }
            KeyCode::Char('q') => self.should_quit = true,
            KeyCode::Char('1') => self.switch_sidebar_tab(SidebarTab::Friends),
            KeyCode::Char('2') => self.switch_sidebar_tab(SidebarTab::Rooms),
            KeyCode::Char('3') => self.switch_sidebar_tab(SidebarTab::Private),
            KeyCode::Char('4') => self.switch_sidebar_tab(SidebarTab::Social),
            KeyCode::Char('h') | KeyCode::Left => {
                let next = match self.sidebar_tab {
                    SidebarTab::Friends => SidebarTab::Rooms,
                    SidebarTab::Rooms => SidebarTab::Private,
                    SidebarTab::Private => SidebarTab::Social,
                    SidebarTab::Social => SidebarTab::Friends,
                };
                self.switch_sidebar_tab(next);
            }
            KeyCode::Char('/') | KeyCode::Char('s') => self.open_search_overlay(),
            KeyCode::Char('f') => self.open_requests_overlay(),
            KeyCode::Char('n') => self.open_create_private_room_overlay(),
            KeyCode::Char('J') => self.open_join_private_room_overlay(),
            KeyCode::Char('p') => self.open_send_images_overlay(),
            _ if is_paste_shortcut(key) => {
                self.paste_from_system_clipboard();
            }
            KeyCode::Char('v') => self.open_image_viewer_overlay(),
            KeyCode::Char('F') => self.open_send_files_overlay(),
            KeyCode::Char('M') => self.open_my_files_overlay(),
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.chat_selection = None;
                self.chat_scroll_from_bottom = self.chat_scroll_from_bottom.saturating_add(12);
                self.maybe_trigger_infinite_scroll();
            }
            KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.chat_selection = None;
                self.chat_scroll_from_bottom = self.chat_scroll_from_bottom.saturating_sub(12);
            }
            KeyCode::Char('u') => self.toggle_chat_ui_style(),
            KeyCode::Char('S') | KeyCode::Char(',') => self.open_settings_overlay(),
            KeyCode::Char('a') => {
                if self.active_room().is_some_and(|r| r.is_owner) {
                    self.open_set_announcement_overlay();
                } else if self.sidebar_tab == SidebarTab::Private {
                    self.set_status("Chỉ chủ phòng mới có quyền đặt thông báo ghim", true);
                }
            }
            KeyCode::Char('m') => {
                if matches!(self.sidebar_tab, SidebarTab::Rooms | SidebarTab::Private) {
                    self.open_room_members_overlay();
                }
            }
            KeyCode::Char('r') => {
                self.trigger_poll();
                self.set_status("Refreshed", false);
            }
            KeyCode::Char('R') => {
                self.start_reply_latest();
            }
            KeyCode::Char('U') => {
                self.open_update_modal();
            }
            KeyCode::Char('L') => {
                self.overlay = Overlay::Confirm(ConfirmAction::Logout);
            }
            KeyCode::Char('D') => match self.sidebar_tab {
                SidebarTab::Friends => {
                    if let Some(friend) = self.active_friend().cloned() {
                        self.overlay = Overlay::Confirm(ConfirmAction::RemoveFriend {
                            user_id: friend.user_id,
                            username: friend.username,
                        });
                    }
                }
                SidebarTab::Rooms | SidebarTab::Private => {
                    if let Some(room) = self.active_room().cloned() {
                        if room.is_joined {
                            self.overlay = Overlay::Confirm(ConfirmAction::LeaveRoom {
                                room_id: room.id,
                                name: room.name,
                            });
                        }
                    }
                }
                SidebarTab::Social => {}
            },
            KeyCode::Char('j') | KeyCode::Down => match self.sidebar_tab {
                SidebarTab::Friends => self.select_next_friend(),
                SidebarTab::Rooms => self.select_next_room(),
                SidebarTab::Private => self.select_next_private_room(),
                SidebarTab::Social => {}
            },
            KeyCode::Char('k') | KeyCode::Up => match self.sidebar_tab {
                SidebarTab::Friends => self.select_prev_friend(),
                SidebarTab::Rooms => self.select_prev_room(),
                SidebarTab::Private => self.select_prev_private_room(),
                SidebarTab::Social => {}
            },
            KeyCode::Char('g') => match self.sidebar_tab {
                SidebarTab::Friends => {
                    if !self.overview.friends.is_empty() {
                        self.select_friend_at(0);
                    }
                }
                SidebarTab::Rooms => {
                    if !self.overview.rooms.is_empty() {
                        self.select_room_at(0);
                    }
                }
                SidebarTab::Private => {
                    if !self.overview.private_rooms.is_empty() {
                        self.select_private_room_at(0);
                    }
                }
                SidebarTab::Social => {}
            },
            KeyCode::Char('G') => match self.sidebar_tab {
                SidebarTab::Friends => {
                    if !self.overview.friends.is_empty() {
                        self.select_friend_at(self.overview.friends.len() - 1);
                    }
                }
                SidebarTab::Rooms => {
                    if !self.overview.rooms.is_empty() {
                        self.select_room_at(self.overview.rooms.len() - 1);
                    }
                }
                SidebarTab::Private => {
                    if !self.overview.private_rooms.is_empty() {
                        self.select_private_room_at(self.overview.private_rooms.len() - 1);
                    }
                }
                SidebarTab::Social => {}
            },
            KeyCode::PageUp | KeyCode::Char('[') => {
                self.chat_selection = None;
                self.chat_scroll_from_bottom = self.chat_scroll_from_bottom.saturating_add(12);
                self.maybe_trigger_infinite_scroll();
            }
            KeyCode::PageDown | KeyCode::Char(']') => {
                self.chat_selection = None;
                self.chat_scroll_from_bottom = self.chat_scroll_from_bottom.saturating_sub(12);
            }
            KeyCode::Home => {
                self.chat_selection = None;
                self.chat_scroll_from_bottom = self.chat_max_scroll.saturating_add(1);
                self.maybe_trigger_infinite_scroll();
            }
            KeyCode::End | KeyCode::Char('e') => {
                self.chat_selection = None;
                self.chat_scroll_from_bottom = 0;
            }
            KeyCode::Char('i')
            | KeyCode::Enter
            | KeyCode::Tab
            | KeyCode::Char('l')
            | KeyCode::Right => match self.sidebar_tab {
                SidebarTab::Friends => {
                    if self.active_friend_id.is_some() {
                        self.chat_focus = ChatFocus::Composer;
                    } else {
                        self.set_status(
                            "Nhấn / tìm bạn, 2 vào Máy chủ, hoặc 3 vào Phòng riêng!",
                            false,
                        );
                    }
                }
                SidebarTab::Rooms => {
                    if let Some(room) = self.active_room().cloned() {
                        if room.is_joined {
                            if room.is_muted {
                                self.set_status("Bạn đang bị cấm chat (Muted) trong phòng này", true);
                            } else {
                                self.chat_focus = ChatFocus::Composer;
                            }
                        } else if key.code == KeyCode::Enter || key.code == KeyCode::Char('i') {
                            self.join_active_room();
                        } else {
                            self.set_status(
                                format!("Nhấn Enter để tham gia {}", room.name),
                                false,
                            );
                        }
                    }
                }
                SidebarTab::Private => {
                    if let Some(room) = self.active_room().cloned() {
                        if room.is_muted {
                            self.set_status("Bạn đang bị chủ phòng cấm chat (Muted)", true);
                        } else {
                            self.chat_focus = ChatFocus::Composer;
                        }
                    } else {
                        self.set_status("Nhấn n để tạo phòng riêng hoặc J để nhập mã 6 ký tự!", false);
                    }
                }
                SidebarTab::Social => {}
            },
            _ => {}
        }
    }

    fn handle_composer_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('p') | KeyCode::Char('P')
                if key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER) =>
            {
                self.chat_focus = ChatFocus::Sidebar;
                self.open_send_images_overlay();
            }
            KeyCode::Char('f') | KeyCode::Char('F')
                if key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER) =>
            {
                self.chat_focus = ChatFocus::Sidebar;
                self.open_send_files_overlay();
            }
            _ if is_paste_shortcut(key) => {
                self.paste_from_system_clipboard();
            }
            KeyCode::Char('r') | KeyCode::Char('R')
                if key.modifiers.contains(KeyModifiers::CONTROL) =>
            {
                if self.replying_to.is_some() {
                    self.cycle_reply_target(-1);
                } else {
                    self.start_reply_latest();
                }
            }
            KeyCode::Char('n') | KeyCode::Char('N')
                if key.modifiers.contains(KeyModifiers::CONTROL) =>
            {
                if self.replying_to.is_some() {
                    self.cycle_reply_target(1);
                }
            }
            KeyCode::Up if key.modifiers.contains(KeyModifiers::ALT) => {
                self.cycle_reply_target(-1);
            }
            KeyCode::Down if key.modifiers.contains(KeyModifiers::ALT) => {
                self.cycle_reply_target(1);
            }
            KeyCode::Up if key.modifiers.contains(KeyModifiers::SHIFT) => {
                self.composer.select_up();
            }
            KeyCode::Down if key.modifiers.contains(KeyModifiers::SHIFT) => {
                self.composer.select_down();
            }
            KeyCode::Up => {
                self.composer.move_up();
            }
            KeyCode::Down => {
                self.composer.move_down();
            }
            KeyCode::Left if key.modifiers.contains(KeyModifiers::SUPER) => {
                if key.modifiers.contains(KeyModifiers::SHIFT) {
                    self.composer.select_line_home();
                } else {
                    self.composer.move_line_home();
                }
            }
            KeyCode::Right if key.modifiers.contains(KeyModifiers::SUPER) => {
                if key.modifiers.contains(KeyModifiers::SHIFT) {
                    self.composer.select_line_end();
                } else {
                    self.composer.move_line_end();
                }
            }
            KeyCode::Home if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                if key.modifiers.contains(KeyModifiers::SHIFT) {
                    self.composer.select_line_home();
                } else {
                    self.composer.move_line_home();
                }
            }
            KeyCode::End if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                if key.modifiers.contains(KeyModifiers::SHIFT) {
                    self.composer.select_line_end();
                } else {
                    self.composer.move_line_end();
                }
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.chat_scroll_from_bottom = self.chat_scroll_from_bottom.saturating_add(6);
                self.maybe_trigger_infinite_scroll();
            }
            KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.chat_scroll_from_bottom = self.chat_scroll_from_bottom.saturating_sub(6);
            }
            KeyCode::Esc => {
                if self.composer.has_selection() {
                    self.composer.clear_selection();
                } else if self.editing_message.is_some() {
                    self.cancel_edit_message();
                } else if self.replying_to.is_some() {
                    self.replying_to = None;
                } else {
                    self.chat_focus = ChatFocus::Sidebar;
                }
            }
            KeyCode::Tab => {
                self.chat_focus = ChatFocus::Sidebar;
            }
            KeyCode::PageUp => {
                self.chat_scroll_from_bottom = self.chat_scroll_from_bottom.saturating_add(6);
            }
            KeyCode::PageDown => {
                self.chat_scroll_from_bottom = self.chat_scroll_from_bottom.saturating_sub(6);
            }
            KeyCode::Enter
                if key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::SHIFT | KeyModifiers::ALT) =>
            {
                self.composer.insert_newline();
                if !self.composer.as_str().trim().is_empty() {
                    self.notify_typing_activity();
                }
            }
            KeyCode::Char('j') | KeyCode::Char('J')
                if key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                self.composer.insert_newline();
                if !self.composer.as_str().trim().is_empty() {
                    self.notify_typing_activity();
                }
            }
            KeyCode::Char('\n') => {
                self.composer.insert_newline();
                if !self.composer.as_str().trim().is_empty() {
                    self.notify_typing_activity();
                }
            }
            KeyCode::Enter => {
                self.send_composer_message();
            }
            _ => {
                let before = self.composer.as_str().to_string();
                apply_text_key(&mut self.composer, key);
                if self.composer.as_str() != before {
                    if self.composer.as_str().trim().is_empty() {
                        self.stop_typing_if_needed();
                    } else {
                        self.notify_typing_activity();
                    }
                }
            }
        }
    }

    fn handle_search_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.overlay = Overlay::None;
            }
            KeyCode::Down => {
                if !self.search_results.is_empty() {
                    self.search_selected = (self.search_selected + 1) % self.search_results.len();
                }
            }
            KeyCode::Up => {
                if !self.search_results.is_empty() {
                    self.search_selected = if self.search_selected == 0 {
                        self.search_results.len() - 1
                    } else {
                        self.search_selected - 1
                    };
                }
            }
            KeyCode::Char('j') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                if !self.search_results.is_empty() {
                    self.search_selected = (self.search_selected + 1) % self.search_results.len();
                }
            }
            KeyCode::Char('k') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                if !self.search_results.is_empty() {
                    self.search_selected = if self.search_selected == 0 {
                        self.search_results.len() - 1
                    } else {
                        self.search_selected - 1
                    };
                }
            }
            KeyCode::Enter => {
                self.activate_selected_search_user();
            }
            _ => {
                let before = self.search_input.as_str().to_string();
                apply_text_key(&mut self.search_input, key);
                if self.search_input.as_str() != before {
                    self.trigger_search();
                }
            }
        }
    }

    fn handle_requests_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.overlay = Overlay::None;
            }
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Char('h') | KeyCode::Char('l') | KeyCode::Left | KeyCode::Right => {
                self.requests_tab = match self.requests_tab {
                    RequestsTab::Incoming => RequestsTab::Outgoing,
                    RequestsTab::Outgoing => RequestsTab::Incoming,
                };
                self.requests_selected = 0;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                let len = self.current_requests().len();
                if len > 0 {
                    self.requests_selected = (self.requests_selected + 1) % len;
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                let len = self.current_requests().len();
                if len > 0 {
                    self.requests_selected = if self.requests_selected == 0 {
                        len - 1
                    } else {
                        self.requests_selected - 1
                    };
                }
            }
            KeyCode::Char('a') | KeyCode::Enter => {
                if self.requests_tab == RequestsTab::Incoming {
                    self.respond_selected_request(true);
                }
            }
            KeyCode::Char('x') | KeyCode::Char('d') | KeyCode::Delete => {
                self.respond_selected_request(false);
            }
            _ => {}
        }
    }

    pub fn open_search_overlay(&mut self) {
        self.overlay = Overlay::Search;
        self.search_input.clear();
        self.search_selected = 0;
        self.trigger_search();
    }

    pub fn open_requests_overlay(&mut self) {
        self.overlay = Overlay::Requests;
        self.requests_tab = if !self.overview.incoming_requests.is_empty()
            || self.overview.outgoing_requests.is_empty()
        {
            RequestsTab::Incoming
        } else {
            RequestsTab::Outgoing
        };
        self.requests_selected = 0;
        self.trigger_poll();
    }

    fn trigger_search(&mut self) {
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        let query = self.search_input.as_str().to_string();
        self.search_loading = true;
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = client
                .search_users(&session.token, &query)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::SearchResults { query, result });
        });
    }

    fn activate_selected_search_user(&mut self) {
        let Some(item) = self.search_results.get(self.search_selected).cloned() else {
            return;
        };
        match item.relation {
            UserRelation::Friends => {
                // Jump straight to chatting with this friend
                self.overlay = Overlay::None;
                if let Some(pos) = self
                    .overview
                    .friends
                    .iter()
                    .position(|f| f.user_id == item.user_id)
                {
                    self.select_friend_at(pos);
                    self.chat_focus = ChatFocus::Composer;
                }
            }
            UserRelation::Outgoing => {
                self.set_status(format!("Request to @{} is already pending", item.username), false);
            }
            UserRelation::None | UserRelation::Incoming => {
                let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
                    return;
                };
                let tx = self.tx.clone();
                let username = item.username.clone();
                tokio::spawn(async move {
                    let result = client
                        .send_friend_request(&session.token, item.user_id)
                        .await
                        .map(|r| r.status)
                        .map_err(|e| e.to_string());
                    let _ = tx.send(BackendEvent::FriendRequestSent { username, result });
                });
            }
        }
    }

    fn respond_selected_request(&mut self, accept: bool) {
        let Some(item) = self.current_requests().get(self.requests_selected).cloned() else {
            return;
        };
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        let tx = self.tx.clone();
        let msg = if accept {
            format!("Accepted friend request from @{}", item.username)
        } else if self.requests_tab == RequestsTab::Incoming {
            format!("Declined request from @{}", item.username)
        } else {
            format!("Cancelled request to @{}", item.username)
        };
        tokio::spawn(async move {
            let result = client
                .respond_friend_request(&session.token, item.friendship_id, accept)
                .await
                .map(|_| ())
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::FriendRequestResponded {
                message: msg,
                result,
            });
        });
    }

    fn execute_confirm(&mut self, action: ConfirmAction) {
        match action {
            ConfirmAction::Logout => {
                self.force_logout("Logged out.");
            }
            ConfirmAction::RemoveFriend { user_id, username } => {
                let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
                    return;
                };
                let tx = self.tx.clone();
                tokio::spawn(async move {
                    let result = client
                        .remove_friend(&session.token, user_id)
                        .await
                        .map_err(|e| e.to_string());
                    let _ = tx.send(BackendEvent::FriendRemoved { username, result });
                });
            }
            ConfirmAction::LeaveRoom { room_id, name } => {
                let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
                    return;
                };
                let tx = self.tx.clone();
                tokio::spawn(async move {
                    let result = client
                        .leave_room(&session.token, room_id)
                        .await
                        .map_err(|e| e.to_string());
                    let _ = tx.send(BackendEvent::RoomLeft {
                        room_id,
                        room_name: name,
                        result,
                    });
                });
            }
            ConfirmAction::DeleteSocialPost { post_id } => {
                self.social_delete_post(post_id);
            }
            ConfirmAction::DeleteSocialComment {
                post_id,
                comment_id,
            } => {
                self.social_delete_comment(post_id, comment_id);
            }
        }
    }

    fn send_composer_message(&mut self) {
        if self.editing_message.is_some() {
            self.submit_edit_message();
            return;
        }
        let content = self.composer.as_str().trim().to_string();
        if content.is_empty() {
            return;
        }
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };

        let content = self.composer_effect.encode(&content);
        match self.sidebar_tab {
            SidebarTab::Friends => {
                let Some(friend_id) = self.active_friend_id else {
                    return;
                };
                let Some(dm_key) = self.dm_key_for(friend_id) else {
                    let fname = self
                        .active_friend()
                        .map(|f| f.username.as_str())
                        .unwrap_or("bạn bè");
                    self.set_status(
                        format!(
                            "@{fname} chưa đăng nhập EChat v0.6.0 (chưa có khóa E2EE). Hãy nhắc @{fname} cập nhật & đăng nhập lại!"
                        ),
                        true,
                    );
                    return;
                };
                let encrypted = match crypto::encrypt_text(&dm_key, &content) {
                    Ok(c) => c,
                    Err(e) => {
                        self.set_status(format!("Lỗi mã hóa tin nhắn: {e}"), true);
                        return;
                    }
                };
                let reply_to_id = self.replying_to.take().map(|r| r.message_id);
                self.composer.clear();
                self.composer_effect = Effect::Plain;
                self.typing_active = false;
                self.typing_target = None;
                let tx = self.tx.clone();
                tokio::spawn(async move {
                    let result = client
                        .send_message(&session.token, friend_id, &encrypted, reply_to_id)
                        .await
                        .map_err(|e| e.to_string());
                    let _ = tx.send(BackendEvent::MessageSent { friend_id, result });
                });
            }
            SidebarTab::Rooms | SidebarTab::Private => {
                let Some(room) = self.active_room().cloned() else {
                    return;
                };
                if !room.is_joined {
                    self.set_status(format!("Nhấn Enter để tham gia {} trước", room.name), true);
                    return;
                }
                if room.is_muted {
                    self.set_status("Bạn đang bị chủ phòng cấm chat (Muted)", true);
                    return;
                }
                let Some(room_key) = self.room_key_for(room.id) else {
                    self.set_status("Đang đồng bộ khóa mã hóa phòng, thử lại sau 1 giây...", true);
                    self.trigger_poll();
                    return;
                };
                let encrypted = match crypto::encrypt_text(&room_key, &content) {
                    Ok(c) => c,
                    Err(e) => {
                        self.set_status(format!("Lỗi mã hóa tin nhắn phòng: {e}"), true);
                        return;
                    }
                };
                let room_id = room.id;
                let reply_to_id = self.replying_to.take().map(|r| r.message_id);
                self.composer.clear();
                self.composer_effect = Effect::Plain;
                self.typing_active = false;
                self.typing_target = None;
                let tx = self.tx.clone();
                tokio::spawn(async move {
                    let result = client
                        .send_room_message(&session.token, room_id, &encrypted, reply_to_id)
                        .await
                        .map_err(|e| e.to_string());
                    let _ = tx.send(BackendEvent::RoomMessageSent { room_id, result });
                });
            }
            SidebarTab::Social => {}
        }
    }

    pub fn switch_sidebar_tab(&mut self, tab: SidebarTab) {
        if self.sidebar_tab == tab {
            return;
        }
        self.sidebar_tab = tab;
        self.chat_focus = ChatFocus::Sidebar;
        self.chat_scroll_from_bottom = 0;
        self.chat_selection = None;
        self.chat_drag_anchor = None;
        self.replying_to = None;
        self.cancel_edit_message();
        self.stop_typing_if_needed();
        match tab {
            SidebarTab::Friends => {
                if let Some(fid) = self.active_friend_id {
                    self.load_messages_for(fid, !self.messages_by_friend.contains_key(&fid));
                }
            }
            SidebarTab::Rooms | SidebarTab::Private => {
                if let Some(room) = self.active_room().cloned() {
                    if room.is_joined {
                        self.load_room_messages_for(
                            room.id,
                            !self.room_messages.contains_key(&room.id),
                        );
                    }
                }
            }
            SidebarTab::Social => {
                if !self.social.loaded_once {
                    self.load_social_posts(true);
                }
            }
        }
    }

    pub fn select_next_private_room(&mut self) {
        if self.overview.private_rooms.is_empty() {
            return;
        }
        let next = (self.selected_private_idx + 1) % self.overview.private_rooms.len();
        self.select_private_room_at(next);
    }

    pub fn select_prev_private_room(&mut self) {
        if self.overview.private_rooms.is_empty() {
            return;
        }
        let prev = if self.selected_private_idx == 0 {
            self.overview.private_rooms.len() - 1
        } else {
            self.selected_private_idx - 1
        };
        self.select_private_room_at(prev);
    }

    pub fn select_private_room_at(&mut self, idx: usize) {
        if let Some(room) = self.overview.private_rooms.get(idx).cloned() {
            self.selected_private_idx = idx;
            let changed = self.active_private_room_id != Some(room.id);
            self.active_private_room_id = Some(room.id);
            if changed {
                self.chat_scroll_from_bottom = 0;
                self.replying_to = None;
                self.cancel_edit_message();
                self.load_room_messages_for(room.id, !self.room_messages.contains_key(&room.id));
            }
        }
    }

    pub fn open_create_private_room_overlay(&mut self) {
        self.overlay = Overlay::CreatePrivateRoom;
        self.create_room_name.clear();
        self.create_room_desc.clear();
        self.create_room_field = CreateRoomField::Name;
    }

    pub fn open_join_private_room_overlay(&mut self) {
        self.overlay = Overlay::JoinPrivateRoom;
        self.join_code_input.clear();
    }

    pub fn open_set_announcement_overlay(&mut self) {
        let current = self
            .active_room()
            .map(|r| r.announcement.clone())
            .unwrap_or_default();
        self.announcement_input = TextInput::from_string(current);
        self.overlay = Overlay::SetAnnouncement;
    }

    fn handle_create_private_room_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.overlay = Overlay::None,
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Down | KeyCode::Up => {
                self.create_room_field = match self.create_room_field {
                    CreateRoomField::Name => CreateRoomField::Description,
                    CreateRoomField::Description => CreateRoomField::Name,
                };
            }
            KeyCode::Enter => {
                if self.create_room_field == CreateRoomField::Name
                    && self.create_room_name.as_str().trim().len() < 2
                {
                    self.set_status("Tên phòng phải từ 2 đến 40 ký tự", true);
                    return;
                }
                self.submit_create_private_room();
            }
            _ => {
                let input = match self.create_room_field {
                    CreateRoomField::Name => &mut self.create_room_name,
                    CreateRoomField::Description => &mut self.create_room_desc,
                };
                apply_text_key(input, key);
            }
        }
    }

    fn submit_create_private_room(&mut self) {
        let name = self.create_room_name.as_str().trim().to_string();
        let desc = self.create_room_desc.as_str().trim().to_string();
        if name.chars().count() < 2 || name.chars().count() > 40 {
            self.set_status("Tên phòng phải từ 2 đến 40 ký tự", true);
            return;
        }
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        self.busy_label = Some("Đang tạo phòng riêng...".into());
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = client
                .create_private_room(&session.token, &name, &desc)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::PrivateRoomCreated { result });
        });
    }

    fn handle_join_private_room_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.overlay = Overlay::None,
            KeyCode::Enter => self.submit_join_private_room(),
            KeyCode::Char(c)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                if c.is_ascii_alphanumeric() && self.join_code_input.as_str().len() < 6 {
                    self.join_code_input.insert_char(c.to_ascii_uppercase());
                }
            }
            _ => apply_text_key(&mut self.join_code_input, key),
        }
    }

    fn submit_join_private_room(&mut self) {
        let code = self.join_code_input.as_str().trim().to_ascii_uppercase();
        if code.len() != 6 || !code.chars().all(|c| c.is_ascii_alphanumeric()) {
            self.set_status("Mã phòng phải gồm đúng 6 ký tự chữ và số", true);
            return;
        }
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        self.busy_label = Some(format!("Đang vào phòng mã {code}..."));
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = client
                .join_private_room(&session.token, &code)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::PrivateRoomJoined { result });
        });
    }

    fn handle_set_announcement_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.overlay = Overlay::None,
            KeyCode::Enter => {
                let Some(room) = self.active_room().cloned() else {
                    self.overlay = Overlay::None;
                    return;
                };
                let text = self.announcement_input.as_str().trim().to_string();
                if text.chars().count() > 300 {
                    self.set_status("Thông báo ghim tối đa 300 ký tự", true);
                    return;
                }
                let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
                    return;
                };
                self.busy_label = Some("Đang lưu thông báo ghim...".into());
                let tx = self.tx.clone();
                let room_id = room.id;
                tokio::spawn(async move {
                    let result = client
                        .set_room_announcement(&session.token, room_id, &text)
                        .await
                        .map_err(|e| e.to_string());
                    let _ = tx.send(BackendEvent::RoomAnnouncementUpdated { room_id, result });
                });
            }
            _ => apply_text_key(&mut self.announcement_input, key),
        }
    }

    pub fn open_send_images_overlay(&mut self) {
        if self.sidebar_tab == SidebarTab::Social {
            self.chat_focus = ChatFocus::Composer;
            self.social_launch_image_picker();
            return;
        }
        let can_send = match self.sidebar_tab {
            SidebarTab::Friends => self.active_friend_id.is_some(),
            SidebarTab::Rooms | SidebarTab::Private => self
                .active_room()
                .is_some_and(|r| r.is_joined && !r.is_muted),
            SidebarTab::Social => false,
        };
        if !can_send {
            self.set_status(
                "Hãy chọn bạn bè hoặc tham gia phòng (không bị mute) trước khi gửi ảnh",
                true,
            );
            return;
        }
        self.overlay = Overlay::SendImages;
        self.image_transfer_status = None;
        if self.pending_images.is_empty() {
            self.launch_native_image_picker();
        }
    }

    pub fn launch_native_image_picker(&mut self) {
        if self.pending_images.len() >= MAX_IMAGES_PER_SEND {
            self.set_status(format!("Đã đủ tối đa {MAX_IMAGES_PER_SEND} ảnh / lần gửi"), true);
            return;
        }
        let remaining = MAX_IMAGES_PER_SEND - self.pending_images.len();
        self.busy_label = Some("Đang mở cửa sổ chọn ảnh...".into());
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let paths = media::pick_image_files_dialog();
            let mut added = Vec::new();
            let mut errors = Vec::new();
            if paths.len() > remaining {
                errors.push(format!(
                    "Chỉ nhận tối đa {MAX_IMAGES_PER_SEND} ảnh/lần (đã lấy {remaining} ảnh đầu)"
                ));
            }
            for p in paths.into_iter().take(remaining) {
                match media::prepare_image(&p) {
                    Ok(img) => added.push(img),
                    Err(e) => errors.push(e.to_string()),
                }
            }
            let _ = tx.send(BackendEvent::ImagesPrepared { added, errors });
        });
    }

    pub fn prepare_and_add_images(&mut self, paths: Vec<PathBuf>) {
        if self.pending_images.len() >= MAX_IMAGES_PER_SEND {
            self.set_status(format!("Đã đủ tối đa {MAX_IMAGES_PER_SEND} ảnh / lần gửi"), true);
            return;
        }
        let remaining = MAX_IMAGES_PER_SEND - self.pending_images.len();
        self.busy_label = Some("Đang tối ưu preview ảnh...".into());
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let mut added = Vec::new();
            let mut errors = Vec::new();
            for p in paths.into_iter().take(remaining) {
                match media::prepare_image(&p) {
                    Ok(img) => added.push(img),
                    Err(e) => errors.push(e.to_string()),
                }
            }
            let _ = tx.send(BackendEvent::ImagesPrepared { added, errors });
        });
    }

    fn handle_send_images_key(&mut self, key: KeyEvent) {
        if self.image_upload_busy {
            return;
        }
        match key.code {
            KeyCode::Esc => {
                self.overlay = Overlay::None;
                self.image_transfer_status = None;
            }
            KeyCode::Char('o') | KeyCode::Char('O')
                if key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER) =>
            {
                self.launch_native_image_picker();
            }
            _ if is_paste_shortcut(key) => {
                self.paste_from_system_clipboard();
            }
            KeyCode::Down => {
                if !self.pending_images.is_empty() {
                    self.pending_image_selected =
                        (self.pending_image_selected + 1) % self.pending_images.len();
                }
            }
            KeyCode::Up => {
                if !self.pending_images.is_empty() {
                    self.pending_image_selected = if self.pending_image_selected == 0 {
                        self.pending_images.len() - 1
                    } else {
                        self.pending_image_selected - 1
                    };
                }
            }
            KeyCode::Delete => {
                self.remove_selected_pending_image();
            }
            KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.remove_selected_pending_image();
            }
            KeyCode::Backspace if self.image_caption_input.is_empty() => {
                self.remove_selected_pending_image();
            }
            KeyCode::Enter => {
                self.submit_send_images();
            }
            _ => apply_text_key(&mut self.image_caption_input, key),
        }
    }

    fn remove_selected_pending_image(&mut self) {
        if !self.pending_images.is_empty() {
            self.pending_images.remove(self.pending_image_selected);
            if self.pending_images.is_empty() {
                self.pending_image_selected = 0;
            } else {
                self.pending_image_selected =
                    self.pending_image_selected.min(self.pending_images.len() - 1);
            }
        }
    }

    fn submit_send_images(&mut self) {
        if self.pending_images.is_empty() {
            self.set_status("Chưa chọn ảnh nào! Nhấn Ctrl+O để chọn tối đa 9 ảnh.", true);
            return;
        }
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };

        let target_dm = if self.sidebar_tab == SidebarTab::Friends {
            self.active_friend_id
        } else {
            None
        };
        let target_room = if matches!(self.sidebar_tab, SidebarTab::Rooms | SidebarTab::Private) {
            self.active_room().map(|r| r.id)
        } else {
            None
        };

        if target_dm.is_none() && target_room.is_none() {
            return;
        }

        let images = self.pending_images.clone();
        let raw_caption = self.image_caption_input.as_str().trim().to_string();
        let caption = match self.encrypt_caption_for_target(target_dm, target_room, &raw_caption) {
            Ok(c) => c,
            Err(msg) => {
                self.set_status(msg, true);
                return;
            }
        };
        let total_imgs = images.len();
        let reply_to_id = self.replying_to.take().map(|r| r.message_id);
        self.image_upload_busy = true;
        self.image_transfer_status = Some(format!("Đang tải ảnh 1/{total_imgs}..."));

        let tx = self.tx.clone();
        tokio::spawn(async move {
            let mut uploaded_ids = Vec::with_capacity(total_imgs);
            for (idx, img) in images.iter().enumerate() {
                let n = idx + 1;
                let _ = tx.send(BackendEvent::ImageTransferProgress {
                    text: format!(
                        "Đang tải ảnh {n}/{total_imgs}: {} ({})...",
                        img.filename,
                        media::format_bytes(img.original_bytes.len())
                    ),
                });
                let tx_prog = tx.clone();
                let fname = img.filename.clone();
                match client
                    .upload_prepared_image(&session.token, img, |chunk_done, chunk_total| {
                        let _ = tx_prog.send(BackendEvent::ImageTransferProgress {
                            text: format!(
                                "Đang tải ảnh {n}/{total_imgs}: {fname} (phần {chunk_done}/{chunk_total})..."
                            ),
                        });
                    })
                    .await
                {
                    Ok(att_id) => uploaded_ids.push(att_id),
                    Err(e) => {
                        let _ = tx.send(BackendEvent::ImageBatchSent {
                            result: Err(format!("Ảnh {n}/{total_imgs} ({fname}): {e}")),
                        });
                        return;
                    }
                }
            }

            let _ = tx.send(BackendEvent::ImageTransferProgress {
                text: "Đang gắn ảnh vào tin nhắn...".to_string(),
            });

            if let Some(friend_id) = target_dm {
                match client
                    .send_message_with_attachments(
                        &session.token,
                        friend_id,
                        &caption,
                        &uploaded_ids,
                        reply_to_id,
                    )
                    .await
                {
                    Ok(msg) => {
                        let _ = tx.send(BackendEvent::MessageSent {
                            friend_id,
                            result: Ok(msg),
                        });
                        let _ = tx.send(BackendEvent::ImageBatchSent {
                            result: Ok(format!("✓ Đã gửi {total_imgs} ảnh (giữ nguyên chất lượng gốc)")),
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(BackendEvent::ImageBatchSent {
                            result: Err(e.to_string()),
                        });
                    }
                }
            } else if let Some(room_id) = target_room {
                match client
                    .send_room_message_with_attachments(
                        &session.token,
                        room_id,
                        &caption,
                        &uploaded_ids,
                        reply_to_id,
                    )
                    .await
                {
                    Ok(msg) => {
                        let _ = tx.send(BackendEvent::RoomMessageSent {
                            room_id,
                            result: Ok(msg),
                        });
                        let _ = tx.send(BackendEvent::ImageBatchSent {
                            result: Ok(format!("✓ Đã gửi {total_imgs} ảnh (giữ nguyên chất lượng gốc)")),
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(BackendEvent::ImageBatchSent {
                            result: Err(e.to_string()),
                        });
                    }
                }
            }
        });
    }

    pub fn open_image_viewer_overlay(&mut self) {
        self.open_image_viewer_at(None);
    }

    pub fn open_image_viewer_at(&mut self, target_attachment_id: Option<Uuid>) {
        let mut items = Vec::new();
        let my_id = self.session.as_ref().map(|s| s.user_id);

        match self.sidebar_tab {
            SidebarTab::Friends => {
                let peer_name = self
                    .active_friend()
                    .map(|f| f.username.clone())
                    .unwrap_or_else(|| "friend".to_string());
                for msg in self.active_messages().iter().rev() {
                    let img_atts: Vec<&AttachmentMeta> =
                        msg.attachments.iter().filter(|a| a.is_image()).collect();
                    if img_atts.is_empty() {
                        continue;
                    }
                    let sender = if Some(msg.sender_id) == my_id {
                        "You".to_string()
                    } else {
                        peer_name.clone()
                    };
                    let total = img_atts.len();
                    for (pos, att) in img_atts.into_iter().enumerate() {
                        items.push(ViewerImageItem {
                            meta: att.clone(),
                            sender_label: sender.clone(),
                            created_at: msg.created_at,
                            batch_id: msg.id,
                            batch_pos: pos + 1,
                            batch_total: total,
                        });
                    }
                }
            }
            SidebarTab::Rooms | SidebarTab::Private => {
                for msg in self.active_room_messages().iter().rev() {
                    let img_atts: Vec<&AttachmentMeta> =
                        msg.attachments.iter().filter(|a| a.is_image()).collect();
                    if img_atts.is_empty() {
                        continue;
                    }
                    let sender = if Some(msg.sender_id) == my_id {
                        "You".to_string()
                    } else {
                        msg.sender_username.clone()
                    };
                    let total = img_atts.len();
                    for (pos, att) in img_atts.into_iter().enumerate() {
                        items.push(ViewerImageItem {
                            meta: att.clone(),
                            sender_label: sender.clone(),
                            created_at: msg.created_at,
                            batch_id: msg.id,
                            batch_pos: pos + 1,
                            batch_total: total,
                        });
                    }
                }
            }
            SidebarTab::Social => {
                let source_posts: Vec<&SocialPost> = if let Some(open_p) = self.social.opened_post() {
                    vec![open_p]
                } else {
                    self.social.posts.iter().collect()
                };
                for post in source_posts {
                    let img_atts: Vec<&AttachmentMeta> =
                        post.attachments.iter().filter(|a| a.is_image()).collect();
                    if img_atts.is_empty() {
                        continue;
                    }
                    let sender = if Some(post.author_id) == my_id {
                        "You".to_string()
                    } else {
                        post.author_username.clone()
                    };
                    let total = img_atts.len();
                    for (pos, att) in img_atts.into_iter().enumerate() {
                        items.push(ViewerImageItem {
                            meta: att.clone(),
                            sender_label: sender.clone(),
                            created_at: post.created_at,
                            batch_id: post.id,
                            batch_pos: pos + 1,
                            batch_total: total,
                        });
                    }
                }
            }
        }

        if items.is_empty() {
            self.set_status("Cuộc trò chuyện này chưa có ảnh nào! Nhấn p để gửi ảnh.", false);
            return;
        }

        let start_idx = target_attachment_id
            .and_then(|tid| items.iter().position(|it| it.meta.id == tid))
            .unwrap_or(0);

        self.viewer_items = items;
        self.viewer_index = start_idx;
        self.viewer_zoom_pct = 100;
        self.viewer_pan_x_pct = 0;
        self.viewer_pan_y_pct = 0;
        self.viewer_image_state = None;
        self.image_transfer_status = None;
        self.overlay = Overlay::ImageViewer;
        self.ensure_current_viewer_thumb();
    }

    pub fn image_protocol_label(&self) -> &'static str {
        match self.image_picker.protocol_type() {
            ProtocolType::Kitty => "Kitty HD",
            ProtocolType::Iterm2 => "iTerm2 HD",
            ProtocolType::Sixel => "Sixel HD",
            ProtocolType::Halfblocks => "Halfblocks",
        }
    }

    pub fn cycle_image_protocol(&mut self) {
        let next = self.image_picker.protocol_type().next();
        self.image_picker.set_protocol_type(next);
        self.inline_image_protocols.clear();
        self.viewer_image_state = None;
        self.image_transfer_status = Some(format!(
            "Đã chuyển chế độ hiển thị ảnh: {}",
            self.image_protocol_label()
        ));
    }

    pub fn viewer_reset_zoom(&mut self) {
        self.viewer_zoom_pct = 100;
        self.viewer_pan_x_pct = 0;
        self.viewer_pan_y_pct = 0;
    }

    pub fn viewer_zoom_in(&mut self) {
        self.viewer_zoom_pct = match self.viewer_zoom_pct {
            0..=125 => 150,
            126..=175 => 200,
            176..=250 => 300,
            _ => 400,
        };
    }

    pub fn viewer_zoom_out(&mut self) {
        self.viewer_zoom_pct = match self.viewer_zoom_pct {
            351.. => 300,
            251..=350 => 200,
            176..=250 => 150,
            _ => {
                self.viewer_pan_x_pct = 0;
                self.viewer_pan_y_pct = 0;
                100
            }
        };
    }

    pub fn viewer_toggle_zoom(&mut self) {
        if self.viewer_zoom_pct > 100 {
            self.viewer_reset_zoom();
        } else {
            self.viewer_zoom_pct = 200;
            self.viewer_pan_x_pct = 0;
            self.viewer_pan_y_pct = 0;
        }
    }

    fn viewer_pan(&mut self, dx: i16, dy: i16) {
        self.viewer_pan_x_pct = (self.viewer_pan_x_pct + dx).clamp(-50, 50);
        self.viewer_pan_y_pct = (self.viewer_pan_y_pct + dy).clamp(-50, 50);
    }

    fn viewer_step(&mut self, delta: isize) {
        if self.viewer_items.is_empty() {
            return;
        }
        let len = self.viewer_items.len();
        self.viewer_index = if delta < 0 {
            if self.viewer_index == 0 {
                len - 1
            } else {
                self.viewer_index - 1
            }
        } else {
            (self.viewer_index + 1) % len
        };
        self.viewer_reset_zoom();
        self.image_transfer_status = None;
        self.ensure_current_viewer_thumb();
    }

    pub fn open_current_hd_preview(&mut self) {
        let Some(item) = self.viewer_items.get(self.viewer_index).cloned() else {
            return;
        };
        if let Some(thumb) = self.thumb_cache.get(&item.meta.id) {
            match media::open_preview_in_os(item.meta.id, thumb) {
                Ok(_) => {
                    self.image_transfer_status = Some(
                        if cfg!(target_os = "macos") {
                            "✓ Đã mở bản xem HD sắc nét trong Preview"
                        } else {
                            "✓ Đã mở bản xem HD sắc nét trong Windows Photos"
                        }
                        .into(),
                    );
                }
                Err(e) => self.set_status(format!("Không mở được ảnh HD: {e}"), true),
            }
        } else {
            self.ensure_current_viewer_thumb();
            self.image_transfer_status = Some("Đang tải bản preview HD, vui lòng chờ giây lát...".into());
        }
    }

    fn ensure_thumb_loaded(&mut self, att_id: Uuid, force_retry: bool) {
        if self.thumb_cache.contains_key(&att_id) || self.thumb_in_flight.contains(&att_id) {
            return;
        }
        if !force_retry && self.thumb_failed.contains(&att_id) {
            return;
        }
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        self.thumb_in_flight.insert(att_id);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = client
                .get_attachment_thumb(&session.token, att_id)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::ThumbLoaded {
                attachment_id: att_id,
                result,
            });
        });
    }

    fn prefetch_active_chat_thumbs(&mut self) {
        const MAX_CONCURRENT_THUMBS: usize = 6;
        if self.thumb_in_flight.len() >= MAX_CONCURRENT_THUMBS {
            return;
        }
        let mut to_fetch: Vec<Uuid> = Vec::new();
        match self.sidebar_tab {
            SidebarTab::Friends => {
                for m in self.active_messages().iter().rev().take(30) {
                    if m.is_recalled {
                        continue;
                    }
                    for a in &m.attachments {
                        if a.is_image()
                            && !self.thumb_cache.contains_key(&a.id)
                            && !self.thumb_in_flight.contains(&a.id)
                            && !self.thumb_failed.contains(&a.id)
                        {
                            to_fetch.push(a.id);
                        }
                    }
                }
            }
            SidebarTab::Rooms | SidebarTab::Private => {
                for m in self.active_room_messages().iter().rev().take(30) {
                    if m.is_recalled {
                        continue;
                    }
                    for a in &m.attachments {
                        if a.is_image()
                            && !self.thumb_cache.contains_key(&a.id)
                            && !self.thumb_in_flight.contains(&a.id)
                            && !self.thumb_failed.contains(&a.id)
                        {
                            to_fetch.push(a.id);
                        }
                    }
                }
            }
            SidebarTab::Social => {
                if let Some(open_p) = self.social.opened_post() {
                    for a in &open_p.attachments {
                        if a.is_image()
                            && !self.thumb_cache.contains_key(&a.id)
                            && !self.thumb_in_flight.contains(&a.id)
                            && !self.thumb_failed.contains(&a.id)
                        {
                            to_fetch.push(a.id);
                        }
                    }
                } else {
                    for post in self.social.posts.iter().take(25) {
                        for a in &post.attachments {
                            if a.is_image()
                                && !self.thumb_cache.contains_key(&a.id)
                                && !self.thumb_in_flight.contains(&a.id)
                                && !self.thumb_failed.contains(&a.id)
                            {
                                to_fetch.push(a.id);
                            }
                        }
                    }
                }
            }
        }
        let budget = MAX_CONCURRENT_THUMBS.saturating_sub(self.thumb_in_flight.len());
        for att_id in to_fetch.into_iter().take(budget) {
            self.ensure_thumb_loaded(att_id, false);
        }
    }

    fn ensure_current_viewer_thumb(&mut self) {
        let Some(item) = self.viewer_items.get(self.viewer_index).cloned() else {
            return;
        };
        self.ensure_thumb_loaded(item.meta.id, true);
    }

    fn handle_image_viewer_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.overlay = Overlay::None;
                self.image_transfer_status = None;
                self.viewer_reset_zoom();
            }
            KeyCode::Char('+') | KeyCode::Char('=') => {
                self.viewer_zoom_in();
            }
            KeyCode::Char('-') | KeyCode::Char('_') => {
                self.viewer_zoom_out();
            }
            KeyCode::Char('0') | KeyCode::Char('r') => {
                self.viewer_reset_zoom();
            }
            KeyCode::Char('p') => {
                self.cycle_image_protocol();
            }
            KeyCode::Char(' ') => {
                self.viewer_toggle_zoom();
            }
            KeyCode::Char(']') | KeyCode::Char('>') => {
                self.viewer_step(1);
            }
            KeyCode::Char('[') | KeyCode::Char('<') => {
                self.viewer_step(-1);
            }
            KeyCode::Right | KeyCode::Char('l') => {
                if self.viewer_zoom_pct > 100 {
                    self.viewer_pan(12, 0);
                } else {
                    self.viewer_step(1);
                }
            }
            KeyCode::Left | KeyCode::Char('h') => {
                if self.viewer_zoom_pct > 100 {
                    self.viewer_pan(-12, 0);
                } else {
                    self.viewer_step(-1);
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if self.viewer_zoom_pct > 100 {
                    self.viewer_pan(0, 12);
                } else {
                    self.viewer_step(1);
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if self.viewer_zoom_pct > 100 {
                    self.viewer_pan(0, -12);
                } else {
                    self.viewer_step(-1);
                }
            }
            KeyCode::Char('w') if self.viewer_zoom_pct > 100 => self.viewer_pan(0, -12),
            KeyCode::Char('s') if self.viewer_zoom_pct > 100 => self.viewer_pan(0, 12),
            KeyCode::Char('a') if self.viewer_zoom_pct > 100 => self.viewer_pan(-12, 0),
            KeyCode::Char('d') | KeyCode::Enter => {
                self.download_viewer_image(false);
            }
            KeyCode::Char('o') => {
                self.open_current_hd_preview();
            }
            KeyCode::Char('O') => {
                if let Some(item) = self.viewer_items.get(self.viewer_index) {
                    if let Some(existing) = self.downloaded_paths.get(&item.meta.id) {
                        if existing.exists() {
                            media::open_file_in_os(existing);
                            return;
                        }
                    }
                }
                self.download_viewer_image(true);
            }
            KeyCode::Char('D') => {
                self.download_viewer_batch();
            }
            _ => {}
        }
    }

    fn download_viewer_image(&mut self, open_after: bool) {
        let Some(item) = self.viewer_items.get(self.viewer_index).cloned() else {
            return;
        };
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        let att_id = item.meta.id;
        let filename = item.meta.filename.clone();
        let total_chunks = item.meta.total_chunks;
        self.image_transfer_status = Some(format!("Đang tải ảnh gốc {filename}..."));
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let tx_prog = tx.clone();
            let fname_prog = filename.clone();
            let res = match client
                .download_attachment_original(&session.token, att_id, total_chunks, |done, total| {
                    let _ = tx_prog.send(BackendEvent::ImageTransferProgress {
                        text: format!("Đang tải ảnh gốc {fname_prog} ({done}/{total})..."),
                    });
                })
                .await
            {
                Ok(bytes) => media::save_original_to_downloads(&filename, &bytes)
                    .map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(BackendEvent::OriginalDownloaded {
                attachment_id: att_id,
                open_after,
                result: res,
            });
        });
    }

    fn download_viewer_batch(&mut self) {
        let Some(current) = self.viewer_items.get(self.viewer_index).cloned() else {
            return;
        };
        let batch_items: Vec<ViewerImageItem> = self
            .viewer_items
            .iter()
            .filter(|i| i.batch_id == current.batch_id)
            .cloned()
            .collect();
        if batch_items.is_empty() {
            return;
        }
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        let count = batch_items.len();
        self.image_transfer_status = Some(format!("Đang tải bộ {count} ảnh gốc..."));
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let mut last_dir = PathBuf::new();
            for (idx, item) in batch_items.iter().enumerate() {
                let n = idx + 1;
                let _ = tx.send(BackendEvent::ImageTransferProgress {
                    text: format!("Đang tải ảnh gốc {n}/{count}: {}...", item.meta.filename),
                });
                match client
                    .download_attachment_original(
                        &session.token,
                        item.meta.id,
                        item.meta.total_chunks,
                        |_, _| {},
                    )
                    .await
                {
                    Ok(bytes) => match media::save_original_to_downloads(&item.meta.filename, &bytes)
                    {
                        Ok(saved) => {
                            if let Some(p) = saved.parent() {
                                last_dir = p.to_path_buf();
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(BackendEvent::BatchDownloaded {
                                count,
                                result: Err(e.to_string()),
                            });
                            return;
                        }
                    },
                    Err(e) => {
                        let _ = tx.send(BackendEvent::BatchDownloaded {
                            count,
                            result: Err(e.to_string()),
                        });
                        return;
                    }
                }
            }
            let _ = tx.send(BackendEvent::BatchDownloaded {
                count,
                result: Ok(last_dir),
            });
        });
    }

    pub fn open_send_files_overlay(&mut self) {
        let can_send = match self.sidebar_tab {
            SidebarTab::Friends => self.active_friend_id.is_some(),
            SidebarTab::Rooms | SidebarTab::Private => self
                .active_room()
                .is_some_and(|r| r.is_joined && !r.is_muted),
            SidebarTab::Social => false,
        };
        if !can_send {
            self.set_status(
                "Hãy chọn bạn bè hoặc tham gia phòng (không bị mute) trước khi gửi file",
                true,
            );
            return;
        }
        self.overlay = Overlay::SendFiles;
        self.file_transfer_status = None;
        self.refresh_my_files();
        if self.pending_files.is_empty() {
            self.launch_native_file_picker();
        }
    }

    pub fn launch_native_file_picker(&mut self) {
        if self.pending_files.len() >= MAX_FILES_PER_SEND {
            self.set_status(
                format!("Đã đủ tối đa {MAX_FILES_PER_SEND} file / lần gửi"),
                true,
            );
            return;
        }
        let remaining = MAX_FILES_PER_SEND - self.pending_files.len();
        self.busy_label = Some("Đang mở cửa sổ chọn file tài liệu...".into());
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let paths = media::pick_document_files_dialog();
            let mut added = Vec::new();
            let mut errors = Vec::new();
            if paths.len() > remaining {
                errors.push(format!(
                    "Chỉ nhận tối đa {MAX_FILES_PER_SEND} file/lần (đã lấy {remaining} file đầu)"
                ));
            }
            for p in paths.into_iter().take(remaining) {
                match media::prepare_document_file(&p) {
                    Ok(f) => added.push(f),
                    Err(e) => errors.push(e.to_string()),
                }
            }
            let _ = tx.send(BackendEvent::FilesPrepared { added, errors });
        });
    }

    pub fn prepare_and_add_files(&mut self, paths: Vec<PathBuf>) {
        if self.pending_files.len() >= MAX_FILES_PER_SEND {
            self.set_status(
                format!("Đã đủ tối đa {MAX_FILES_PER_SEND} file / lần gửi"),
                true,
            );
            return;
        }
        let remaining = MAX_FILES_PER_SEND - self.pending_files.len();
        self.busy_label = Some("Đang kiểm tra file...".into());
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let mut added = Vec::new();
            let mut errors = Vec::new();
            for p in paths.into_iter().take(remaining) {
                match media::prepare_document_file(&p) {
                    Ok(f) => added.push(f),
                    Err(e) => errors.push(e.to_string()),
                }
            }
            let _ = tx.send(BackendEvent::FilesPrepared { added, errors });
        });
    }

    fn handle_send_files_key(&mut self, key: KeyEvent) {
        if self.file_upload_busy {
            return;
        }
        match key.code {
            KeyCode::Esc => {
                self.overlay = Overlay::None;
                self.file_transfer_status = None;
            }
            KeyCode::Char('o') | KeyCode::Char('O')
                if key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER) =>
            {
                self.launch_native_file_picker();
            }
            _ if is_paste_shortcut(key) => {
                self.paste_from_system_clipboard();
            }
            KeyCode::Down => {
                if !self.pending_files.is_empty() {
                    self.pending_file_selected =
                        (self.pending_file_selected + 1) % self.pending_files.len();
                }
            }
            KeyCode::Up => {
                if !self.pending_files.is_empty() {
                    self.pending_file_selected = if self.pending_file_selected == 0 {
                        self.pending_files.len() - 1
                    } else {
                        self.pending_file_selected - 1
                    };
                }
            }
            KeyCode::Delete => {
                self.remove_selected_pending_file();
            }
            KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.remove_selected_pending_file();
            }
            KeyCode::Backspace if self.file_caption_input.is_empty() => {
                self.remove_selected_pending_file();
            }
            KeyCode::Enter => {
                self.submit_send_files();
            }
            _ => apply_text_key(&mut self.file_caption_input, key),
        }
    }

    fn remove_selected_pending_file(&mut self) {
        if !self.pending_files.is_empty() {
            self.pending_files.remove(self.pending_file_selected);
            if self.pending_files.is_empty() {
                self.pending_file_selected = 0;
            } else {
                self.pending_file_selected =
                    self.pending_file_selected.min(self.pending_files.len() - 1);
            }
        }
    }

    fn submit_send_files(&mut self) {
        if self.pending_files.is_empty() {
            self.set_status("Chưa chọn file nào! Nhấn Ctrl+O để chọn tài liệu.", true);
            return;
        }
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };

        let target_dm = if self.sidebar_tab == SidebarTab::Friends {
            self.active_friend_id
        } else {
            None
        };
        let target_room = if matches!(self.sidebar_tab, SidebarTab::Rooms | SidebarTab::Private) {
            self.active_room().map(|r| r.id)
        } else {
            None
        };

        if target_dm.is_none() && target_room.is_none() {
            return;
        }

        let files = self.pending_files.clone();
        let raw_caption = self.file_caption_input.as_str().trim().to_string();
        let caption = match self.encrypt_caption_for_target(target_dm, target_room, &raw_caption) {
            Ok(c) => c,
            Err(msg) => {
                self.set_status(msg, true);
                return;
            }
        };
        let total_files = files.len();
        let reply_to_id = self.replying_to.take().map(|r| r.message_id);
        self.file_upload_busy = true;
        self.file_transfer_status = Some(format!("Đang tải file 1/{total_files}..."));

        let tx = self.tx.clone();
        tokio::spawn(async move {
            let mut uploaded_ids = Vec::with_capacity(total_files);
            for (idx, f) in files.iter().enumerate() {
                let n = idx + 1;
                let _ = tx.send(BackendEvent::FileTransferProgress {
                    text: format!(
                        "Đang tải file {n}/{total_files}: {} ({})...",
                        f.filename,
                        media::format_bytes(f.size_bytes)
                    ),
                });
                match client.upload_document_to_storage(&session.token, f).await {
                    Ok(att_id) => uploaded_ids.push(att_id),
                    Err(e) => {
                        let _ = tx.send(BackendEvent::FileBatchSent {
                            result: Err(format!("File {n}/{total_files} ({}): {e}", f.filename)),
                        });
                        return;
                    }
                }
            }

            let _ = tx.send(BackendEvent::FileTransferProgress {
                text: "Đang gửi file vào cuộc trò chuyện...".to_string(),
            });

            if let Some(friend_id) = target_dm {
                match client
                    .send_message_with_attachments(
                        &session.token,
                        friend_id,
                        &caption,
                        &uploaded_ids,
                        reply_to_id,
                    )
                    .await
                {
                    Ok(msg) => {
                        let _ = tx.send(BackendEvent::MessageSent {
                            friend_id,
                            result: Ok(msg),
                        });
                        let _ = tx.send(BackendEvent::FileBatchSent {
                            result: Ok(format!("✓ Đã gửi {total_files} file tài liệu")),
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(BackendEvent::FileBatchSent {
                            result: Err(e.to_string()),
                        });
                    }
                }
            } else if let Some(room_id) = target_room {
                match client
                    .send_room_message_with_attachments(
                        &session.token,
                        room_id,
                        &caption,
                        &uploaded_ids,
                        reply_to_id,
                    )
                    .await
                {
                    Ok(msg) => {
                        let _ = tx.send(BackendEvent::RoomMessageSent {
                            room_id,
                            result: Ok(msg),
                        });
                        let _ = tx.send(BackendEvent::FileBatchSent {
                            result: Ok(format!("✓ Đã gửi {total_files} file tài liệu")),
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(BackendEvent::FileBatchSent {
                            result: Err(e.to_string()),
                        });
                    }
                }
            }
        });
    }

    pub fn download_chat_file(&mut self, att_id: Uuid, open_after: bool) {
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        self.busy_label = Some("Đang tải file về máy...".into());
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = match client.download_any_file(&session.token, att_id).await {
                Ok((filename, bytes)) => media::save_original_to_downloads(&filename, &bytes)
                    .map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(BackendEvent::FileDownloaded { open_after, result });
        });
    }

    pub fn open_my_files_overlay(&mut self) {
        self.overlay = Overlay::MyFiles;
        self.my_files_selected = 0;
        self.my_files_scroll = 0;
        self.refresh_my_files();
    }

    pub fn refresh_my_files(&mut self) {
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        self.my_files_loading = true;
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = client
                .list_my_files(&session.token)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::MyFilesLoaded { result });
        });
    }

    fn handle_my_files_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.overlay = Overlay::None;
            }
            KeyCode::Char('r') => {
                self.refresh_my_files();
            }
            KeyCode::Char('j') | KeyCode::Down => {
                if !self.my_files.files.is_empty() {
                    self.my_files_selected =
                        (self.my_files_selected + 1) % self.my_files.files.len();
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                if !self.my_files.files.is_empty() {
                    self.my_files_selected = if self.my_files_selected == 0 {
                        self.my_files.files.len() - 1
                    } else {
                        self.my_files_selected - 1
                    };
                }
            }
            KeyCode::Char('d') | KeyCode::Enter => {
                if let Some(f) = self.my_files.files.get(self.my_files_selected).cloned() {
                    self.download_chat_file(f.id, false);
                }
            }
            KeyCode::Char('o') => {
                if let Some(f) = self.my_files.files.get(self.my_files_selected).cloned() {
                    self.download_chat_file(f.id, true);
                }
            }
            KeyCode::Char('x') | KeyCode::Delete | KeyCode::Backspace => {
                self.delete_selected_my_file();
            }
            _ => {}
        }
    }

    fn delete_selected_my_file(&mut self) {
        let Some(file) = self.my_files.files.get(self.my_files_selected).cloned() else {
            return;
        };
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        let att_id = file.id;
        self.busy_label = Some(format!("Đang xóa {}...", file.filename));
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = client
                .delete_my_file(&session.token, att_id)
                .await
                .map(|r| (r.filename, r.freed_bytes, r.used_bytes, r.quota_bytes))
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::MyFileDeleted {
                attachment_id: att_id,
                result,
            });
        });
    }

    fn current_typing_target(&self) -> Option<(Option<Uuid>, Option<i32>)> {
        match self.sidebar_tab {
            SidebarTab::Friends => self.active_friend_id.map(|fid| (Some(fid), None)),
            SidebarTab::Rooms | SidebarTab::Private => self
                .active_room()
                .filter(|r| r.is_joined && !r.is_muted)
                .map(|r| (None, Some(r.id))),
            SidebarTab::Social => None,
        }
    }

    fn notify_typing_activity(&mut self) {
        let Some(target) = self.current_typing_target() else {
            return;
        };
        let now = Instant::now();
        self.last_typing_key_at = Some(now);

        let should_send = !self.typing_active
            || self.typing_target != Some(target)
            || self
                .last_typing_sent
                .is_none_or(|t| now.duration_since(t) >= Duration::from_millis(2500));

        if !should_send {
            return;
        }

        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        self.typing_active = true;
        self.typing_target = Some(target);
        self.last_typing_sent = Some(now);
        tokio::spawn(async move {
            let _ = client
                .set_typing(&session.token, target.0, target.1, true)
                .await;
        });
    }

    pub fn stop_typing_if_needed(&mut self) {
        if !self.typing_active {
            return;
        }
        self.typing_active = false;
        self.typing_target = None;
        self.last_typing_sent = None;
        self.last_typing_key_at = None;
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        tokio::spawn(async move {
            let _ = client.set_typing(&session.token, None, None, false).await;
        });
    }

    pub fn can_send_in_active_chat(&self) -> bool {
        match self.sidebar_tab {
            SidebarTab::Friends => self.active_friend_id.is_some(),
            SidebarTab::Rooms | SidebarTab::Private => self
                .active_room()
                .is_some_and(|r| r.is_joined && !r.is_muted),
            SidebarTab::Social => false,
        }
    }

    pub fn paste_from_system_clipboard(&mut self) {
        if self.image_upload_busy || self.file_upload_busy {
            return;
        }
        match clipboard::read_clipboard() {
            ClipboardContent::Files(paths) => {
                self.queue_pasted_paths(paths);
            }
            ClipboardContent::Image { filename, bytes } => {
                self.queue_pasted_clipboard_image(filename, bytes);
            }
            ClipboardContent::Text(text) => {
                self.handle_paste(&text);
            }
            ClipboardContent::Empty => {
                self.set_status(
                    if cfg!(target_os = "macos") {
                        "Clipboard đang trống (hãy copy ảnh/file hoặc chụp Cmd+Ctrl+Shift+4 trước)"
                    } else {
                        "Clipboard đang trống (hãy copy ảnh/file hoặc chụp Win+Shift+S trước)"
                    },
                    true,
                );
            }
        }
    }

    fn queue_pasted_paths(&mut self, paths: Vec<PathBuf>) {
        if !self.can_send_in_active_chat() {
            self.set_status(
                "Hãy chọn bạn bè hoặc tham gia phòng (không bị mute) trước khi gửi ảnh/file",
                true,
            );
            return;
        }
        let valid: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
        if valid.is_empty() {
            return;
        }

        let all_images = valid.iter().all(|p| media::is_image_path(p));
        let force_images = self.overlay == Overlay::SendImages && valid.iter().any(|p| media::is_image_path(p));

        if all_images || force_images {
            let img_paths: Vec<PathBuf> = valid
                .into_iter()
                .filter(|p| media::is_image_path(p))
                .collect();
            if self.overlay != Overlay::SendImages {
                let draft = self.composer.as_str().trim().to_string();
                if !draft.is_empty() && self.image_caption_input.is_empty() {
                    self.image_caption_input = TextInput::from_string(draft);
                    self.composer.clear();
                }
                self.overlay = Overlay::SendImages;
                self.chat_focus = ChatFocus::Sidebar;
                self.image_transfer_status = None;
            }
            self.prepare_and_add_images(img_paths);
        } else {
            if self.overlay != Overlay::SendFiles {
                let draft = self.composer.as_str().trim().to_string();
                if !draft.is_empty() && self.file_caption_input.is_empty() {
                    self.file_caption_input = TextInput::from_string(draft);
                    self.composer.clear();
                }
                self.overlay = Overlay::SendFiles;
                self.chat_focus = ChatFocus::Sidebar;
                self.file_transfer_status = None;
                self.refresh_my_files();
            }
            self.prepare_and_add_files(valid);
        }
    }

    fn queue_pasted_clipboard_image(&mut self, filename: String, bytes: Vec<u8>) {
        if !self.can_send_in_active_chat() {
            self.set_status(
                "Hãy chọn bạn bè hoặc tham gia phòng (không bị mute) trước khi gửi ảnh",
                true,
            );
            return;
        }
        if self.pending_images.len() >= MAX_IMAGES_PER_SEND {
            self.set_status(
                format!("Đã đủ tối đa {MAX_IMAGES_PER_SEND} ảnh / lần gửi"),
                true,
            );
            return;
        }
        if self.overlay != Overlay::SendImages {
            let draft = self.composer.as_str().trim().to_string();
            if !draft.is_empty() && self.image_caption_input.is_empty() {
                self.image_caption_input = TextInput::from_string(draft);
                self.composer.clear();
            }
            self.overlay = Overlay::SendImages;
            self.chat_focus = ChatFocus::Sidebar;
            self.image_transfer_status = None;
        }

        let mime = if filename.ends_with(".bmp") {
            "image/bmp".to_string()
        } else {
            "image/png".to_string()
        };
        self.busy_label = Some("Đang xử lý ảnh từ Clipboard...".into());
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let (added, errors) = match media::prepare_image_from_bytes(filename, mime, bytes) {
                Ok(img) => (vec![img], Vec::new()),
                Err(e) => (Vec::new(), vec![e.to_string()]),
            };
            let _ = tx.send(BackendEvent::ImagesPrepared { added, errors });
        });
    }

    pub fn set_window_focused(&mut self, focused: bool) {
        self.window_focused = focused;
        if focused {
            notify::capture_host_window();
        }
    }

    pub fn normalized_chat_selection(&self) -> Option<((u16, u16), (u16, u16))> {
        let (a, b) = self.chat_selection?;
        if (a.1, a.0) <= (b.1, b.0) {
            Some((a, b))
        } else {
            Some((b, a))
        }
    }

    pub fn extract_selected_chat_text(&self) -> String {
        let Some((start, end)) = self.normalized_chat_selection() else {
            return String::new();
        };
        let inner = self.hitboxes.chat_messages_inner;
        if inner.width == 0 || inner.height == 0 {
            return String::new();
        }
        let inner_left = inner.x;
        let inner_right = inner.x + inner.width.saturating_sub(1);

        let mut out_lines: Vec<String> = Vec::new();
        for (y, cells) in &self.chat_screen_rows {
            if *y < start.1 || *y > end.1 {
                continue;
            }
            let (col_lo, col_hi) = if start.1 == end.1 {
                (start.0, end.0)
            } else if *y == start.1 {
                (start.0, inner_right)
            } else if *y == end.1 {
                (inner_left, end.0)
            } else {
                (inner_left, inner_right)
            };

            let mut line_buf = String::new();
            for (x, sym) in cells {
                if *x < col_lo || *x > col_hi {
                    continue;
                }
                if sym == "▌" || sym == "▐" {
                    continue;
                }
                line_buf.push_str(sym);
            }
            let trimmed = line_buf.trim();
            if !trimmed.is_empty() || !out_lines.is_empty() {
                out_lines.push(trimmed.to_string());
            }
        }
        while out_lines.last().is_some_and(|l| l.is_empty()) {
            out_lines.pop();
        }
        out_lines.join("\n")
    }

    pub fn copy_chat_selection(&mut self, clear_after: bool) {
        let text = self.extract_selected_chat_text();
        if text.is_empty() {
            if clear_after {
                self.chat_selection = None;
            }
            return;
        }
        let chars = text.chars().count();
        match clipboard::copy_text(&text) {
            Ok(()) => {
                if clear_after {
                    self.chat_selection = None;
                }
                self.set_status(
                    format!("✓ Đã copy {chars} ký tự vào clipboard! (Esc/click bỏ chọn)"),
                    false,
                );
            }
            Err(e) => self.set_status(format!("Không thể copy: {e}"), true),
        }
    }

    fn dm_key_for(&self, friend_id: Uuid) -> Option<[u8; 32]> {
        let session = self.session.as_ref()?;
        let my_priv = session.e2ee_private_key?;
        let peer_pub = self
            .overview
            .friends
            .iter()
            .find(|f| f.user_id == friend_id)
            .and_then(|f| f.public_key.as_deref())?;
        crypto::derive_dm_key(&my_priv, session.user_id, friend_id, peer_pub).ok()
    }

    fn cache_room_key(&mut self, room_id: i32, seed: &str, invite_code: Option<&str>) {
        let domain = self.config.effective_room_kdf_domain().to_string();
        let primary = crypto::derive_room_key_with_domain(&domain, room_id, seed, invite_code);
        self.room_keys.insert(room_id, primary);
        if domain != crypto::DEFAULT_ROOM_KDF_DOMAIN {
            let fallback = crypto::derive_room_key_with_domain(
                crypto::DEFAULT_ROOM_KDF_DOMAIN,
                room_id,
                seed,
                invite_code,
            );
            self.room_fallback_keys.insert(room_id, fallback);
        } else {
            self.room_fallback_keys.remove(&room_id);
        }
    }

    fn room_key_for(&self, room_id: i32) -> Option<[u8; 32]> {
        if let Some(k) = self.room_keys.get(&room_id) {
            return Some(*k);
        }
        let domain = self.config.effective_room_kdf_domain();
        self.overview
            .rooms
            .iter()
            .chain(self.overview.private_rooms.iter())
            .find(|r| r.id == room_id)
            .and_then(|r| {
                r.room_key_seed.as_deref().map(|seed| {
                    crypto::derive_room_key_with_domain(domain, r.id, seed, r.invite_code.as_deref())
                })
            })
    }

    fn room_fallback_key_for(&self, room_id: i32) -> Option<[u8; 32]> {
        if let Some(k) = self.room_fallback_keys.get(&room_id) {
            return Some(*k);
        }
        if self.config.effective_room_kdf_domain() == crypto::DEFAULT_ROOM_KDF_DOMAIN {
            return None;
        }
        self.overview
            .rooms
            .iter()
            .chain(self.overview.private_rooms.iter())
            .find(|r| r.id == room_id)
            .and_then(|r| {
                r.room_key_seed.as_deref().map(|seed| {
                    crypto::derive_room_key_with_domain(
                        crypto::DEFAULT_ROOM_KDF_DOMAIN,
                        r.id,
                        seed,
                        r.invite_code.as_deref(),
                    )
                })
            })
    }

    fn encrypt_caption_for_target(
        &self,
        target_dm: Option<Uuid>,
        target_room: Option<i32>,
        caption: &str,
    ) -> Result<String, String> {
        if caption.is_empty() {
            return Ok(String::new());
        }
        if let Some(friend_id) = target_dm {
            let key = self.dm_key_for(friend_id).ok_or_else(|| {
                "Người nhận chưa cập nhật EChat v0.6.0 (chưa có khóa mã hóa E2EE)".to_string()
            })?;
            crypto::encrypt_text(&key, caption).map_err(|e| format!("Lỗi mã hóa chú thích: {e}"))
        } else if let Some(room_id) = target_room {
            let key = self
                .room_key_for(room_id)
                .ok_or_else(|| "Đang đồng bộ khóa mã hóa phòng, thử lại sau 1 giây...".to_string())?;
            crypto::encrypt_text(&key, caption).map_err(|e| format!("Lỗi mã hóa chú thích: {e}"))
        } else {
            Ok(String::new())
        }
    }

    fn decrypt_overview(&mut self, overview: &mut Overview) {
        let seeds: Vec<(i32, String, Option<String>)> = overview
            .rooms
            .iter()
            .chain(overview.private_rooms.iter())
            .filter_map(|r| {
                r.room_key_seed
                    .as_ref()
                    .map(|seed| (r.id, seed.clone(), r.invite_code.clone()))
            })
            .collect();
        for (rid, seed, invite_code) in seeds {
            self.cache_room_key(rid, &seed, invite_code.as_deref());
        }

        if let Some(session) = &self.session {
            if let Some(my_priv) = session.e2ee_private_key {
                for f in &mut overview.friends {
                    if let (Some(last), Some(peer_pub)) =
                        (f.last_message.as_mut(), f.public_key.as_deref())
                    {
                        if crypto::is_encrypted_payload(last) {
                            if let Ok(key) = crypto::derive_dm_key(
                                &my_priv,
                                session.user_id,
                                f.user_id,
                                peer_pub,
                            ) {
                                *last = crypto::decrypt_text(&key, last);
                                Effect::unpack(last);
                            }
                        }
                    }
                }
            }
        }

        for r in overview
            .rooms
            .iter_mut()
            .chain(overview.private_rooms.iter_mut())
        {
            if let Some(last) = r.last_message.as_mut() {
                if crypto::is_encrypted_payload(last) {
                    if let Some(key) = self.room_keys.get(&r.id) {
                        let fb = self.room_fallback_keys.get(&r.id);
                        *last = crypto::decrypt_room_text(key, fb, last);
                        Effect::unpack(last);
                    } else {
                        *last = "🔒 Tin nhắn được mã hóa".to_string();
                    }
                }
            }
        }
    }

    pub fn start_reply_latest(&mut self) {
        if !self.can_send_in_active_chat() {
            return;
        }
        let target = self.build_reply_target_by_offset(None, 0);
        if let Some(t) = target {
            self.replying_to = Some(t);
            self.chat_focus = ChatFocus::Composer;
        } else {
            self.set_status("Chưa có tin nhắn nào để trả lời", false);
        }
    }

    pub fn cycle_reply_target(&mut self, delta: isize) {
        if !self.can_send_in_active_chat() {
            return;
        }
        let current_id = self.replying_to.as_ref().map(|r| r.message_id);
        if let Some(t) = self.build_reply_target_by_offset(current_id, delta) {
            self.replying_to = Some(t);
        }
    }

    fn build_reply_target_by_offset(&self, current_id: Option<i64>, delta: isize) -> Option<ReplyTarget> {
        let my_id = self.session.as_ref().map(|s| s.user_id);
        match self.sidebar_tab {
            SidebarTab::Friends => {
                let msgs = self.active_messages();
                if msgs.is_empty() {
                    return None;
                }
                let peer_name = self
                    .active_friend()
                    .map(|f| f.username.clone())
                    .unwrap_or_else(|| "friend".to_string());
                let idx = match current_id.and_then(|cid| msgs.iter().position(|m| m.id == cid)) {
                    Some(pos) => (pos as isize + delta).clamp(0, (msgs.len() - 1) as isize) as usize,
                    None => msgs.len() - 1,
                };
                let m = &msgs[idx];
                let sender = if Some(m.sender_id) == my_id {
                    "You".to_string()
                } else {
                    format!("@{peer_name}")
                };
                Some(ReplyTarget {
                    message_id: m.id,
                    sender_label: sender,
                    preview: format_notification_body(&m.content, &m.attachments),
                })
            }
            SidebarTab::Rooms | SidebarTab::Private => {
                let msgs = self.active_room_messages();
                if msgs.is_empty() {
                    return None;
                }
                let idx = match current_id.and_then(|cid| msgs.iter().position(|m| m.id == cid)) {
                    Some(pos) => (pos as isize + delta).clamp(0, (msgs.len() - 1) as isize) as usize,
                    None => msgs.len() - 1,
                };
                let m = &msgs[idx];
                let sender = if Some(m.sender_id) == my_id {
                    "You".to_string()
                } else {
                    format!("@{}", m.sender_username)
                };
                Some(ReplyTarget {
                    message_id: m.id,
                    sender_label: sender,
                    preview: format_notification_body(&m.content, &m.attachments),
                })
            }
            SidebarTab::Social => None,
        }
    }

    fn decrypt_dm_message(&self, friend_id: Uuid, msg: &mut Message) {
        let key = self.dm_key_for(friend_id);
        if crypto::is_encrypted_payload(&msg.content) {
            if let Some(k) = &key {
                msg.content = crypto::decrypt_text(k, &msg.content);
                msg.effect = Effect::unpack(&mut msg.content);
            } else {
                msg.content = "🔒 [Chưa có khóa E2EE để giải mã tin nhắn này]".to_string();
            }
        }
        if let Some(ref mut rc) = msg.reply_to_content {
            if crypto::is_encrypted_payload(rc) {
                if let Some(k) = &key {
                    *rc = crypto::decrypt_text(k, rc);
                    Effect::unpack(rc);
                } else {
                    *rc = "🔒 [Tin nhắn mã hóa]".to_string();
                }
            }
        }
    }

    fn decrypt_room_message(&self, room_id: i32, msg: &mut RoomMessage) {
        let key = self.room_key_for(room_id);
        let fallback = self.room_fallback_key_for(room_id);
        if crypto::is_encrypted_payload(&msg.content) {
            if let Some(k) = &key {
                msg.content = crypto::decrypt_room_text(k, fallback.as_ref(), &msg.content);
                msg.effect = Effect::unpack(&mut msg.content);
            } else {
                msg.content = "🔒 [Đang đồng bộ khóa giải mã phòng...]".to_string();
            }
        }
        if let Some(ref mut rc) = msg.reply_to_content {
            if crypto::is_encrypted_payload(rc) {
                if let Some(k) = &key {
                    *rc = crypto::decrypt_room_text(k, fallback.as_ref(), rc);
                    Effect::unpack(rc);
                } else {
                    *rc = "🔒 [Tin nhắn mã hóa]".to_string();
                }
            }
        }
    }

    pub fn is_window_in_background(&self) -> bool {
        notify::is_window_in_background(self.window_focused)
    }

    fn maybe_notify(&mut self, title: &str, body: &str) {
        if !self.settings.notifications_enabled {
            return;
        }
        if self.settings.notify_only_when_hidden && !self.is_window_in_background() {
            return;
        }
        if let Some(last) = self.last_toast_at {
            if last.elapsed() < Duration::from_millis(1200) {
                return;
            }
        }
        self.last_toast_at = Some(Instant::now());
        self.notifier
            .send(title.to_string(), body.to_string(), self.settings.notify_sound);
    }

    fn check_overview_notifications(&mut self, overview: &Overview) {
        if !self.notify_baseline_ready {
            for f in &overview.friends {
                if let Some(ts) = f.last_message_at {
                    self.last_seen_dm_ts.insert(f.user_id, ts);
                }
                self.last_friend_online.insert(f.user_id, f.is_online);
            }
            for r in overview.rooms.iter().chain(overview.private_rooms.iter()) {
                if let Some(ts) = r.last_message_at {
                    self.last_seen_room_ts.insert(r.id, ts);
                }
            }
            self.last_incoming_req_count = overview.incoming_requests.len();
            self.notify_baseline_ready = true;
            return;
        }

        // 0. Friend Online / Offline presence transitions
        let (went_online, went_offline) =
            detect_friend_presence_changes(&overview.friends, &mut self.last_friend_online);
        if self.settings.notifications_enabled && self.settings.notify_friend_presence {
            let mut status_parts: Vec<String> = Vec::new();
            if !went_online.is_empty() {
                let body = format!("🟢 {} vừa Online", format_presence_users(&went_online));
                self.notifier.send(
                    "EChat • Bạn bè Online",
                    body.clone(),
                    self.settings.notify_sound,
                );
                status_parts.push(body);
            }
            if !went_offline.is_empty() {
                let body = format!("⚫ {} vừa Offline", format_presence_users(&went_offline));
                self.notifier.send(
                    "EChat • Bạn bè Offline",
                    body.clone(),
                    self.settings.notify_sound,
                );
                status_parts.push(body);
            }
            if !status_parts.is_empty() && !self.status.as_ref().is_some_and(|s| s.is_error) {
                self.set_status(status_parts.join(" • "), false);
            }
        }

        let my_username = self
            .session
            .as_ref()
            .map(|s| s.username.as_str())
            .unwrap_or("");
        let mut to_notify: Option<(String, String)> = None;

        // 1. New unread DMs in non-active friend threads
        for f in &overview.friends {
            if let Some(ts) = f.last_message_at {
                let prev = self.last_seen_dm_ts.get(&f.user_id).copied();
                if prev.map_or(true, |p| ts > p) {
                    self.last_seen_dm_ts.insert(f.user_id, ts);
                    let is_active_dm = self.sidebar_tab == SidebarTab::Friends
                        && self.active_friend_id == Some(f.user_id);
                    if !is_active_dm && f.unread_count > 0 && self.settings.notify_dm {
                        let body = f
                            .last_message
                            .as_deref()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or("Tin nhắn mới")
                            .to_string();
                        to_notify = Some((format!("EChat • @{}", f.username), body));
                    }
                }
            }
        }

        // 2. New unread messages in joined community servers & private rooms
        for r in overview.rooms.iter().chain(overview.private_rooms.iter()) {
            if let Some(ts) = r.last_message_at {
                let prev = self.last_seen_room_ts.get(&r.id).copied();
                if prev.map_or(true, |p| ts > p) {
                    self.last_seen_room_ts.insert(r.id, ts);
                    let is_active_room = match self.sidebar_tab {
                        SidebarTab::Rooms => !r.is_private && self.active_room_id == Some(r.id),
                        SidebarTab::Private => {
                            r.is_private && self.active_private_room_id == Some(r.id)
                        }
                        SidebarTab::Friends | SidebarTab::Social => false,
                    };
                    let allowed = if r.is_private {
                        self.settings.notify_private
                    } else {
                        self.settings.notify_servers
                    };
                    let from_me = r
                        .last_sender
                        .as_deref()
                        .is_some_and(|s| s.eq_ignore_ascii_case(my_username));
                    if r.is_joined && !is_active_room && !from_me && r.unread_count > 0 && allowed {
                        let prefix = if r.is_private { "🔒 " } else { "#" };
                        let sender = r.last_sender.as_deref().unwrap_or("member");
                        let msg_txt = r
                            .last_message
                            .as_deref()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or("Tin nhắn mới");
                        to_notify = Some((
                            format!("EChat • {prefix}{}", r.name),
                            format!("@{sender}: {msg_txt}"),
                        ));
                    }
                }
            }
        }

        // 3. New incoming friend request
        if overview.incoming_requests.len() > self.last_incoming_req_count {
            if let Some(newest) = overview.incoming_requests.first() {
                if to_notify.is_none() && self.settings.notify_dm {
                    to_notify = Some((
                        "EChat • Lời mời kết bạn mới".to_string(),
                        format!("@{} muốn kết bạn với bạn", newest.username),
                    ));
                }
            }
        }
        self.last_incoming_req_count = overview.incoming_requests.len();

        if let Some((title, body)) = to_notify {
            self.maybe_notify(&title, &body);
        }
    }

    pub fn open_settings_overlay(&mut self) {
        self.overlay = Overlay::Settings;
        self.settings_selected = 0;
    }

    pub fn toggle_chat_ui_style(&mut self) {
        self.settings.chat_ui_style = self.settings.chat_ui_style.toggle();
        let label = self.settings.chat_ui_style.label_vi();
        match save_settings(&self.settings) {
            Ok(()) => self.set_status(format!("✓ Giao diện chat: {label}"), false),
            Err(e) => self.set_status(format!("Không lưu được cài đặt: {e}"), true),
        }
    }

    fn handle_settings_key(&mut self, key: KeyEvent) {
        const NUM_SETTINGS: usize = 8;
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.overlay = Overlay::None;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                self.settings_selected = (self.settings_selected + 1) % NUM_SETTINGS;
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.settings_selected = if self.settings_selected == 0 {
                    NUM_SETTINGS - 1
                } else {
                    self.settings_selected - 1
                };
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                self.toggle_setting_at(self.settings_selected);
            }
            KeyCode::Char('t') => {
                self.send_test_notification();
            }
            _ => {}
        }
    }

    pub fn toggle_setting_at(&mut self, idx: usize) {
        match idx {
            0 => self.settings.chat_ui_style = self.settings.chat_ui_style.toggle(),
            1 => self.settings.notifications_enabled = !self.settings.notifications_enabled,
            2 => self.settings.notify_only_when_hidden = !self.settings.notify_only_when_hidden,
            3 => self.settings.notify_sound = !self.settings.notify_sound,
            4 => self.settings.notify_dm = !self.settings.notify_dm,
            5 => self.settings.notify_servers = !self.settings.notify_servers,
            6 => self.settings.notify_private = !self.settings.notify_private,
            7 => self.settings.notify_friend_presence = !self.settings.notify_friend_presence,
            _ => return,
        }
        match save_settings(&self.settings) {
            Ok(()) => {
                if idx == 0 {
                    self.set_status(
                        format!("✓ Giao diện chat: {}", self.settings.chat_ui_style.label_vi()),
                        false,
                    );
                } else {
                    self.set_status("✓ Đã lưu cài đặt", false);
                }
            }
            Err(e) => self.set_status(format!("Không lưu được cài đặt: {e}"), true),
        }
    }

    pub fn send_test_notification(&mut self) {
        let now = chrono::Local::now().format("%H:%M:%S");
        if cfg!(target_os = "macos") {
            self.notifier.send(
                "EChat • Thông báo thử nghiệm",
                format!("Thông báo macOS hoạt động tốt! ({now})"),
                self.settings.notify_sound,
            );
            self.set_status("✓ Đã gửi thông báo thử ra góc màn hình macOS!", false);
        } else {
            self.notifier.send(
                "EChat • Thông báo thử nghiệm",
                format!("Thông báo Tauri Toast hoạt động tốt! Bấm vào để mở EChat ({now})"),
                self.settings.notify_sound,
            );
            self.set_status("✓ Đã gửi thông báo Tauri Toast ra góc màn hình Windows!", false);
        }
    }

    pub fn open_delete_message_overlay(&mut self, target: MessageActionTarget) {
        self.delete_target = Some(target);
        self.delete_choice = 0; // Default safe choice: "Xóa ở phía tôi"
        self.overlay = Overlay::DeleteMessage;
    }

    pub fn start_edit_message(&mut self, target: MessageActionTarget) {
        self.replying_to = None;
        self.composer = TextInput::from_string(target.full_content.clone());
        self.editing_message = Some(target);
        self.chat_focus = ChatFocus::Composer;
    }

    pub fn cancel_edit_message(&mut self) {
        if self.editing_message.take().is_some() {
            self.composer.clear();
        }
    }

    fn submit_edit_message(&mut self) {
        let Some(target) = self.editing_message.clone() else {
            return;
        };
        let new_content = self.composer.as_str().trim().to_string();
        if new_content.is_empty() {
            self.set_status("Nội dung chỉnh sửa không được để trống (Esc để hủy)", true);
            return;
        }
        if new_content == target.full_content.trim() {
            self.cancel_edit_message();
            self.set_status("Không có thay đổi nào", false);
            return;
        }
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };

        let encrypted = if target.is_room {
            let Some(rid) = target.room_id else {
                return;
            };
            let Some(room_key) = self.room_key_for(rid) else {
                self.set_status("Chưa có khóa mã hóa phòng, thử lại sau 1 giây...", true);
                return;
            };
            match crypto::encrypt_text(&room_key, &new_content) {
                Ok(c) => c,
                Err(e) => {
                    self.set_status(format!("Lỗi mã hóa tin nhắn: {e}"), true);
                    return;
                }
            }
        } else {
            let Some(fid) = target.friend_id else {
                return;
            };
            let Some(dm_key) = self.dm_key_for(fid) else {
                self.set_status("Chưa có khóa E2EE để mã hóa tin nhắn", true);
                return;
            };
            match crypto::encrypt_text(&dm_key, &new_content) {
                Ok(c) => c,
                Err(e) => {
                    self.set_status(format!("Lỗi mã hóa tin nhắn: {e}"), true);
                    return;
                }
            }
        };

        self.editing_message = None;
        self.composer.clear();
        self.stop_typing_if_needed();

        let tx = self.tx.clone();
        let is_room = target.is_room;
        let friend_id = target.friend_id;
        let room_id = target.room_id;
        let message_id = target.message_id;
        tokio::spawn(async move {
            let result = client
                .edit_message(&session.token, is_room, message_id, &encrypted)
                .await
                .map(|r| r.edited_at)
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::MessageEdited {
                is_room,
                friend_id,
                room_id,
                message_id,
                new_content,
                result,
            });
        });
    }

    fn handle_delete_message_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.delete_target = None;
                self.overlay = Overlay::None;
            }
            KeyCode::Up | KeyCode::Down | KeyCode::Char('j') | KeyCode::Char('k') | KeyCode::Tab => {
                self.delete_choice = if self.delete_choice == 0 { 1 } else { 0 };
            }
            KeyCode::Char('1') => {
                self.delete_choice = 0;
            }
            KeyCode::Char('2') => {
                self.delete_choice = 1;
            }
            KeyCode::Enter => {
                let for_everyone = self.delete_choice == 1;
                if let Some(target) = self.delete_target.take() {
                    self.overlay = Overlay::None;
                    self.execute_delete_message(target, for_everyone);
                } else {
                    self.overlay = Overlay::None;
                }
            }
            _ => {}
        }
    }

    pub fn recall_message_target(&mut self, target: MessageActionTarget) {
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        let tx = self.tx.clone();
        let is_room = target.is_room;
        let friend_id = target.friend_id;
        let room_id = target.room_id;
        let message_id = target.message_id;
        tokio::spawn(async move {
            let result = client
                .recall_message(&session.token, is_room, message_id)
                .await
                .map(|_| ())
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::MessageRecalled {
                is_room,
                friend_id,
                room_id,
                message_id,
                result,
            });
        });
    }

    pub fn execute_delete_message(&mut self, target: MessageActionTarget, for_everyone: bool) {
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        let tx = self.tx.clone();
        let is_room = target.is_room;
        let friend_id = target.friend_id;
        let room_id = target.room_id;
        let message_id = target.message_id;
        tokio::spawn(async move {
            let result = client
                .delete_message(&session.token, is_room, message_id, for_everyone)
                .await
                .map(|_| ())
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::MessageDeleted {
                is_room,
                friend_id,
                room_id,
                message_id,
                for_everyone,
                result,
            });
        });
    }

    pub fn select_next_room(&mut self) {
        if self.overview.rooms.is_empty() {
            return;
        }
        let next = (self.selected_room_idx + 1) % self.overview.rooms.len();
        self.select_room_at(next);
    }

    pub fn select_prev_room(&mut self) {
        if self.overview.rooms.is_empty() {
            return;
        }
        let prev = if self.selected_room_idx == 0 {
            self.overview.rooms.len() - 1
        } else {
            self.selected_room_idx - 1
        };
        self.select_room_at(prev);
    }

    pub fn select_room_at(&mut self, idx: usize) {
        if let Some(room) = self.overview.rooms.get(idx).cloned() {
            self.selected_room_idx = idx;
            let changed = self.active_room_id != Some(room.id);
            self.active_room_id = Some(room.id);
            if changed {
                self.chat_scroll_from_bottom = 0;
                self.replying_to = None;
                self.cancel_edit_message();
                if room.is_joined {
                    self.load_room_messages_for(
                        room.id,
                        !self.room_messages.contains_key(&room.id),
                    );
                }
            }
        }
    }

    pub fn join_active_room(&mut self) {
        let Some(room) = self.active_room().cloned() else {
            return;
        };
        if room.is_joined {
            self.chat_focus = ChatFocus::Composer;
            return;
        }
        if room.member_count >= room.max_members {
            self.set_status(
                format!(
                    "{} đã đầy ({}/{} thành viên)",
                    room.name, room.member_count, room.max_members
                ),
                true,
            );
            return;
        }
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        self.busy_label = Some(format!("Đang vào {}...", room.name));
        let tx = self.tx.clone();
        let room_id = room.id;
        let room_name = room.name;
        tokio::spawn(async move {
            let result = client
                .join_room(&session.token, room_id)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::RoomJoined { room_name, result });
        });
    }

    pub fn open_room_members_overlay(&mut self) {
        let Some(room) = self.active_room().cloned() else {
            return;
        };
        self.overlay = Overlay::RoomMembers;
        self.room_members_tab = MembersTab::Members;
        self.room_members_selected = 0;
        self.room_bans.clear();
        self.refresh_room_members_and_bans(room.id);
    }

    fn refresh_room_members_and_bans(&mut self, room_id: i32) {
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        let is_owner = self.active_room().is_some_and(|r| r.id == room_id && r.is_owner);
        self.room_members_loading = true;
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = client
                .get_room_members(&session.token, room_id)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::RoomMembersLoaded { room_id, result });

            if is_owner {
                let bans_res = client
                    .get_room_bans(&session.token, room_id)
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx.send(BackendEvent::RoomBansLoaded {
                    room_id,
                    result: bans_res,
                });
            }
        });
    }

    fn handle_room_members_key(&mut self, key: KeyEvent) {
        let is_owner = self.active_room().is_some_and(|r| r.is_owner);
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.overlay = Overlay::None;
            }
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Char('h') | KeyCode::Char('l') | KeyCode::Left | KeyCode::Right => {
                if is_owner {
                    self.room_members_tab = match self.room_members_tab {
                        MembersTab::Members => MembersTab::Banned,
                        MembersTab::Banned => MembersTab::Members,
                    };
                    self.room_members_selected = 0;
                }
            }
            KeyCode::Char('j') | KeyCode::Down => {
                let len = match self.room_members_tab {
                    MembersTab::Members => self.room_members.len(),
                    MembersTab::Banned => self.room_bans.len(),
                };
                if len > 0 {
                    self.room_members_selected = (self.room_members_selected + 1) % len;
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                let len = match self.room_members_tab {
                    MembersTab::Members => self.room_members.len(),
                    MembersTab::Banned => self.room_bans.len(),
                };
                if len > 0 {
                    self.room_members_selected = if self.room_members_selected == 0 {
                        len - 1
                    } else {
                        self.room_members_selected - 1
                    };
                }
            }
            KeyCode::Char('M') => {
                if is_owner && self.room_members_tab == MembersTab::Members {
                    self.moderate_selected_member(ModAction::ToggleMute);
                }
            }
            KeyCode::Char('K') => {
                if is_owner && self.room_members_tab == MembersTab::Members {
                    self.moderate_selected_member(ModAction::Kick);
                }
            }
            KeyCode::Char('B') => {
                if is_owner && self.room_members_tab == MembersTab::Members {
                    self.moderate_selected_member(ModAction::Ban);
                }
            }
            KeyCode::Char('U') => {
                if is_owner && self.room_members_tab == MembersTab::Banned {
                    self.unban_selected_user();
                }
            }
            KeyCode::Enter => {
                if self.room_members_tab == MembersTab::Members {
                    self.activate_selected_room_member();
                } else if is_owner {
                    self.unban_selected_user();
                }
            }
            _ => {}
        }
    }

    fn moderate_selected_member(&mut self, action: ModAction) {
        let Some(room) = self.active_room().cloned() else {
            return;
        };
        let Some(member) = self.room_members.get(self.room_members_selected).cloned() else {
            return;
        };
        if member.is_self || member.is_owner {
            self.set_status("Không thể thực hiện thao tác này với chủ phòng", true);
            return;
        }
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        let tx = self.tx.clone();
        let room_id = room.id;
        let uname = member.username.clone();
        let target_id = member.user_id;

        tokio::spawn(async move {
            let (success_msg, result) = match action {
                ModAction::Kick => (
                    format!("Đã xóa @{} khỏi phòng", uname),
                    client
                        .kick_room_member(&session.token, room_id, target_id)
                        .await
                        .map_err(|e| e.to_string()),
                ),
                ModAction::Ban => (
                    format!("Đã BAN @{} khỏi phòng (cấm vào lại bằng mã)", uname),
                    client
                        .ban_room_member(&session.token, room_id, target_id)
                        .await
                        .map_err(|e| e.to_string()),
                ),
                ModAction::ToggleMute => match client
                    .toggle_mute_room_member(&session.token, room_id, target_id)
                    .await
                {
                    Ok(true) => (format!("Đã cấm chat (Mute) @{}", uname), Ok(())),
                    Ok(false) => (format!("Đã gỡ cấm chat (Unmute) @{}", uname), Ok(())),
                    Err(e) => (String::new(), Err(e.to_string())),
                },
            };
            let _ = tx.send(BackendEvent::RoomModerationDone {
                room_id,
                success_msg,
                result,
            });
        });
    }

    fn unban_selected_user(&mut self) {
        let Some(room) = self.active_room().cloned() else {
            return;
        };
        let Some(ban) = self.room_bans.get(self.room_members_selected).cloned() else {
            return;
        };
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        let tx = self.tx.clone();
        let room_id = room.id;
        let uname = ban.username.clone();
        let target_id = ban.user_id;
        tokio::spawn(async move {
            let result = client
                .unban_room_member(&session.token, room_id, target_id)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::RoomModerationDone {
                room_id,
                success_msg: format!("Đã gỡ BAN cho @{}", uname),
                result,
            });
        });
    }

    fn activate_selected_room_member(&mut self) {
        let Some(member) = self.room_members.get(self.room_members_selected).cloned() else {
            return;
        };
        if member.is_self {
            return;
        }
        match member.relation.as_str() {
            "friends" => {
                self.overlay = Overlay::None;
                self.sidebar_tab = SidebarTab::Friends;
                if let Some(pos) = self
                    .overview
                    .friends
                    .iter()
                    .position(|f| f.user_id == member.user_id)
                {
                    self.select_friend_at(pos);
                    self.chat_focus = ChatFocus::Composer;
                }
            }
            "outgoing" => {
                self.set_status(
                    format!("Đã gửi lời mời kết bạn cho @{}", member.username),
                    false,
                );
            }
            _ => {
                let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
                    return;
                };
                let tx = self.tx.clone();
                let username = member.username.clone();
                tokio::spawn(async move {
                    let result = client
                        .send_friend_request(&session.token, member.user_id)
                        .await
                        .map(|r| r.status)
                        .map_err(|e| e.to_string());
                    let _ = tx.send(BackendEvent::FriendRequestSent { username, result });
                });
                // Refresh member list after short update
                self.overlay = Overlay::None;
            }
        }
    }

    pub fn select_next_friend(&mut self) {
        if self.overview.friends.is_empty() {
            return;
        }
        let next = (self.selected_friend_idx + 1) % self.overview.friends.len();
        self.select_friend_at(next);
    }

    pub fn select_prev_friend(&mut self) {
        if self.overview.friends.is_empty() {
            return;
        }
        let prev = if self.selected_friend_idx == 0 {
            self.overview.friends.len() - 1
        } else {
            self.selected_friend_idx - 1
        };
        self.select_friend_at(prev);
    }

    pub fn select_friend_at(&mut self, idx: usize) {
        if let Some(friend) = self.overview.friends.get(idx) {
            self.selected_friend_idx = idx;
            let fid = friend.user_id;
            let changed = self.active_friend_id != Some(fid);
            self.active_friend_id = Some(fid);
            if changed {
                self.chat_scroll_from_bottom = 0;
                self.replying_to = None;
                self.cancel_edit_message();
                self.load_messages_for(fid, !self.messages_by_friend.contains_key(&fid));
            }
        }
    }

    pub fn handle_paste(&mut self, text: &str) {
        match self.screen {
            Screen::Setup => match self.setup_field {
                SetupField::Url => self.setup_url.insert_str(text.trim()),
                SetupField::AnonKey => self.setup_key.insert_str(text.trim()),
            },
            Screen::Auth => match self.auth_field {
                AuthField::Username => self.auth_username.insert_str(text.trim()),
                AuthField::Password => self.auth_password.insert_str(text.trim()),
            },
            Screen::Chat => match self.overlay {
                Overlay::Search => {
                    self.search_input.insert_str(text.trim());
                    self.trigger_search();
                }
                Overlay::CreatePrivateRoom => match self.create_room_field {
                    CreateRoomField::Name => self.create_room_name.insert_str(text.trim()),
                    CreateRoomField::Description => self.create_room_desc.insert_str(text.trim()),
                },
                Overlay::JoinPrivateRoom => {
                    for ch in text.trim().chars() {
                        if ch.is_ascii_alphanumeric() && self.join_code_input.as_str().len() < 6 {
                            self.join_code_input.insert_char(ch.to_ascii_uppercase());
                        }
                    }
                }
                Overlay::SetAnnouncement => {
                    self.announcement_input.insert_str(text.trim());
                }
                Overlay::SendImages => {
                    if !self.image_upload_busy {
                        let paths = media::parse_pasted_paths(text);
                        let existing_files: Vec<PathBuf> =
                            paths.into_iter().filter(|p| p.is_file()).collect();
                        if !existing_files.is_empty() {
                            self.prepare_and_add_images(existing_files);
                        } else {
                            self.image_caption_input.insert_str(text.trim());
                        }
                    }
                }
                Overlay::SendFiles => {
                    if !self.file_upload_busy {
                        let paths = media::parse_pasted_paths(text);
                        let existing_files: Vec<PathBuf> =
                            paths.into_iter().filter(|p| p.is_file()).collect();
                        if !existing_files.is_empty() {
                            self.prepare_and_add_files(existing_files);
                        } else {
                            self.file_caption_input.insert_str(text.trim());
                        }
                    }
                }
                Overlay::None => {
                    if self.sidebar_tab == SidebarTab::Social {
                        self.social_handle_paste_text(text);
                    } else {
                        let paths = media::parse_pasted_paths(text);
                        let existing_files: Vec<PathBuf> =
                            paths.into_iter().filter(|p| p.is_file()).collect();
                        if !existing_files.is_empty() {
                            self.queue_pasted_paths(existing_files);
                        } else if self.chat_focus == ChatFocus::Composer {
                            self.composer.insert_str_multiline(text);
                            if !self.composer.as_str().trim().is_empty() {
                                self.notify_typing_activity();
                            }
                        }
                    }
                }
                _ => {}
            },
        }
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent) {
        let pos = (mouse.column, mouse.row);
        self.mouse_pos = Some(pos);
        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && rect_contains(self.hitboxes.status_update_badge, pos)
        {
            self.open_update_modal();
            return;
        }
        if self.screen == Screen::Chat
            && mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && rect_contains(self.hitboxes.status_notify_badge, pos)
        {
            if self.overlay == Overlay::Settings {
                self.overlay = Overlay::None;
            } else {
                self.open_settings_overlay();
            }
            return;
        }
        if self.screen == Screen::Chat
            && mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && rect_contains(self.hitboxes.status_ui_style_badge, pos)
        {
            self.toggle_chat_ui_style();
            return;
        }
        if self.screen == Screen::Chat
            && mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && rect_contains(self.hitboxes.status_help_badge, pos)
        {
            self.overlay = if self.overlay == Overlay::Help {
                Overlay::None
            } else {
                Overlay::Help
            };
            return;
        }
        if self.show_update_modal {
            return;
        }
        match self.screen {
            Screen::Setup => {
                if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                    if rect_contains(self.hitboxes.setup_url_field, pos) {
                        self.setup_field = SetupField::Url;
                    } else if rect_contains(self.hitboxes.setup_key_field, pos) {
                        self.setup_field = SetupField::AnonKey;
                    } else if rect_contains(self.hitboxes.setup_submit_btn, pos) {
                        self.submit_setup();
                    }
                }
            }
            Screen::Auth => {
                if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                    if rect_contains(self.hitboxes.auth_tab_login, pos) {
                        self.auth_mode = AuthMode::Login;
                    } else if rect_contains(self.hitboxes.auth_tab_register, pos) {
                        self.auth_mode = AuthMode::Register;
                    } else if rect_contains(self.hitboxes.auth_user_field, pos) {
                        self.auth_field = AuthField::Username;
                    } else if rect_contains(self.hitboxes.auth_pass_field, pos) {
                        self.auth_field = AuthField::Password;
                    } else if rect_contains(self.hitboxes.auth_submit_btn, pos) {
                        self.submit_auth();
                    } else if rect_contains(self.hitboxes.auth_config_btn, pos) {
                        self.setup_url = TextInput::from_string(self.config.supabase_url.clone());
                        self.setup_key =
                            TextInput::from_string(self.config.supabase_anon_key.clone());
                        self.screen = Screen::Setup;
                    }
                }
            }
            Screen::Chat => self.handle_chat_mouse(mouse, pos),
        }
    }

    fn handle_chat_mouse(&mut self, mouse: MouseEvent, pos: (u16, u16)) {
        match self.overlay {
            Overlay::Help => {
                if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) {
                    self.overlay = Overlay::None;
                }
                return;
            }
            Overlay::Search => {
                if mouse.kind == MouseEventKind::Down(MouseButton::Left)
                    && rect_contains(self.hitboxes.search_results_area, pos)
                {
                    let rel_row = (pos.1 - self.hitboxes.search_results_area.y) as usize;
                    if rel_row < self.search_results.len() {
                        let already = self.search_selected == rel_row;
                        self.search_selected = rel_row;
                        if already {
                            self.activate_selected_search_user();
                        }
                    }
                }
                return;
            }
            Overlay::Requests => {
                if mouse.kind == MouseEventKind::Down(MouseButton::Left)
                    && rect_contains(self.hitboxes.requests_list_area, pos)
                {
                    let rel_row = (pos.1 - self.hitboxes.requests_list_area.y) as usize;
                    if rel_row < self.current_requests().len() {
                        self.requests_selected = rel_row;
                    }
                }
                return;
            }
            Overlay::RoomMembers => {
                if mouse.kind == MouseEventKind::Down(MouseButton::Left)
                    && rect_contains(self.hitboxes.room_members_list_area, pos)
                {
                    let rel_row = (pos.1 - self.hitboxes.room_members_list_area.y) as usize;
                    let len = match self.room_members_tab {
                        MembersTab::Members => self.room_members.len(),
                        MembersTab::Banned => self.room_bans.len(),
                    };
                    if rel_row < len {
                        let already = self.room_members_selected == rel_row;
                        self.room_members_selected = rel_row;
                        if already && self.room_members_tab == MembersTab::Members {
                            self.activate_selected_room_member();
                        }
                    }
                }
                return;
            }
            Overlay::SendImages => {
                if !self.image_upload_busy
                    && mouse.kind == MouseEventKind::Down(MouseButton::Left)
                    && rect_contains(self.hitboxes.btn_pick_images, pos)
                {
                    self.launch_native_image_picker();
                }
                return;
            }
            Overlay::SendFiles => {
                if !self.file_upload_busy
                    && mouse.kind == MouseEventKind::Down(MouseButton::Left)
                    && rect_contains(self.hitboxes.btn_pick_files, pos)
                {
                    self.launch_native_file_picker();
                }
                return;
            }
            Overlay::MyFiles => {
                match mouse.kind {
                    MouseEventKind::Down(MouseButton::Left) => {
                        if rect_contains(self.hitboxes.my_files_btn_download, pos) {
                            if let Some(f) =
                                self.my_files.files.get(self.my_files_selected).cloned()
                            {
                                self.download_chat_file(f.id, false);
                            }
                        } else if rect_contains(self.hitboxes.my_files_btn_open, pos) {
                            if let Some(f) =
                                self.my_files.files.get(self.my_files_selected).cloned()
                            {
                                self.download_chat_file(f.id, true);
                            }
                        } else if rect_contains(self.hitboxes.my_files_btn_delete, pos) {
                            self.delete_selected_my_file();
                        } else if rect_contains(self.hitboxes.my_files_btn_refresh, pos) {
                            self.refresh_my_files();
                        } else if rect_contains(self.hitboxes.my_files_list_area, pos) {
                            let rel_row = (pos.1 - self.hitboxes.my_files_list_area.y) as usize;
                            let idx = self.my_files_scroll + rel_row;
                            if idx < self.my_files.files.len() {
                                self.my_files_selected = idx;
                            }
                        }
                    }
                    MouseEventKind::ScrollUp => {
                        if !self.my_files.files.is_empty() && self.my_files_selected > 0 {
                            self.my_files_selected -= 1;
                        }
                    }
                    MouseEventKind::ScrollDown => {
                        if self.my_files_selected + 1 < self.my_files.files.len() {
                            self.my_files_selected += 1;
                        }
                    }
                    _ => {}
                }
                return;
            }
            Overlay::ImageViewer => {
                match mouse.kind {
                    MouseEventKind::ScrollUp => {
                        self.viewer_zoom_in();
                    }
                    MouseEventKind::ScrollDown => {
                        self.viewer_zoom_out();
                    }
                    MouseEventKind::Down(MouseButton::Left) => {
                        if rect_contains(self.hitboxes.viewer_btn_prev, pos) {
                            self.viewer_step(-1);
                        } else if rect_contains(self.hitboxes.viewer_btn_next, pos) {
                            self.viewer_step(1);
                        } else if rect_contains(self.hitboxes.viewer_btn_zoom_in, pos) {
                            self.viewer_zoom_in();
                        } else if rect_contains(self.hitboxes.viewer_btn_zoom_out, pos) {
                            self.viewer_zoom_out();
                        } else if rect_contains(self.hitboxes.viewer_btn_hd, pos) {
                            self.open_current_hd_preview();
                        } else if rect_contains(self.hitboxes.viewer_btn_download, pos) {
                            self.download_viewer_image(false);
                        } else if rect_contains(self.hitboxes.viewer_preview_area, pos) {
                            self.viewer_toggle_zoom();
                        }
                    }
                    _ => {}
                }
                return;
            }
            Overlay::Settings => {
                if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                    if rect_contains(self.hitboxes.settings_btn_test, pos) {
                        self.send_test_notification();
                    } else if rect_contains(self.hitboxes.settings_list_area, pos) {
                        let rel_row = (pos.1 - self.hitboxes.settings_list_area.y) as usize;
                        // Each setting row takes 2 lines (title + description)
                        let idx = rel_row / 2;
                        if idx < 8 {
                            self.settings_selected = idx;
                            self.toggle_setting_at(idx);
                        }
                    }
                }
                return;
            }
            Overlay::Effects(_) => {
                if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                    if let Some((_, effect)) = self.hitboxes.effect_rows.iter().copied().find(|(r, _)| rect_contains(*r, pos)) {
                        self.select_effect(effect);
                    } else {
                        self.overlay = Overlay::None;
                    }
                }
                return;
            }
            Overlay::SocialMenu(_) => {
                if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                    if let Some((_, action)) = self
                        .social
                        .hitboxes
                        .menu_rows
                        .iter()
                        .copied()
                        .find(|(r, _)| rect_contains(*r, pos))
                    {
                        self.execute_social_menu_action(action);
                    } else {
                        self.overlay = Overlay::None;
                    }
                }
                return;
            }
            Overlay::DeleteMessage => {
                if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                    if rect_contains(self.hitboxes.delete_btn_for_me, pos) {
                        self.delete_choice = 0;
                        if let Some(target) = self.delete_target.take() {
                            self.overlay = Overlay::None;
                            self.execute_delete_message(target, false);
                        }
                    } else if rect_contains(self.hitboxes.delete_btn_for_all, pos) {
                        self.delete_choice = 1;
                        if let Some(target) = self.delete_target.take() {
                            self.overlay = Overlay::None;
                            self.execute_delete_message(target, true);
                        }
                    } else if rect_contains(self.hitboxes.delete_btn_cancel, pos) {
                        self.delete_target = None;
                        self.overlay = Overlay::None;
                    }
                }
                return;
            }
            Overlay::CreatePrivateRoom
            | Overlay::JoinPrivateRoom
            | Overlay::SetAnnouncement
            | Overlay::Confirm(_) => return,
            Overlay::None => {}
        }

        if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
            if rect_contains(self.hitboxes.tab_friends, pos) {
                self.switch_sidebar_tab(SidebarTab::Friends);
                return;
            } else if rect_contains(self.hitboxes.tab_rooms, pos) {
                self.switch_sidebar_tab(SidebarTab::Rooms);
                return;
            } else if rect_contains(self.hitboxes.tab_private, pos) {
                self.switch_sidebar_tab(SidebarTab::Private);
                return;
            } else if rect_contains(self.hitboxes.tab_social, pos) {
                self.switch_sidebar_tab(SidebarTab::Social);
                return;
            }
        }

        if self.sidebar_tab == SidebarTab::Social && self.handle_social_mouse(mouse, pos) {
            return;
        }

        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if rect_contains(self.hitboxes.btn_search, pos) {
                    self.chat_selection = None;
                    self.open_search_overlay();
                } else if rect_contains(self.hitboxes.btn_requests, pos) {
                    self.chat_selection = None;
                    self.open_requests_overlay();
                } else if rect_contains(self.hitboxes.btn_create_private, pos) {
                    self.chat_selection = None;
                    self.open_create_private_room_overlay();
                } else if rect_contains(self.hitboxes.btn_join_private, pos) {
                    self.chat_selection = None;
                    self.open_join_private_room_overlay();
                } else if self.sidebar_tab == SidebarTab::Rooms
                    && rect_contains(self.hitboxes.btn_join_room, pos)
                {
                    self.chat_selection = None;
                    self.join_active_room();
                } else if rect_contains(self.hitboxes.chat_jump_bottom_btn, pos) {
                    self.chat_selection = None;
                    self.chat_drag_anchor = None;
                    self.chat_scroll_from_bottom = 0;
                } else if rect_contains(self.hitboxes.btn_effects, pos) {
                    self.open_effects();
                } else if rect_contains(self.hitboxes.btn_paste_clipboard, pos) {
                    self.chat_selection = None;
                    self.chat_drag_anchor = None;
                    self.paste_from_system_clipboard();
                } else if rect_contains(self.hitboxes.btn_cancel_reply, pos) {
                    if self.editing_message.is_some() {
                        self.cancel_edit_message();
                    } else {
                        self.replying_to = None;
                    }
                } else if let Some((_, target)) = self
                    .hitboxes
                    .chat_edit_hitboxes
                    .iter()
                    .find(|(r, _)| rect_contains(*r, pos))
                    .cloned()
                {
                    self.chat_selection = None;
                    self.chat_drag_anchor = None;
                    self.start_edit_message(target);
                } else if let Some((_, target)) = self
                    .hitboxes
                    .chat_recall_hitboxes
                    .iter()
                    .find(|(r, _)| rect_contains(*r, pos))
                    .cloned()
                {
                    self.chat_selection = None;
                    self.chat_drag_anchor = None;
                    self.recall_message_target(target);
                } else if let Some((_, target)) = self
                    .hitboxes
                    .chat_delete_hitboxes
                    .iter()
                    .find(|(r, _)| rect_contains(*r, pos))
                    .cloned()
                {
                    self.chat_selection = None;
                    self.chat_drag_anchor = None;
                    self.open_delete_message_overlay(target);
                } else if rect_contains(self.hitboxes.chat_messages_inner, pos) {
                    // Begin potential text drag selection; simple click handled on MouseUp
                    self.chat_drag_anchor = Some(pos);
                    self.chat_selection = None;
                } else if rect_contains(self.hitboxes.chat_composer_area, pos) {
                    self.chat_selection = None;
                    self.chat_drag_anchor = None;
                    let can_focus = match self.sidebar_tab {
                        SidebarTab::Friends => self.active_friend_id.is_some(),
                        SidebarTab::Rooms | SidebarTab::Private => {
                            self.active_room().is_some_and(|r| r.is_joined && !r.is_muted)
                        }
                        SidebarTab::Social => false,
                    };
                    if can_focus {
                        let now = Instant::now();
                        let dbl = self
                            .last_composer_click
                            .is_some_and(|t| now.duration_since(t) <= Duration::from_millis(400));
                        self.chat_focus = ChatFocus::Composer;
                        if dbl && !self.composer.is_empty() {
                            self.composer.select_all();
                            self.last_composer_click = None;
                        } else {
                            self.composer.clear_selection();
                            self.last_composer_click = Some(now);
                        }
                    }
                } else if rect_contains(self.hitboxes.sidebar_friends_area, pos) {
                    self.chat_selection = None;
                    self.chat_drag_anchor = None;
                    self.chat_focus = ChatFocus::Sidebar;
                    let rel_row = (pos.1 - self.hitboxes.sidebar_friends_area.y) as usize;
                    match self.sidebar_tab {
                        SidebarTab::Friends => {
                            let idx = self.sidebar_scroll + (rel_row / 2);
                            if idx < self.overview.friends.len() {
                                self.select_friend_at(idx);
                            }
                        }
                        SidebarTab::Rooms => {
                            let idx = self.rooms_scroll + (rel_row / 2);
                            if idx < self.overview.rooms.len() {
                                self.select_room_at(idx);
                            }
                        }
                        SidebarTab::Private => {
                            let idx = self.private_scroll + (rel_row / 2);
                            if idx < self.overview.private_rooms.len() {
                                self.select_private_room_at(idx);
                            }
                        }
                        SidebarTab::Social => {}
                    }
                } else {
                    self.chat_selection = None;
                    self.chat_drag_anchor = None;
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some(anchor) = self.chat_drag_anchor {
                    let inner = self.hitboxes.chat_messages_inner;
                    if inner.width > 0 && inner.height > 0 {
                        let clamped = (
                            pos.0.clamp(inner.x, inner.x + inner.width.saturating_sub(1)),
                            pos.1.clamp(inner.y, inner.y + inner.height.saturating_sub(1)),
                        );
                        self.chat_selection = Some((anchor, clamped));
                    }
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                if let Some(_anchor) = self.chat_drag_anchor.take() {
                    if let Some((a, b)) = self.chat_selection {
                        if a != b {
                            self.copy_chat_selection(false);
                            return;
                        }
                    }
                    // Simple click without dragging: check inline Edit / Recall / Delete / Image / File hitboxes
                    self.chat_selection = None;
                    if let Some((_, target)) = self
                        .hitboxes
                        .chat_edit_hitboxes
                        .iter()
                        .find(|(r, _)| rect_contains(*r, pos))
                        .cloned()
                    {
                        self.start_edit_message(target);
                    } else if let Some((_, target)) = self
                        .hitboxes
                        .chat_recall_hitboxes
                        .iter()
                        .find(|(r, _)| rect_contains(*r, pos))
                        .cloned()
                    {
                        self.recall_message_target(target);
                    } else if let Some((_, target)) = self
                        .hitboxes
                        .chat_delete_hitboxes
                        .iter()
                        .find(|(r, _)| rect_contains(*r, pos))
                        .cloned()
                    {
                        self.open_delete_message_overlay(target);
                    } else if let Some((_, att_id)) = self
                        .hitboxes
                        .chat_image_hitboxes
                        .iter()
                        .find(|(r, _)| rect_contains(*r, pos))
                        .copied()
                    {
                        self.open_image_viewer_at(Some(att_id));
                    } else if let Some((_, att_id)) = self
                        .hitboxes
                        .chat_file_hitboxes
                        .iter()
                        .find(|(r, _)| rect_contains(*r, pos))
                        .copied()
                    {
                        self.download_chat_file(att_id, false);
                    } else if rect_contains(self.hitboxes.chat_messages_inner, pos) {
                        // Double-click any message in chat to Reply / Quote it!
                        let now = Instant::now();
                        let is_double_click = self.last_chat_click.is_some_and(|(t, prev_pos)| {
                            now.duration_since(t) <= Duration::from_millis(420)
                                && prev_pos.1.abs_diff(pos.1) <= 1
                                && prev_pos.0.abs_diff(pos.0) <= 3
                        });
                        if is_double_click {
                            self.last_chat_click = None;
                            if self.can_send_in_active_chat() {
                                if let Some((_, target)) = self
                                    .hitboxes
                                    .chat_msg_reply_hitboxes
                                    .iter()
                                    .find(|(r, _)| rect_contains(*r, pos))
                                    .cloned()
                                {
                                    self.replying_to = Some(target);
                                    self.chat_focus = ChatFocus::Composer;
                                }
                            }
                        } else {
                            self.last_chat_click = Some((now, pos));
                        }
                    }
                }
            }
            MouseEventKind::Down(MouseButton::Right) => {
                if rect_contains(self.hitboxes.chat_composer_area, pos) {
                    self.paste_from_system_clipboard();
                } else if rect_contains(self.hitboxes.chat_messages_inner, pos) {
                    if self.chat_selection.is_some() {
                        self.copy_chat_selection(true);
                    } else if let Some((_, full_text)) = self
                        .hitboxes
                        .chat_msg_hitboxes
                        .iter()
                        .find(|(r, _)| rect_contains(*r, pos))
                        .cloned()
                    {
                        if !full_text.is_empty() {
                            match clipboard::copy_text(&full_text) {
                                Ok(()) => self.set_status(
                                    format!(
                                        "✓ Đã copy toàn bộ tin nhắn ({} ký tự) vào clipboard!",
                                        full_text.chars().count()
                                    ),
                                    false,
                                ),
                                Err(e) => self.set_status(format!("Không thể copy: {e}"), true),
                            }
                        }
                    }
                }
            }
            MouseEventKind::ScrollUp => {
                if rect_contains(self.hitboxes.chat_messages_area, pos) {
                    self.chat_selection = None;
                    self.chat_drag_anchor = None;
                    self.chat_scroll_from_bottom = self.chat_scroll_from_bottom.saturating_add(4);
                    self.maybe_trigger_infinite_scroll();
                } else if rect_contains(self.hitboxes.sidebar_area, pos) {
                    match self.sidebar_tab {
                        SidebarTab::Friends => self.select_prev_friend(),
                        SidebarTab::Rooms => self.select_prev_room(),
                        SidebarTab::Private => self.select_prev_private_room(),
                        SidebarTab::Social => {}
                    }
                }
            }
            MouseEventKind::ScrollDown => {
                if rect_contains(self.hitboxes.chat_messages_area, pos) {
                    self.chat_selection = None;
                    self.chat_drag_anchor = None;
                    self.chat_scroll_from_bottom = self.chat_scroll_from_bottom.saturating_sub(4);
                } else if rect_contains(self.hitboxes.sidebar_area, pos) {
                    match self.sidebar_tab {
                        SidebarTab::Friends => self.select_next_friend(),
                        SidebarTab::Rooms => self.select_next_room(),
                        SidebarTab::Private => self.select_next_private_room(),
                        SidebarTab::Social => {}
                    }
                }
            }
            _ => {}
        }
    }
    fn try_copy_active_input_selection(&mut self) -> bool {
        let selected = match self.screen {
            Screen::Setup => match self.setup_field {
                SetupField::Url => self.setup_url.selected_text(),
                SetupField::AnonKey => self.setup_key.selected_text(),
            },
            Screen::Auth => match self.auth_field {
                AuthField::Username => self.auth_username.selected_text(),
                AuthField::Password => None,
            },
            Screen::Chat => match self.overlay {
                Overlay::Search => self.search_input.selected_text(),
                Overlay::CreatePrivateRoom => match self.create_room_field {
                    CreateRoomField::Name => self.create_room_name.selected_text(),
                    CreateRoomField::Description => self.create_room_desc.selected_text(),
                },
                Overlay::JoinPrivateRoom => self.join_code_input.selected_text(),
                Overlay::SetAnnouncement => self.announcement_input.selected_text(),
                Overlay::SendImages => self.image_caption_input.selected_text(),
                Overlay::SendFiles => self.file_caption_input.selected_text(),
                Overlay::None if self.chat_focus == ChatFocus::Composer => {
                    if self.sidebar_tab == SidebarTab::Social {
                        if self.social.opened_post_id.is_some() {
                            self.social.comment_input.selected_text()
                        } else {
                            self.social.post_input.selected_text()
                        }
                    } else {
                        self.composer.selected_text()
                    }
                }
                _ => None,
            },
        };
        if let Some(text) = selected {
            match clipboard::copy_text(&text) {
                Ok(()) => self.set_status(
                    format!("✓ Đã copy {} ký tự từ ô nhập tin!", text.chars().count()),
                    false,
                ),
                Err(e) => self.set_status(format!("Không thể copy: {e}"), true),
            }
            return true;
        }
        false
    }
}

#[derive(Debug, Clone, Copy)]
enum ModAction {
    Kick,
    Ban,
    ToggleMute,
}

fn format_notification_body(content: &str, attachments: &[AttachmentMeta]) -> String {
    let text = content.trim();
    if !text.is_empty() {
        let single_line = text.replace("\r\n", " ").replace(['\n', '\r'], " ");
        let mut s: String = single_line.chars().take(160).collect();
        if single_line.chars().count() > 160 {
            s.push('…');
        }
        return s;
    }
    if attachments.is_empty() {
        return "Tin nhắn mới".to_string();
    }
    let img_count = attachments.iter().filter(|a| a.is_image()).count();
    let file_count = attachments.len().saturating_sub(img_count);
    if img_count > 0 && file_count == 0 {
        format!("📷 Đã gửi {img_count} ảnh")
    } else if file_count == 1 && img_count == 0 {
        format!("📄 Đã gửi file: {}", attachments[0].filename)
    } else if file_count > 1 && img_count == 0 {
        format!("📄 Đã gửi {file_count} file tài liệu")
    } else {
        format!("📎 Đã gửi {} tệp đính kèm", attachments.len())
    }
}

pub(crate) fn rect_contains(rect: Rect, (x, y): (u16, u16)) -> bool {
    rect.width > 0
        && rect.height > 0
        && x >= rect.x
        && x < rect.x + rect.width
        && y >= rect.y
        && y < rect.y + rect.height
}

pub(crate) fn is_paste_shortcut(key: KeyEvent) -> bool {
    match key.code {
        KeyCode::Char('v') | KeyCode::Char('V') => key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER),
        #[cfg(target_os = "macos")]
        KeyCode::Char('√') => !key.modifiers.contains(KeyModifiers::CONTROL),
        _ => false,
    }
}

pub(crate) fn apply_text_key(input: &mut TextInput, key: KeyEvent) {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    let cmd = key.modifiers.contains(KeyModifiers::SUPER);

    if is_paste_shortcut(key) {
        if let ClipboardContent::Text(text) = clipboard::read_clipboard() {
            input.insert_str(&text);
        }
        return;
    }

    match key.code {
        KeyCode::Char('a') | KeyCode::Char('A') if (ctrl || cmd) && !alt => {
            input.select_all();
        }
        KeyCode::Char('x') | KeyCode::Char('X') if (ctrl || cmd) && !alt => {
            if let Some(sel) = input.selected_text() {
                let _ = clipboard::copy_text(&sel);
                input.delete_selection();
            }
        }
        // macOS Terminal.app sends Alt+b / Alt+f for Option+Left / Option+Right
        KeyCode::Char('b') | KeyCode::Char('B') if alt && !ctrl && !cmd => {
            if shift {
                input.select_word_left();
            } else {
                input.move_word_left();
            }
        }
        KeyCode::Char('f') | KeyCode::Char('F') if alt && !ctrl && !cmd => {
            if shift {
                input.select_word_right();
            } else {
                input.move_word_right();
            }
        }
        // Delete previous word (Ctrl+W or Option+Backspace)
        KeyCode::Char('w') | KeyCode::Char('W') if ctrl && !alt && !cmd => {
            input.delete_word_backward();
        }
        KeyCode::Backspace if alt => input.delete_word_backward(),
        KeyCode::Backspace if cmd => input.delete_to_line_start(),
        KeyCode::Char(c) => {
            if !ctrl && !alt && !cmd {
                input.insert_char(c);
            }
        }
        KeyCode::Backspace => input.backspace(),
        KeyCode::Delete => input.delete(),
        KeyCode::Left if cmd && shift => input.select_home(),
        KeyCode::Right if cmd && shift => input.select_end(),
        KeyCode::Left if cmd => input.move_home(),
        KeyCode::Right if cmd => input.move_end(),
        KeyCode::Left if (alt || ctrl) && shift => input.select_word_left(),
        KeyCode::Right if (alt || ctrl) && shift => input.select_word_right(),
        KeyCode::Left if alt || ctrl => input.move_word_left(),
        KeyCode::Right if alt || ctrl => input.move_word_right(),
        KeyCode::Left if shift => input.select_left(),
        KeyCode::Right if shift => input.select_right(),
        KeyCode::Home if shift => input.select_home(),
        KeyCode::End if shift => input.select_end(),
        KeyCode::Left => input.move_left(),
        KeyCode::Right => input.move_right(),
        KeyCode::Home => input.move_home(),
        KeyCode::End => input.move_end(),
        _ => {}
    }
}

fn detect_friend_presence_changes(
    friends: &[FriendSummary],
    prev_map: &mut HashMap<Uuid, bool>,
) -> (Vec<String>, Vec<String>) {
    let active_ids: HashSet<Uuid> = friends.iter().map(|f| f.user_id).collect();
    prev_map.retain(|id, _| active_ids.contains(id));

    let mut went_online = Vec::new();
    let mut went_offline = Vec::new();

    for f in friends {
        match prev_map.insert(f.user_id, f.is_online) {
            Some(prev_online) if prev_online != f.is_online => {
                if f.is_online {
                    went_online.push(f.username.clone());
                } else {
                    went_offline.push(f.username.clone());
                }
            }
            _ => {}
        }
    }

    (went_online, went_offline)
}

fn format_presence_users(users: &[String]) -> String {
    match users.len() {
        0 => String::new(),
        1..=3 => users
            .iter()
            .map(|u| format!("@{u}"))
            .collect::<Vec<_>>()
            .join(", "),
        n => {
            let head = users[..3]
                .iter()
                .map(|u| format!("@{u}"))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{head} và {} người khác", n - 3)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_friend(id: Uuid, username: &str, is_online: bool) -> FriendSummary {
        FriendSummary {
            user_id: id,
            username: username.to_string(),
            is_online,
            last_seen_at: Utc::now(),
            unread_count: 0,
            last_message: None,
            last_message_at: None,
            public_key: None,
            peer_last_read_id: 0,
            is_typing: false,
            chat_rev: 0,
        }
    }

    #[test]
    fn presence_changes_detect_online_and_offline_without_spurious_alerts() {
        let u1 = Uuid::from_u128(1);
        let u2 = Uuid::from_u128(2);
        let u3 = Uuid::from_u128(3);

        let mut prev = HashMap::new();
        prev.insert(u1, false);
        prev.insert(u2, true);

        // Unchanged poll -> no notifications
        let poll0 = vec![mk_friend(u1, "alice", false), mk_friend(u2, "bob", true)];
        let (on0, off0) = detect_friend_presence_changes(&poll0, &mut prev);
        assert!(on0.is_empty());
        assert!(off0.is_empty());

        // u1 goes Online, u2 goes Offline, u3 is newly added -> only u1 and u2 alert
        let poll1 = vec![
            mk_friend(u1, "alice", true),
            mk_friend(u2, "bob", false),
            mk_friend(u3, "carol", true),
        ];
        let (on1, off1) = detect_friend_presence_changes(&poll1, &mut prev);
        assert_eq!(on1, vec!["alice"]);
        assert_eq!(off1, vec!["bob"]);
        assert_eq!(prev.get(&u3), Some(&true));

        // u2 unfriended, u3 goes Offline -> u2 pruned, u3 alerts Offline
        let poll2 = vec![mk_friend(u1, "alice", true), mk_friend(u3, "carol", false)];
        let (on2, off2) = detect_friend_presence_changes(&poll2, &mut prev);
        assert!(on2.is_empty());
        assert_eq!(off2, vec!["carol"]);
        assert!(!prev.contains_key(&u2));
    }

    #[test]
    fn format_presence_users_handles_single_batch_and_overflow() {
        assert_eq!(format_presence_users(&["alice".into()]), "@alice");
        assert_eq!(
            format_presence_users(&["alice".into(), "bob".into()]),
            "@alice, @bob"
        );
        assert_eq!(
            format_presence_users(&[
                "a".into(),
                "b".into(),
                "c".into(),
                "d".into(),
                "e".into(),
            ]),
            "@a, @b, @c và 2 người khác"
        );
    }
}
