use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use uuid::Uuid;

use crate::app::{
    apply_text_key, is_paste_shortcut, rect_contains, App, BackendEvent, ChatFocus, ConfirmAction,
    Overlay,
};
use crate::clipboard::{self, ClipboardContent};
use crate::input::TextInput;
use crate::media::{self, PreparedImage, MAX_IMAGES_PER_SEND};
use crate::models::{SocialComment, SocialPost};

pub const SOCIAL_PAGE_SIZE: i32 = 15;
pub const MAX_COMMENT_DEPTH: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocialFeedFilter {
    Latest,
    Top,
    Mine,
}

impl SocialFeedFilter {
    pub fn as_sort_and_mine(self) -> (&'static str, bool) {
        match self {
            SocialFeedFilter::Latest => ("new", false),
            SocialFeedFilter::Top => ("top", false),
            SocialFeedFilter::Mine => ("new", true),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SocialFeedFilter::Latest => "Mới nhất",
            SocialFeedFilter::Top => "Nổi bật",
            SocialFeedFilter::Mine => "Bài của tôi",
        }
    }

    pub fn next(self) -> Self {
        match self {
            SocialFeedFilter::Latest => SocialFeedFilter::Top,
            SocialFeedFilter::Top => SocialFeedFilter::Mine,
            SocialFeedFilter::Mine => SocialFeedFilter::Latest,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SocialReplyTarget {
    pub comment_id: i64,
    pub author_username: String,
    pub depth: u8,
    pub preview: String,
}

#[derive(Debug, Clone)]
pub struct FlattenedComment {
    pub comment: SocialComment,
    pub is_last_sibling: bool,
    /// For each ancestor level (0..depth-1), whether that ancestor still has following siblings.
    pub ancestor_has_next: Vec<bool>,
}

/// Organizes a flat list of comments (from a single post) into an ordered 3-level hierarchy:
/// Level 1 -> its Level 2 replies -> each Level 2's Level 3 replies.
pub fn flatten_comments_tree(comments: &[SocialComment]) -> Vec<FlattenedComment> {
    if comments.is_empty() {
        return Vec::new();
    }

    let id_set: HashSet<i64> = comments.iter().map(|c| c.id).collect();
    let mut children_map: HashMap<i64, Vec<&SocialComment>> = HashMap::new();
    let mut roots: Vec<&SocialComment> = Vec::new();

    for c in comments {
        match c.parent_id {
            Some(pid) if id_set.contains(&pid) && c.depth > 1 => {
                children_map.entry(pid).or_default().push(c);
            }
            _ => {
                roots.push(c);
            }
        }
    }

    let mut out = Vec::with_capacity(comments.len());

    fn dfs(
        node: &SocialComment,
        is_last: bool,
        ancestors: &mut Vec<bool>,
        children_map: &HashMap<i64, Vec<&SocialComment>>,
        out: &mut Vec<FlattenedComment>,
    ) {
        out.push(FlattenedComment {
            comment: node.clone(),
            is_last_sibling: is_last,
            ancestor_has_next: ancestors.clone(),
        });

        if let Some(kids) = children_map.get(&node.id) {
            if node.depth >= 1 {
                ancestors.push(!is_last);
            }
            let len = kids.len();
            for (idx, child) in kids.iter().enumerate() {
                dfs(child, idx + 1 == len, ancestors, children_map, out);
            }
            if node.depth >= 1 {
                ancestors.pop();
            }
        }
    }

    let root_len = roots.len();
    let mut ancestors = Vec::new();
    for (idx, root) in roots.iter().enumerate() {
        dfs(
            root,
            idx + 1 == root_len,
            &mut ancestors,
            &children_map,
            &mut out,
        );
    }

    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocialMenuAction {
    NewPost,
    AttachImages,
    PasteClipboard,
    Upvote,
    Downvote,
    OpenComments,
    ViewImages,
    CycleFilter,
    Refresh,
    DeleteSelected,
    WriteComment,
    ReplyComment,
    BackToFeed,
}

#[derive(Debug, Clone, Copy)]
pub struct SocialMenuEntry {
    pub action: SocialMenuAction,
    pub key_hint: &'static str,
    pub label: &'static str,
}

pub const FEED_MENU_ENTRIES: &[SocialMenuEntry] = &[
    SocialMenuEntry {
        action: SocialMenuAction::NewPost,
        key_hint: "i / c",
        label: "✍  Viết bài mới",
    },
    SocialMenuEntry {
        action: SocialMenuAction::AttachImages,
        key_hint: "p / ^P",
        label: "📷 Đính kèm ảnh vào bài (tối đa 9 ảnh)",
    },
    SocialMenuEntry {
        action: SocialMenuAction::PasteClipboard,
        key_hint: "Ctrl+V",
        label: "📋 Dán ảnh hoặc nội dung từ Clipboard",
    },
    SocialMenuEntry {
        action: SocialMenuAction::Upvote,
        key_hint: "a / +",
        label: "▲  UpVote bài viết đang chọn",
    },
    SocialMenuEntry {
        action: SocialMenuAction::Downvote,
        key_hint: "z / -",
        label: "▼  DownVote bài viết đang chọn",
    },
    SocialMenuEntry {
        action: SocialMenuAction::OpenComments,
        key_hint: "Enter",
        label: "💬 Mở chi tiết & Bình luận 3 cấp",
    },
    SocialMenuEntry {
        action: SocialMenuAction::ViewImages,
        key_hint: "v",
        label: "🖼  Xem ảnh HD & tải ảnh gốc",
    },
    SocialMenuEntry {
        action: SocialMenuAction::CycleFilter,
        key_hint: "t",
        label: "🔀 Đổi bộ lọc (Mới nhất / Nổi bật / Bài của tôi)",
    },
    SocialMenuEntry {
        action: SocialMenuAction::Refresh,
        key_hint: "r",
        label: "↻  Làm mới bảng tin Social Net",
    },
    SocialMenuEntry {
        action: SocialMenuAction::DeleteSelected,
        key_hint: "D",
        label: "🗑  Xóa bài viết đang chọn (của bạn)",
    },
];

pub const DETAIL_MENU_ENTRIES: &[SocialMenuEntry] = &[
    SocialMenuEntry {
        action: SocialMenuAction::WriteComment,
        key_hint: "i / c",
        label: "💬 Viết bình luận mới (Cấp 1)",
    },
    SocialMenuEntry {
        action: SocialMenuAction::ReplyComment,
        key_hint: "R / ↵",
        label: "↩  Trả lời bình luận đang chọn (tối đa 3 cấp)",
    },
    SocialMenuEntry {
        action: SocialMenuAction::Upvote,
        key_hint: "a / +",
        label: "▲  UpVote bình luận / bài viết",
    },
    SocialMenuEntry {
        action: SocialMenuAction::Downvote,
        key_hint: "z / -",
        label: "▼  DownVote bình luận / bài viết",
    },
    SocialMenuEntry {
        action: SocialMenuAction::ViewImages,
        key_hint: "v",
        label: "🖼  Xem ảnh HD & tải ảnh gốc",
    },
    SocialMenuEntry {
        action: SocialMenuAction::Refresh,
        key_hint: "r",
        label: "↻  Tải lại danh sách bình luận",
    },
    SocialMenuEntry {
        action: SocialMenuAction::DeleteSelected,
        key_hint: "D",
        label: "🗑  Xóa bình luận / bài viết đang chọn",
    },
    SocialMenuEntry {
        action: SocialMenuAction::BackToFeed,
        key_hint: "Esc",
        label: "←  Quay lại bảng tin Social Net",
    },
];

#[derive(Debug, Clone, Default)]
pub struct SocialHitboxes {
    // Header & F2 action popup
    pub btn_social_menu: Rect,
    pub menu_rows: Vec<(Rect, SocialMenuAction)>,

    // Sidebar controls
    pub btn_new_post: Rect,
    pub btn_refresh: Rect,
    pub filter_latest: Rect,
    pub filter_top: Rect,
    pub filter_mine: Rect,
    pub sidebar_posts_area: Rect,
    pub sidebar_post_rows: Vec<(Rect, i64)>,

    // Main pane: inline post composer (Feed view)
    pub composer_area: Rect,
    pub btn_attach_image: Rect,
    pub btn_paste: Rect,
    pub btn_publish_post: Rect,
    pub btn_clear_images: Rect,
    pub pending_img_remove_btns: Vec<(Rect, usize)>,

    // Feed area & per-post buttons
    pub feed_area: Rect,
    pub btn_jump_top: Rect,
    pub post_card_hitboxes: Vec<(Rect, i64)>,
    pub post_upvote_hitboxes: Vec<(Rect, i64)>,
    pub post_downvote_hitboxes: Vec<(Rect, i64)>,
    pub post_comment_hitboxes: Vec<(Rect, i64)>,
    pub post_delete_hitboxes: Vec<(Rect, i64)>,
    pub post_image_hitboxes: Vec<(Rect, Uuid)>,

    // Post Detail & 3-level comments view
    pub btn_back_to_feed: Rect,
    pub detail_scroll_area: Rect,
    pub comment_row_hitboxes: Vec<(Rect, i64)>,
    pub comment_upvote_hitboxes: Vec<(Rect, i64)>,
    pub comment_downvote_hitboxes: Vec<(Rect, i64)>,
    pub comment_reply_hitboxes: Vec<(Rect, SocialReplyTarget)>,
    pub comment_delete_hitboxes: Vec<(Rect, i64)>,
    pub comment_composer_area: Rect,
    pub btn_cancel_comment_reply: Rect,
    pub btn_send_comment: Rect,
}

impl SocialHitboxes {
    pub fn clear_frame(&mut self) {
        self.btn_social_menu = Rect::default();
        self.menu_rows.clear();
        self.btn_new_post = Rect::default();
        self.btn_refresh = Rect::default();
        self.filter_latest = Rect::default();
        self.filter_top = Rect::default();
        self.filter_mine = Rect::default();
        self.sidebar_posts_area = Rect::default();
        self.sidebar_post_rows.clear();

        self.composer_area = Rect::default();
        self.btn_attach_image = Rect::default();
        self.btn_paste = Rect::default();
        self.btn_publish_post = Rect::default();
        self.btn_clear_images = Rect::default();
        self.pending_img_remove_btns.clear();

        self.feed_area = Rect::default();
        self.btn_jump_top = Rect::default();
        self.post_card_hitboxes.clear();
        self.post_upvote_hitboxes.clear();
        self.post_downvote_hitboxes.clear();
        self.post_comment_hitboxes.clear();
        self.post_delete_hitboxes.clear();
        self.post_image_hitboxes.clear();

        self.btn_back_to_feed = Rect::default();
        self.detail_scroll_area = Rect::default();
        self.comment_row_hitboxes.clear();
        self.comment_upvote_hitboxes.clear();
        self.comment_downvote_hitboxes.clear();
        self.comment_reply_hitboxes.clear();
        self.comment_delete_hitboxes.clear();
        self.comment_composer_area = Rect::default();
        self.btn_cancel_comment_reply = Rect::default();
        self.btn_send_comment = Rect::default();
    }
}

pub struct SocialState {
    pub filter: SocialFeedFilter,
    pub posts: Vec<SocialPost>,
    pub selected_post_id: Option<i64>,
    pub loaded_once: bool,
    pub loading_initial: bool,
    pub loading_more: bool,
    pub has_more: bool,
    pub feed_scroll: usize,
    pub feed_max_scroll: usize,
    pub sidebar_scroll: usize,
    /// Rendered starting line index in the feed for each post ID (used for jump-to-post).
    pub post_line_offsets: HashMap<i64, usize>,
    /// Rendered starting line index in the detail view for each comment ID.
    pub comment_line_offsets: HashMap<i64, usize>,

    // Inline post composer
    pub post_input: TextInput,
    pub pending_images: Vec<PreparedImage>,
    pub uploading_post: bool,
    pub upload_status: Option<String>,

    // Post detail & 3-level comments view
    pub opened_post_id: Option<i64>,
    pub comments_by_post: HashMap<i64, Vec<SocialComment>>,
    pub comments_loading: bool,
    pub detail_scroll: usize,
    pub detail_max_scroll: usize,
    pub selected_comment_id: Option<i64>,
    pub comment_input: TextInput,
    pub replying_comment: Option<SocialReplyTarget>,
    pub sending_comment: bool,

    pub hitboxes: SocialHitboxes,
}

impl Default for SocialState {
    fn default() -> Self {
        Self {
            filter: SocialFeedFilter::Latest,
            posts: Vec::new(),
            selected_post_id: None,
            loaded_once: false,
            loading_initial: false,
            loading_more: false,
            has_more: true,
            feed_scroll: 0,
            feed_max_scroll: 0,
            sidebar_scroll: 0,
            post_line_offsets: HashMap::new(),
            comment_line_offsets: HashMap::new(),
            post_input: TextInput::default(),
            pending_images: Vec::new(),
            uploading_post: false,
            upload_status: None,
            opened_post_id: None,
            comments_by_post: HashMap::new(),
            comments_loading: false,
            detail_scroll: 0,
            detail_max_scroll: 0,
            selected_comment_id: None,
            comment_input: TextInput::default(),
            replying_comment: None,
            sending_comment: false,
            hitboxes: SocialHitboxes::default(),
        }
    }
}

impl SocialState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn selected_post(&self) -> Option<&SocialPost> {
        let id = self.selected_post_id?;
        self.posts.iter().find(|p| p.id == id)
    }

    pub fn opened_post(&self) -> Option<&SocialPost> {
        let id = self.opened_post_id?;
        self.posts.iter().find(|p| p.id == id)
    }

    pub fn opened_comments(&self) -> &[SocialComment] {
        self.opened_post_id
            .and_then(|pid| self.comments_by_post.get(&pid))
            .map_or(&[], Vec::as_slice)
    }
}

impl App {
    pub fn social_menu_entries(&self) -> &'static [SocialMenuEntry] {
        if self.social.opened_post_id.is_some() {
            DETAIL_MENU_ENTRIES
        } else {
            FEED_MENU_ENTRIES
        }
    }

    pub fn execute_social_menu_action(&mut self, action: SocialMenuAction) {
        self.overlay = Overlay::None;
        let my_id = self.session.as_ref().map(|s| s.user_id);
        match action {
            SocialMenuAction::NewPost => {
                self.social.opened_post_id = None;
                self.chat_focus = ChatFocus::Composer;
            }
            SocialMenuAction::AttachImages => {
                self.social.opened_post_id = None;
                self.chat_focus = ChatFocus::Composer;
                self.social_launch_image_picker();
            }
            SocialMenuAction::PasteClipboard => {
                self.social_paste_from_clipboard();
            }
            SocialMenuAction::Upvote => {
                if let Some(pid) = self.social.opened_post_id {
                    if let Some(cid) = self.social.selected_comment_id {
                        self.social_vote_comment(pid, cid, 1);
                    } else {
                        self.social_vote_post(pid, 1);
                    }
                } else if let Some(pid) = self.social.selected_post_id {
                    self.social_vote_post(pid, 1);
                }
            }
            SocialMenuAction::Downvote => {
                if let Some(pid) = self.social.opened_post_id {
                    if let Some(cid) = self.social.selected_comment_id {
                        self.social_vote_comment(pid, cid, -1);
                    } else {
                        self.social_vote_post(pid, -1);
                    }
                } else if let Some(pid) = self.social.selected_post_id {
                    self.social_vote_post(pid, -1);
                }
            }
            SocialMenuAction::OpenComments => {
                if let Some(pid) = self.social.selected_post_id {
                    self.social_open_post(pid);
                }
            }
            SocialMenuAction::ViewImages => {
                self.open_image_viewer_overlay();
            }
            SocialMenuAction::CycleFilter => {
                let next = self.social.filter.next();
                self.set_social_filter(next);
            }
            SocialMenuAction::Refresh => {
                if let Some(pid) = self.social.opened_post_id {
                    self.social_load_comments(pid);
                    self.set_status("Đang tải lại bình luận...", false);
                } else {
                    self.social.feed_scroll = 0;
                    self.load_social_posts(true);
                    self.set_status("Đang làm mới bảng tin Social Net...", false);
                }
            }
            SocialMenuAction::DeleteSelected => {
                if let Some(post_id) = self.social.opened_post_id {
                    let post_author_id = self.social.opened_post().map(|p| p.author_id);
                    if let Some(cid) = self.social.selected_comment_id {
                        if let Some(c) = self.social.opened_comments().iter().find(|c| c.id == cid) {
                            if Some(c.author_id) == my_id || post_author_id == my_id {
                                self.overlay = Overlay::Confirm(ConfirmAction::DeleteSocialComment {
                                    post_id,
                                    comment_id: cid,
                                });
                            } else {
                                self.set_status("Bạn không có quyền xóa bình luận này", true);
                            }
                        }
                    } else if post_author_id == my_id {
                        self.overlay = Overlay::Confirm(ConfirmAction::DeleteSocialPost { post_id });
                    } else {
                        self.set_status("Bạn chỉ có thể xóa bài viết của chính mình", true);
                    }
                } else if let Some(post) = self.social.selected_post() {
                    if Some(post.author_id) == my_id {
                        self.overlay = Overlay::Confirm(ConfirmAction::DeleteSocialPost {
                            post_id: post.id,
                        });
                    } else {
                        self.set_status("Bạn chỉ có thể xóa bài viết của chính mình", true);
                    }
                }
            }
            SocialMenuAction::WriteComment => {
                self.social.replying_comment = None;
                self.chat_focus = ChatFocus::Composer;
            }
            SocialMenuAction::ReplyComment => {
                if let Some(cid) = self.social.selected_comment_id {
                    if let Some(c) = self
                        .social
                        .opened_comments()
                        .iter()
                        .find(|c| c.id == cid)
                        .cloned()
                    {
                        self.social_start_reply_to_comment(&c);
                    }
                } else {
                    self.chat_focus = ChatFocus::Composer;
                }
            }
            SocialMenuAction::BackToFeed => {
                self.social_close_post();
            }
        }
    }

    pub fn set_social_filter(&mut self, filter: SocialFeedFilter) {
        if self.social.filter == filter && self.social.loaded_once {
            return;
        }
        self.social.filter = filter;
        self.social.opened_post_id = None;
        self.social.replying_comment = None;
        self.social.feed_scroll = 0;
        self.social.sidebar_scroll = 0;
        self.load_social_posts(true);
    }

    pub fn load_social_posts(&mut self, reset: bool) {
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        if reset {
            if self.social.loading_initial {
                return;
            }
            self.social.loading_initial = true;
            self.social.loading_more = false;
            self.social.has_more = true;
        } else {
            if self.social.loading_initial || self.social.loading_more || !self.social.has_more {
                return;
            }
            self.social.loading_more = true;
        }

        let filter = self.social.filter;
        let (sort, author_only) = filter.as_sort_and_mine();
        let before_id = if !reset && sort == "new" {
            self.social.posts.last().map(|p| p.id)
        } else {
            None
        };
        let offset = if !reset && sort == "top" {
            self.social.posts.len() as i32
        } else {
            0
        };

        let tx = self.tx.clone();
        let sort_owned = sort.to_string();
        tokio::spawn(async move {
            let result = client
                .social_get_posts(
                    &session.token,
                    before_id,
                    SOCIAL_PAGE_SIZE,
                    &sort_owned,
                    author_only,
                    offset,
                )
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::SocialPostsLoaded {
                filter,
                append: !reset,
                result,
            });
        });
    }

    pub fn maybe_trigger_social_infinite_scroll(&mut self) {
        if self.social.opened_post_id.is_some()
            || !self.social.loaded_once
            || self.social.loading_initial
            || self.social.loading_more
            || !self.social.has_more
        {
            return;
        }
        let near_bottom = self.social.feed_max_scroll > 0
            && self.social.feed_scroll.saturating_add(14) >= self.social.feed_max_scroll;
        if near_bottom {
            self.load_social_posts(false);
        }
    }

    pub fn social_launch_image_picker(&mut self) {
        if self.social.uploading_post {
            return;
        }
        if self.social.pending_images.len() >= MAX_IMAGES_PER_SEND {
            self.set_status(
                format!("Mỗi bài viết chỉ đính kèm tối đa {MAX_IMAGES_PER_SEND} ảnh"),
                true,
            );
            return;
        }
        let remaining = MAX_IMAGES_PER_SEND - self.social.pending_images.len();
        self.busy_label = Some("Đang mở cửa sổ chọn ảnh cho bài viết...".into());
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let paths = media::pick_image_files_dialog();
            let mut added = Vec::new();
            let mut errors = Vec::new();
            if paths.len() > remaining {
                errors.push(format!(
                    "Chỉ nhận tối đa {MAX_IMAGES_PER_SEND} ảnh/bài (đã lấy {remaining} ảnh đầu)"
                ));
            }
            for p in paths.into_iter().take(remaining) {
                match media::prepare_image(&p) {
                    Ok(img) => added.push(img),
                    Err(e) => errors.push(e.to_string()),
                }
            }
            let _ = tx.send(BackendEvent::SocialImagesPrepared { added, errors });
        });
    }

    pub fn social_prepare_and_add_images(&mut self, paths: Vec<PathBuf>) {
        if self.social.uploading_post {
            return;
        }
        let img_paths: Vec<PathBuf> = paths
            .into_iter()
            .filter(|p| p.is_file() && media::is_image_path(p))
            .collect();
        if img_paths.is_empty() {
            self.set_status("Bài viết Social Net hiện chỉ hỗ trợ đính kèm tệp ảnh (PNG/JPG/WEBP/GIF...)", true);
            return;
        }
        if self.social.pending_images.len() >= MAX_IMAGES_PER_SEND {
            self.set_status(
                format!("Đã đủ tối đa {MAX_IMAGES_PER_SEND} ảnh cho bài viết"),
                true,
            );
            return;
        }
        let remaining = MAX_IMAGES_PER_SEND - self.social.pending_images.len();
        self.busy_label = Some("Đang tối ưu preview ảnh cho bài viết...".into());
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let mut added = Vec::new();
            let mut errors = Vec::new();
            for p in img_paths.into_iter().take(remaining) {
                match media::prepare_image(&p) {
                    Ok(img) => added.push(img),
                    Err(e) => errors.push(e.to_string()),
                }
            }
            let _ = tx.send(BackendEvent::SocialImagesPrepared { added, errors });
        });
    }

    pub fn social_prepare_clipboard_image(&mut self, filename: String, bytes: Vec<u8>) {
        if self.social.uploading_post {
            return;
        }
        if self.social.pending_images.len() >= MAX_IMAGES_PER_SEND {
            self.set_status(
                format!("Đã đủ tối đa {MAX_IMAGES_PER_SEND} ảnh cho bài viết"),
                true,
            );
            return;
        }
        let mime = if filename.ends_with(".bmp") {
            "image/bmp".to_string()
        } else {
            "image/png".to_string()
        };
        self.busy_label = Some("Đang xử lý ảnh dán từ Clipboard...".into());
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let (added, errors) = match media::prepare_image_from_bytes(filename, mime, bytes) {
                Ok(img) => (vec![img], Vec::new()),
                Err(e) => (Vec::new(), vec![e.to_string()]),
            };
            let _ = tx.send(BackendEvent::SocialImagesPrepared { added, errors });
        });
    }

    pub fn social_remove_pending_image(&mut self, idx: usize) {
        if idx < self.social.pending_images.len() {
            self.social.pending_images.remove(idx);
        }
    }

    pub fn social_submit_post(&mut self) {
        if self.social.uploading_post {
            return;
        }
        let content = self.social.post_input.as_str().trim().to_string();
        let images = self.social.pending_images.clone();
        if content.is_empty() && images.is_empty() {
            self.set_status("Hãy nhập nội dung hoặc đính kèm ít nhất 1 ảnh để đăng bài!", true);
            return;
        }
        if content.chars().count() > 8000 {
            self.set_status("Nội dung bài viết tối đa 8000 ký tự", true);
            return;
        }
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };

        let total_imgs = images.len();
        self.social.uploading_post = true;
        self.social.upload_status = Some(if total_imgs > 0 {
            format!("Đang tải ảnh 1/{total_imgs}...")
        } else {
            "Đang đăng bài viết...".to_string()
        });

        let tx = self.tx.clone();
        tokio::spawn(async move {
            let mut uploaded_ids = Vec::with_capacity(total_imgs);
            for (idx, img) in images.iter().enumerate() {
                let n = idx + 1;
                let fname = img.filename.clone();
                let _ = tx.send(BackendEvent::SocialUploadProgress {
                    text: format!(
                        "Đang tải ảnh {n}/{total_imgs}: {fname} ({})...",
                        media::format_bytes(img.original_bytes.len())
                    ),
                });
                let tx_prog = tx.clone();
                let fname_inner = fname.clone();
                match client
                    .upload_prepared_image(&session.token, img, |chunk_done, chunk_total| {
                        let _ = tx_prog.send(BackendEvent::SocialUploadProgress {
                            text: format!(
                                "Đang tải ảnh {n}/{total_imgs}: {fname_inner} ({chunk_done}/{chunk_total})..."
                            ),
                        });
                    })
                    .await
                {
                    Ok(att_id) => uploaded_ids.push(att_id),
                    Err(e) => {
                        let _ = tx.send(BackendEvent::SocialPostCreated {
                            result: Err(format!("Ảnh {n}/{total_imgs} ({fname}): {e}")),
                        });
                        return;
                    }
                }
            }

            if total_imgs > 0 {
                let _ = tx.send(BackendEvent::SocialUploadProgress {
                    text: "Đang xuất bản bài viết...".to_string(),
                });
            }

            let result = client
                .social_create_post(&session.token, &content, &uploaded_ids)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::SocialPostCreated { result });
        });
    }

    pub fn social_vote_post(&mut self, post_id: i64, vote: i8) {
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = client
                .social_vote_post(&session.token, post_id, vote)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::SocialPostVoted { post_id, result });
        });
    }

    pub fn social_open_post(&mut self, post_id: i64) {
        self.social.selected_post_id = Some(post_id);
        self.social.opened_post_id = Some(post_id);
        self.social.detail_scroll = 0;
        self.social.selected_comment_id = None;
        self.social.replying_comment = None;
        self.social.comment_input.clear();
        self.chat_focus = ChatFocus::Sidebar;
        self.social_load_comments(post_id);
    }

    pub fn social_close_post(&mut self) {
        self.social.opened_post_id = None;
        self.social.selected_comment_id = None;
        self.social.replying_comment = None;
        self.social.comment_input.clear();
        self.chat_focus = ChatFocus::Sidebar;
    }

    pub fn social_load_comments(&mut self, post_id: i64) {
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        self.social.comments_loading = true;
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = client
                .social_get_comments(&session.token, post_id)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::SocialCommentsLoaded { post_id, result });
        });
    }

    pub fn social_submit_comment(&mut self) {
        if self.social.sending_comment {
            return;
        }
        let Some(post_id) = self.social.opened_post_id else {
            return;
        };
        let content = self.social.comment_input.as_str().trim().to_string();
        if content.is_empty() {
            return;
        }
        if content.chars().count() > 4000 {
            self.set_status("Bình luận tối đa 4000 ký tự", true);
            return;
        }
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        let parent_id = self.social.replying_comment.as_ref().map(|r| r.comment_id);
        self.social.sending_comment = true;
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = client
                .social_create_comment(&session.token, post_id, &content, parent_id)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::SocialCommentCreated { post_id, result });
        });
    }

    pub fn social_vote_comment(&mut self, post_id: i64, comment_id: i64, vote: i8) {
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = client
                .social_vote_comment(&session.token, comment_id, vote)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::SocialCommentVoted {
                post_id,
                comment_id,
                result,
            });
        });
    }

    pub fn social_delete_post(&mut self, post_id: i64) {
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = client
                .social_delete_post(&session.token, post_id)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::SocialPostDeleted { post_id, result });
        });
    }

    pub fn social_delete_comment(&mut self, post_id: i64, comment_id: i64) {
        let (Some(client), Some(session)) = (self.client.clone(), self.session.clone()) else {
            return;
        };
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = client
                .social_delete_comment(&session.token, comment_id)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BackendEvent::SocialCommentDeleted {
                post_id,
                comment_id,
                result,
            });
        });
    }

    pub fn social_select_post(&mut self, post_id: i64, jump_feed: bool) {
        self.social.selected_post_id = Some(post_id);
        if jump_feed {
            if let Some(&line_off) = self.social.post_line_offsets.get(&post_id) {
                self.social.feed_scroll = line_off.min(self.social.feed_max_scroll);
            }
        }
    }

    pub fn social_select_next_post(&mut self) {
        if self.social.posts.is_empty() {
            return;
        }
        let cur_idx = self
            .social
            .selected_post_id
            .and_then(|id| self.social.posts.iter().position(|p| p.id == id));
        let next_idx = match cur_idx {
            Some(i) => (i + 1).min(self.social.posts.len() - 1),
            None => 0,
        };
        let next_id = self.social.posts[next_idx].id;
        self.social_select_post(next_id, true);
        if next_idx + 3 >= self.social.posts.len() {
            self.load_social_posts(false);
        }
    }

    pub fn social_select_prev_post(&mut self) {
        if self.social.posts.is_empty() {
            return;
        }
        let cur_idx = self
            .social
            .selected_post_id
            .and_then(|id| self.social.posts.iter().position(|p| p.id == id));
        let prev_idx = match cur_idx {
            Some(i) => i.saturating_sub(1),
            None => 0,
        };
        let prev_id = self.social.posts[prev_idx].id;
        self.social_select_post(prev_id, true);
    }

    pub fn social_select_next_comment(&mut self) {
        let flat = flatten_comments_tree(self.social.opened_comments());
        if flat.is_empty() {
            return;
        }
        let cur_idx = self
            .social
            .selected_comment_id
            .and_then(|id| flat.iter().position(|f| f.comment.id == id));
        let next_idx = match cur_idx {
            Some(i) => (i + 1).min(flat.len() - 1),
            None => 0,
        };
        let next_id = flat[next_idx].comment.id;
        self.social.selected_comment_id = Some(next_id);
        if let Some(&line_off) = self.social.comment_line_offsets.get(&next_id) {
            self.social.detail_scroll = line_off.saturating_sub(2).min(self.social.detail_max_scroll);
        }
    }

    pub fn social_select_prev_comment(&mut self) {
        let flat = flatten_comments_tree(self.social.opened_comments());
        if flat.is_empty() {
            return;
        }
        let cur_idx = self
            .social
            .selected_comment_id
            .and_then(|id| flat.iter().position(|f| f.comment.id == id));
        let prev_idx = match cur_idx {
            Some(i) => i.saturating_sub(1),
            None => 0,
        };
        let prev_id = flat[prev_idx].comment.id;
        self.social.selected_comment_id = Some(prev_id);
        if let Some(&line_off) = self.social.comment_line_offsets.get(&prev_id) {
            self.social.detail_scroll = line_off.saturating_sub(2).min(self.social.detail_max_scroll);
        }
    }

    pub fn social_start_reply_to_comment(&mut self, comment: &SocialComment) {
        if comment.depth >= MAX_COMMENT_DEPTH {
            self.set_status("Bình luận chỉ hỗ trợ tối đa 3 cấp (Cấp 1 → 2 → 3)", true);
            return;
        }
        let single_line = comment.content.replace("\r\n", " ").replace(['\n', '\r'], " ");
        let mut preview: String = single_line.chars().take(60).collect();
        if single_line.chars().count() > 60 {
            preview.push('…');
        }
        self.social.replying_comment = Some(SocialReplyTarget {
            comment_id: comment.id,
            author_username: comment.author_username.clone(),
            depth: comment.depth,
            preview,
        });
        self.chat_focus = ChatFocus::Composer;
    }

    pub fn social_paste_from_clipboard(&mut self) {
        if self.social.uploading_post {
            return;
        }
        match clipboard::read_clipboard() {
            ClipboardContent::Files(paths) => {
                if self.social.opened_post_id.is_none() {
                    self.social_prepare_and_add_images(paths);
                    self.chat_focus = ChatFocus::Composer;
                } else {
                    self.set_status("Đính kèm ảnh chỉ hỗ trợ ở khung đăng bài viết", true);
                }
            }
            ClipboardContent::Image { filename, bytes } => {
                if self.social.opened_post_id.is_none() {
                    self.social_prepare_clipboard_image(filename, bytes);
                    self.chat_focus = ChatFocus::Composer;
                } else {
                    self.set_status("Đính kèm ảnh chỉ hỗ trợ ở khung đăng bài viết", true);
                }
            }
            ClipboardContent::Text(text) => {
                self.social_handle_paste_text(&text);
            }
            ClipboardContent::Empty => {
                self.set_status("Clipboard đang trống", true);
            }
        }
    }

    pub fn social_handle_paste_text(&mut self, text: &str) {
        if self.social.opened_post_id.is_none() {
            let paths = media::parse_pasted_paths(text);
            let existing_imgs: Vec<PathBuf> = paths
                .into_iter()
                .filter(|p| p.is_file() && media::is_image_path(p))
                .collect();
            if !existing_imgs.is_empty() {
                self.social_prepare_and_add_images(existing_imgs);
                self.chat_focus = ChatFocus::Composer;
                return;
            }
            self.chat_focus = ChatFocus::Composer;
            self.social.post_input.insert_str_multiline(text);
        } else {
            self.chat_focus = ChatFocus::Composer;
            self.social.comment_input.insert_str_multiline(text);
        }
    }

    pub fn handle_social_normal_key(&mut self, key: KeyEvent) {
        // Detail view (3-level comments) vs Feed view
        if let Some(post_id) = self.social.opened_post_id {
            match key.code {
                KeyCode::Esc | KeyCode::Backspace => {
                    self.social_close_post();
                }
                KeyCode::Char('j') | KeyCode::Down => {
                    self.social_select_next_comment();
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    self.social_select_prev_comment();
                }
                KeyCode::PageDown | KeyCode::Char(']') => {
                    self.social.detail_scroll = self
                        .social
                        .detail_scroll
                        .saturating_add(10)
                        .min(self.social.detail_max_scroll);
                }
                KeyCode::PageUp | KeyCode::Char('[') => {
                    self.social.detail_scroll = self.social.detail_scroll.saturating_sub(10);
                }
                KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.social.detail_scroll = self
                        .social
                        .detail_scroll
                        .saturating_add(10)
                        .min(self.social.detail_max_scroll);
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.social.detail_scroll = self.social.detail_scroll.saturating_sub(10);
                }
                KeyCode::Home | KeyCode::Char('g') => {
                    self.social.detail_scroll = 0;
                }
                KeyCode::End | KeyCode::Char('G') => {
                    self.social.detail_scroll = self.social.detail_max_scroll;
                }
                KeyCode::Char('a') | KeyCode::Char('+') => {
                    if let Some(cid) = self.social.selected_comment_id {
                        self.social_vote_comment(post_id, cid, 1);
                    } else {
                        self.social_vote_post(post_id, 1);
                    }
                }
                KeyCode::Char('z') | KeyCode::Char('-') => {
                    if let Some(cid) = self.social.selected_comment_id {
                        self.social_vote_comment(post_id, cid, -1);
                    } else {
                        self.social_vote_post(post_id, -1);
                    }
                }
                KeyCode::Char('R') | KeyCode::Enter => {
                    if let Some(cid) = self.social.selected_comment_id {
                        if let Some(c) = self
                            .social
                            .opened_comments()
                            .iter()
                            .find(|c| c.id == cid)
                            .cloned()
                        {
                            self.social_start_reply_to_comment(&c);
                        }
                    } else {
                        self.chat_focus = ChatFocus::Composer;
                    }
                }
                KeyCode::Char('i') | KeyCode::Char('c') | KeyCode::Tab => {
                    self.chat_focus = ChatFocus::Composer;
                }
                KeyCode::Char('D') => {
                    let my_id = self.session.as_ref().map(|s| s.user_id);
                    let post_author_id = self.social.opened_post().map(|p| p.author_id);
                    if let Some(cid) = self.social.selected_comment_id {
                        if let Some(c) = self.social.opened_comments().iter().find(|c| c.id == cid) {
                            if Some(c.author_id) == my_id || post_author_id == my_id {
                                self.overlay = Overlay::Confirm(ConfirmAction::DeleteSocialComment {
                                    post_id,
                                    comment_id: cid,
                                });
                            } else {
                                self.set_status("Bạn không có quyền xóa bình luận này", true);
                            }
                        }
                    } else if post_author_id == my_id {
                        self.overlay = Overlay::Confirm(ConfirmAction::DeleteSocialPost { post_id });
                    }
                }
                KeyCode::Char('r') => {
                    self.social_load_comments(post_id);
                    self.set_status("Đang tải lại bình luận...", false);
                }
                KeyCode::Char('v') => {
                    self.open_image_viewer_overlay();
                }
                _ => {}
            }
            return;
        }

        // Feed view normal mode
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                self.social_select_next_post();
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.social_select_prev_post();
            }
            KeyCode::PageDown | KeyCode::Char(']') => {
                self.social.feed_scroll = self
                    .social
                    .feed_scroll
                    .saturating_add(12)
                    .min(self.social.feed_max_scroll);
                self.maybe_trigger_social_infinite_scroll();
            }
            KeyCode::PageUp | KeyCode::Char('[') => {
                self.social.feed_scroll = self.social.feed_scroll.saturating_sub(12);
            }
            KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.social.feed_scroll = self
                    .social
                    .feed_scroll
                    .saturating_add(12)
                    .min(self.social.feed_max_scroll);
                self.maybe_trigger_social_infinite_scroll();
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.social.feed_scroll = self.social.feed_scroll.saturating_sub(12);
            }
            KeyCode::Home | KeyCode::Char('g') => {
                self.social.feed_scroll = 0;
                if let Some(first) = self.social.posts.first() {
                    self.social.selected_post_id = Some(first.id);
                }
            }
            KeyCode::End | KeyCode::Char('G') => {
                self.social.feed_scroll = self.social.feed_max_scroll;
                if let Some(last) = self.social.posts.last() {
                    self.social.selected_post_id = Some(last.id);
                }
                self.maybe_trigger_social_infinite_scroll();
            }
            KeyCode::Char('i') | KeyCode::Char('c') | KeyCode::Tab => {
                self.chat_focus = ChatFocus::Composer;
            }
            KeyCode::Char('p') => {
                self.chat_focus = ChatFocus::Composer;
                self.social_launch_image_picker();
            }
            _ if is_paste_shortcut(key) => {
                self.social_paste_from_clipboard();
            }
            KeyCode::Char('a') | KeyCode::Char('+') => {
                if let Some(pid) = self.social.selected_post_id {
                    self.social_vote_post(pid, 1);
                }
            }
            KeyCode::Char('z') | KeyCode::Char('-') => {
                if let Some(pid) = self.social.selected_post_id {
                    self.social_vote_post(pid, -1);
                }
            }
            KeyCode::Enter | KeyCode::Char('l') | KeyCode::Right => {
                if let Some(pid) = self.social.selected_post_id {
                    self.social_open_post(pid);
                } else {
                    self.chat_focus = ChatFocus::Composer;
                }
            }
            KeyCode::Char('t') => {
                let next = self.social.filter.next();
                self.set_social_filter(next);
            }
            KeyCode::Char('D') => {
                let my_id = self.session.as_ref().map(|s| s.user_id);
                if let Some(post) = self.social.selected_post() {
                    if Some(post.author_id) == my_id {
                        self.overlay = Overlay::Confirm(ConfirmAction::DeleteSocialPost {
                            post_id: post.id,
                        });
                    } else {
                        self.set_status("Bạn chỉ có thể xóa bài viết của chính mình", true);
                    }
                }
            }
            KeyCode::Char('r') => {
                self.social.feed_scroll = 0;
                self.load_social_posts(true);
                self.set_status("Đang làm mới bảng tin Social Net...", false);
            }
            KeyCode::Char('v') => {
                self.open_image_viewer_overlay();
            }
            _ => {}
        }
    }

    pub fn handle_social_composer_key(&mut self, key: KeyEvent) {
        let is_detail = self.social.opened_post_id.is_some();

        // Image attach shortcut in post composer
        if !is_detail
            && matches!(key.code, KeyCode::Char('p') | KeyCode::Char('P'))
            && key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER)
        {
            self.social_launch_image_picker();
            return;
        }

        if is_paste_shortcut(key) {
            self.social_paste_from_clipboard();
            return;
        }

        match key.code {
            KeyCode::Esc => {
                let input = if is_detail {
                    &mut self.social.comment_input
                } else {
                    &mut self.social.post_input
                };
                if input.has_selection() {
                    input.clear_selection();
                } else if is_detail && self.social.replying_comment.is_some() {
                    self.social.replying_comment = None;
                } else {
                    self.chat_focus = ChatFocus::Sidebar;
                }
            }
            KeyCode::Tab => {
                self.chat_focus = ChatFocus::Sidebar;
            }
            KeyCode::Up if key.modifiers.contains(KeyModifiers::SHIFT) => {
                if is_detail {
                    self.social.comment_input.select_up();
                } else {
                    self.social.post_input.select_up();
                }
            }
            KeyCode::Down if key.modifiers.contains(KeyModifiers::SHIFT) => {
                if is_detail {
                    self.social.comment_input.select_down();
                } else {
                    self.social.post_input.select_down();
                }
            }
            KeyCode::Up => {
                if is_detail {
                    self.social.comment_input.move_up();
                } else {
                    self.social.post_input.move_up();
                }
            }
            KeyCode::Down => {
                if is_detail {
                    self.social.comment_input.move_down();
                } else {
                    self.social.post_input.move_down();
                }
            }
            KeyCode::Enter
                if key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::SHIFT | KeyModifiers::ALT) =>
            {
                if is_detail {
                    self.social.comment_input.insert_newline();
                } else {
                    self.social.post_input.insert_newline();
                }
            }
            KeyCode::Char('j') | KeyCode::Char('J')
                if key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                if is_detail {
                    self.social.comment_input.insert_newline();
                } else {
                    self.social.post_input.insert_newline();
                }
            }
            KeyCode::Char('\n') => {
                if is_detail {
                    self.social.comment_input.insert_newline();
                } else {
                    self.social.post_input.insert_newline();
                }
            }
            KeyCode::Enter => {
                if is_detail {
                    self.social_submit_comment();
                } else {
                    self.social_submit_post();
                }
            }
            KeyCode::Backspace
                if !is_detail
                    && self.social.post_input.is_empty()
                    && !self.social.pending_images.is_empty() =>
            {
                self.social.pending_images.pop();
            }
            _ => {
                if is_detail {
                    apply_text_key(&mut self.social.comment_input, key);
                } else {
                    apply_text_key(&mut self.social.post_input, key);
                }
            }
        }
    }

    /// Handles mouse clicks & scrolls specific to Social Net. Returns true if consumed.
    pub fn handle_social_mouse(&mut self, mouse: MouseEvent, pos: (u16, u16)) -> bool {
        let hb = self.social.hitboxes.clone();
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if rect_contains(hb.btn_social_menu, pos) {
                    self.overlay = Overlay::SocialMenu(0);
                    return true;
                }
                // Sidebar actions & filters
                if rect_contains(hb.btn_new_post, pos) {
                    self.social.opened_post_id = None;
                    self.chat_focus = ChatFocus::Composer;
                    return true;
                }
                if rect_contains(hb.btn_refresh, pos) {
                    if let Some(pid) = self.social.opened_post_id {
                        self.social_load_comments(pid);
                    } else {
                        self.social.feed_scroll = 0;
                        self.load_social_posts(true);
                    }
                    return true;
                }
                if rect_contains(hb.filter_latest, pos) {
                    self.set_social_filter(SocialFeedFilter::Latest);
                    return true;
                }
                if rect_contains(hb.filter_top, pos) {
                    self.set_social_filter(SocialFeedFilter::Top);
                    return true;
                }
                if rect_contains(hb.filter_mine, pos) {
                    self.set_social_filter(SocialFeedFilter::Mine);
                    return true;
                }
                if let Some((_, pid)) = hb
                    .sidebar_post_rows
                    .iter()
                    .find(|(r, _)| rect_contains(*r, pos))
                    .copied()
                {
                    self.chat_focus = ChatFocus::Sidebar;
                    if self.social.opened_post_id.is_some() {
                        self.social_open_post(pid);
                    } else if self.social.selected_post_id == Some(pid) {
                        self.social_open_post(pid);
                    } else {
                        self.social_select_post(pid, true);
                    }
                    return true;
                }

                // Detail view interactions
                if let Some(open_pid) = self.social.opened_post_id {
                    if rect_contains(hb.btn_back_to_feed, pos) {
                        self.social_close_post();
                        return true;
                    }
                    if rect_contains(hb.btn_cancel_comment_reply, pos) {
                        self.social.replying_comment = None;
                        return true;
                    }
                    if rect_contains(hb.btn_send_comment, pos) {
                        self.social_submit_comment();
                        return true;
                    }
                    if rect_contains(hb.comment_composer_area, pos) {
                        self.chat_focus = ChatFocus::Composer;
                        return true;
                    }
                    if let Some((_, pid)) = hb
                        .post_upvote_hitboxes
                        .iter()
                        .find(|(r, _)| rect_contains(*r, pos))
                        .copied()
                    {
                        self.social_vote_post(pid, 1);
                        return true;
                    }
                    if let Some((_, pid)) = hb
                        .post_downvote_hitboxes
                        .iter()
                        .find(|(r, _)| rect_contains(*r, pos))
                        .copied()
                    {
                        self.social_vote_post(pid, -1);
                        return true;
                    }
                    if let Some((_, pid)) = hb
                        .post_delete_hitboxes
                        .iter()
                        .find(|(r, _)| rect_contains(*r, pos))
                        .copied()
                    {
                        self.overlay = Overlay::Confirm(ConfirmAction::DeleteSocialPost { post_id: pid });
                        return true;
                    }
                    if let Some((_, att_id)) = hb
                        .post_image_hitboxes
                        .iter()
                        .find(|(r, _)| rect_contains(*r, pos))
                        .copied()
                    {
                        self.open_image_viewer_at(Some(att_id));
                        return true;
                    }
                    if let Some((_, cid)) = hb
                        .comment_upvote_hitboxes
                        .iter()
                        .find(|(r, _)| rect_contains(*r, pos))
                        .copied()
                    {
                        self.social.selected_comment_id = Some(cid);
                        self.social_vote_comment(open_pid, cid, 1);
                        return true;
                    }
                    if let Some((_, cid)) = hb
                        .comment_downvote_hitboxes
                        .iter()
                        .find(|(r, _)| rect_contains(*r, pos))
                        .copied()
                    {
                        self.social.selected_comment_id = Some(cid);
                        self.social_vote_comment(open_pid, cid, -1);
                        return true;
                    }
                    if let Some((_, target)) = hb
                        .comment_reply_hitboxes
                        .iter()
                        .find(|(r, _)| rect_contains(*r, pos))
                        .cloned()
                    {
                        self.social.selected_comment_id = Some(target.comment_id);
                        self.social.replying_comment = Some(target);
                        self.chat_focus = ChatFocus::Composer;
                        return true;
                    }
                    if let Some((_, cid)) = hb
                        .comment_delete_hitboxes
                        .iter()
                        .find(|(r, _)| rect_contains(*r, pos))
                        .copied()
                    {
                        self.overlay = Overlay::Confirm(ConfirmAction::DeleteSocialComment {
                            post_id: open_pid,
                            comment_id: cid,
                        });
                        return true;
                    }
                    if let Some((_, cid)) = hb
                        .comment_row_hitboxes
                        .iter()
                        .find(|(r, _)| rect_contains(*r, pos))
                        .copied()
                    {
                        self.social.selected_comment_id = Some(cid);
                        self.chat_focus = ChatFocus::Sidebar;
                        return true;
                    }
                    return false;
                }

                // Feed view composer buttons
                if rect_contains(hb.btn_attach_image, pos) {
                    self.chat_focus = ChatFocus::Composer;
                    self.social_launch_image_picker();
                    return true;
                }
                if rect_contains(hb.btn_paste, pos) {
                    self.social_paste_from_clipboard();
                    return true;
                }
                if rect_contains(hb.btn_publish_post, pos) {
                    self.social_submit_post();
                    return true;
                }
                if rect_contains(hb.btn_clear_images, pos) {
                    self.social.pending_images.clear();
                    return true;
                }
                if let Some((_, idx)) = hb
                    .pending_img_remove_btns
                    .iter()
                    .find(|(r, _)| rect_contains(*r, pos))
                    .copied()
                {
                    self.social_remove_pending_image(idx);
                    return true;
                }
                if rect_contains(hb.composer_area, pos) {
                    self.chat_focus = ChatFocus::Composer;
                    return true;
                }

                // Feed view controls & post actions
                if rect_contains(hb.btn_jump_top, pos) {
                    self.social.feed_scroll = 0;
                    return true;
                }
                if let Some((_, pid)) = hb
                    .post_upvote_hitboxes
                    .iter()
                    .find(|(r, _)| rect_contains(*r, pos))
                    .copied()
                {
                    self.social.selected_post_id = Some(pid);
                    self.social_vote_post(pid, 1);
                    return true;
                }
                if let Some((_, pid)) = hb
                    .post_downvote_hitboxes
                    .iter()
                    .find(|(r, _)| rect_contains(*r, pos))
                    .copied()
                {
                    self.social.selected_post_id = Some(pid);
                    self.social_vote_post(pid, -1);
                    return true;
                }
                if let Some((_, pid)) = hb
                    .post_comment_hitboxes
                    .iter()
                    .find(|(r, _)| rect_contains(*r, pos))
                    .copied()
                {
                    self.social_open_post(pid);
                    return true;
                }
                if let Some((_, pid)) = hb
                    .post_delete_hitboxes
                    .iter()
                    .find(|(r, _)| rect_contains(*r, pos))
                    .copied()
                {
                    self.overlay = Overlay::Confirm(ConfirmAction::DeleteSocialPost { post_id: pid });
                    return true;
                }
                if let Some((_, att_id)) = hb
                    .post_image_hitboxes
                    .iter()
                    .find(|(r, _)| rect_contains(*r, pos))
                    .copied()
                {
                    self.open_image_viewer_at(Some(att_id));
                    return true;
                }
                if let Some((_, pid)) = hb
                    .post_card_hitboxes
                    .iter()
                    .find(|(r, _)| rect_contains(*r, pos))
                    .copied()
                {
                    self.social.selected_post_id = Some(pid);
                    self.chat_focus = ChatFocus::Sidebar;
                    return true;
                }
            }
            MouseEventKind::Down(MouseButton::Right) => {
                if rect_contains(hb.composer_area, pos)
                    || rect_contains(hb.comment_composer_area, pos)
                {
                    self.social_paste_from_clipboard();
                    return true;
                }
            }
            MouseEventKind::ScrollUp => {
                if self.social.opened_post_id.is_some()
                    && rect_contains(hb.detail_scroll_area, pos)
                {
                    self.social.detail_scroll = self.social.detail_scroll.saturating_sub(4);
                    return true;
                }
                if rect_contains(hb.feed_area, pos) {
                    self.social.feed_scroll = self.social.feed_scroll.saturating_sub(4);
                    return true;
                }
                if rect_contains(hb.sidebar_posts_area, pos) {
                    self.social.sidebar_scroll = self.social.sidebar_scroll.saturating_sub(1);
                    return true;
                }
            }
            MouseEventKind::ScrollDown => {
                if self.social.opened_post_id.is_some()
                    && rect_contains(hb.detail_scroll_area, pos)
                {
                    self.social.detail_scroll = self
                        .social
                        .detail_scroll
                        .saturating_add(4)
                        .min(self.social.detail_max_scroll);
                    return true;
                }
                if rect_contains(hb.feed_area, pos) {
                    self.social.feed_scroll = self
                        .social
                        .feed_scroll
                        .saturating_add(4)
                        .min(self.social.feed_max_scroll);
                    self.maybe_trigger_social_infinite_scroll();
                    return true;
                }
                if rect_contains(hb.sidebar_posts_area, pos) {
                    if self.social.sidebar_scroll + 1 < self.social.posts.len() {
                        self.social.sidebar_scroll += 1;
                    }
                    return true;
                }
            }
            _ => {}
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn mk_comment(id: i64, parent_id: Option<i64>, root_id: Option<i64>, depth: u8) -> SocialComment {
        SocialComment {
            id,
            post_id: 1,
            author_id: Uuid::nil(),
            author_username: format!("u{id}"),
            parent_id,
            root_id,
            depth,
            content: format!("comment {id}"),
            created_at: Utc::now(),
            updated_at: None,
            upvotes: 0,
            downvotes: 0,
            score: 0,
            my_vote: 0,
        }
    }

    #[test]
    fn flatten_comments_preserves_three_level_hierarchy() {
        let comments = vec![
            mk_comment(1, None, None, 1),
            mk_comment(2, None, None, 1),
            mk_comment(3, Some(1), Some(1), 2),
            mk_comment(4, Some(3), Some(1), 3),
            mk_comment(5, Some(1), Some(1), 2),
            mk_comment(6, Some(2), Some(2), 2),
        ];

        let flat = flatten_comments_tree(&comments);
        let ids: Vec<(i64, u8)> = flat.iter().map(|f| (f.comment.id, f.comment.depth)).collect();
        assert_eq!(
            ids,
            vec![(1, 1), (3, 2), (4, 3), (5, 2), (2, 1), (6, 2)]
        );
        // Comment 3 has a sibling (5), so its child (4) should know level 2 has a next sibling
        assert!(!flat[1].is_last_sibling);
        assert!(flat[2].is_last_sibling);
        assert_eq!(flat[2].ancestor_has_next, vec![true, true]);
        // Comment 5 is last child of 1
        assert!(flat[3].is_last_sibling);
        // Comment 2 is last root
        assert!(flat[4].is_last_sibling);
        assert_eq!(flat[5].ancestor_has_next, vec![false]);
    }
}
