(() => {
  const invoke = (cmd, args = {}) => window.__TAURI__.core.invoke(cmd, args);

  const state = {
    bootstrap: null,
    session: null,
    settings: { chat_ui_style: "modern", notifications_enabled: true },
    overview: { friends: [], incoming_requests: [], outgoing_requests: [], rooms: [], private_rooms: [] },
    activeTab: "friends",
    authMode: "login",
    activeChat: null, // { type: 'dm' | 'room', id: string|number, name: string, isPrivate?: bool, inviteCode?: string, isOwner?: bool, announcement?: string, peerLastReadId?: number }
    messages: [],
    hasOlder: true,
    loadingOlder: false,
    replyTo: null, // { id, sender, content }
    editTarget: null, // { id, content }
    pendingFiles: [], // [{ file, isImage }]
    thumbUrls: new Map(),
    pollTimer: null,
    typingTimer: null,
    isTypingSent: false,
    lastChatRev: null,
    lightboxAttId: null,
    sending: false,
  };

  const $ = (id) => document.getElementById(id);

  function showScreen(id) {
    document.querySelectorAll(".screen").forEach((el) => el.classList.remove("active"));
    $(id).classList.add("active");
  }

  function toast(msg, kind = "info") {
    const el = document.createElement("div");
    el.className = `toast ${kind}`;
    el.textContent = msg;
    $("toast-wrap").appendChild(el);
    setTimeout(() => el.remove(), 3200);
  }

  function esc(str) {
    return String(str ?? "")
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");
  }

  function fmtTime(iso) {
    if (!iso) return "";
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return "";
    const now = new Date();
    const sameDay = d.toDateString() === now.toDateString();
    const hh = String(d.getHours()).padStart(2, "0");
    const mm = String(d.getMinutes()).padStart(2, "0");
    if (sameDay) return `${hh}:${mm}`;
    return `${String(d.getDate()).padStart(2, "0")}/${String(d.getMonth() + 1).padStart(2, "0")} ${hh}:${mm}`;
  }

  function fmtBytes(n) {
    if (n >= 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(2)} MB`;
    if (n >= 1024) return `${(n / 1024).toFixed(1)} KB`;
    return `${n} B`;
  }

  function fileBadge(filename) {
    const ext = (filename.split(".").pop() || "").toLowerCase();
    if (ext === "pdf") return "PDF";
    if (["doc", "docx", "rtf"].includes(ext)) return "WORD";
    if (["xls", "xlsx", "csv"].includes(ext)) return "XLS";
    if (["ppt", "pptx"].includes(ext)) return "PPT";
    if (["zip", "rar", "7z", "tar", "gz"].includes(ext)) return "ZIP";
    if (["txt", "md", "json", "xml", "log"].includes(ext)) return "TXT";
    return "FILE";
  }

  function fileToBase64(file) {
    return new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => {
        const res = String(reader.result || "");
        const idx = res.indexOf(",");
        resolve(idx >= 0 ? res.slice(idx + 1) : res);
      };
      reader.onerror = () => reject(new Error("Không đọc được file"));
      reader.readAsDataURL(file);
    });
  }

  function triggerBlobDownload(filename, mimeType, dataB64) {
    const bin = atob(dataB64);
    const len = bin.length;
    const bytes = new Uint8Array(len);
    for (let i = 0; i < len; i++) bytes[i] = bin.charCodeAt(i);
    const blob = new Blob([bytes], { type: mimeType || "application/octet-stream" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = filename;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 5000);
  }

  function openModal(title, html) {
    $("modal-title").textContent = title;
    $("modal-body").innerHTML = html;
    $("modal-overlay").classList.remove("hidden");
  }

  function closeModal() {
    $("modal-overlay").classList.add("hidden");
  }

  // ==================== BOOTSTRAP ====================
  async function boot() {
    showScreen("screen-splash");
    try {
      const bootData = await invoke("get_bootstrap");
      state.bootstrap = bootData;
      state.settings = bootData.settings || state.settings;
      if (!bootData.configured) {
        openSetupScreen(false);
        return;
      }
      if (bootData.session) {
        state.session = bootData.session;
        enterHome();
      } else {
        showScreen("screen-auth");
      }
    } catch (err) {
      toast(`Lỗi khởi động: ${err}`, "error");
      openSetupScreen(false);
    }
  }

  function openSetupScreen(canCancel) {
    $("setup-url").value = state.bootstrap?.supabase_url || "";
    $("setup-key").value = "";
    $("setup-domain").value = state.bootstrap?.room_kdf_domain || "";
    $("btn-setup-cancel").classList.toggle("hidden", !canCancel);
    showScreen("screen-setup");
  }

  // ==================== HOME & POLLING ====================
  function enterHome() {
    showScreen("screen-home");
    renderHome();
    refreshOverview(true);
    startPolling();
  }

  function startPolling() {
    stopPolling();
    state.pollTimer = setInterval(async () => {
      if (!state.session) return;
      try {
        await refreshOverview(false);
        if (state.activeChat) {
          await pollActiveChat();
        }
      } catch (_) {}
    }, 2800);
  }

  function stopPolling() {
    if (state.pollTimer) {
      clearInterval(state.pollTimer);
      state.pollTimer = null;
    }
  }

  async function refreshOverview(forceRender = false) {
    try {
      const ov = await invoke("get_overview");
      state.overview = ov;
      updateBadges();
      syncActiveChatMeta();
      if (!state.activeChat || forceRender) {
        if ($("screen-home").classList.contains("active")) {
          renderHomeContent();
          renderHomeHeader();
        }
      }
    } catch (err) {
      if (forceRender) toast(`Không tải được dữ liệu: ${err}`, "error");
    }
  }

  function updateBadges() {
    const dmUnread = (state.overview.friends || []).reduce((s, f) => s + (f.unread_count || 0), 0)
      + (state.overview.incoming_requests || []).length;
    const srvUnread = (state.overview.rooms || []).reduce((s, r) => s + (r.unread_count || 0), 0);
    const privUnread = (state.overview.private_rooms || []).reduce((s, r) => s + (r.unread_count || 0), 0);

    const setBadge = (id, count) => {
      const el = $(id);
      el.textContent = count > 99 ? "99+" : String(count);
      el.classList.toggle("hidden", count <= 0);
    };
    setBadge("badge-friends", dmUnread);
    setBadge("badge-servers", srvUnread);
    setBadge("badge-private", privUnread);
  }

  function syncActiveChatMeta() {
    if (!state.activeChat) return;
    if (state.activeChat.type === "dm") {
      const f = state.overview.friends.find((x) => x.user_id === state.activeChat.id);
      if (f) {
        state.activeChat.peerLastReadId = f.peer_last_read_id || 0;
        $("chat-status").textContent = f.is_online ? "Đang hoạt động" : `Hoạt động ${fmtTime(f.last_seen_at)}`;
        $("chat-typing").textContent = f.is_typing ? `${f.username} đang gõ...` : "";
        $("chat-typing").classList.toggle("hidden", !f.is_typing);
      }
    } else {
      const allRooms = [...(state.overview.rooms || []), ...(state.overview.private_rooms || [])];
      const r = allRooms.find((x) => x.id === state.activeChat.id);
      if (r) {
        state.activeChat.isOwner = r.is_owner;
        state.activeChat.announcement = r.announcement || "";
        state.activeChat.inviteCode = r.invite_code || null;
        state.activeChat.peerLastReadId = r.peer_last_read_id || 0;
        $("chat-status").textContent = `${r.member_count}/${r.max_members} thành viên · ${r.online_count} online`;
        if (r.announcement && r.announcement.trim()) {
          $("chat-announcement-text").textContent = r.announcement;
          $("chat-announcement").classList.remove("hidden");
        } else {
          $("chat-announcement").classList.add("hidden");
        }
        const typers = (r.typing_users || []).filter((u) => u !== state.session?.username);
        if (typers.length > 0) {
          const text = typers.length <= 3
            ? `${typers.join(", ")} đang gõ...`
            : `${typers.slice(0, 2).join(", ")} và ${typers.length - 2} người khác đang gõ...`;
          $("chat-typing").textContent = text;
          $("chat-typing").classList.remove("hidden");
        } else {
          $("chat-typing").classList.add("hidden");
        }
      }
    }
  }

  function renderHome() {
    document.querySelectorAll(".nav-item").forEach((b) => {
      b.classList.toggle("active", b.dataset.tab === state.activeTab);
    });
    renderHomeHeader();
    renderHomeContent();
  }

  function renderHomeHeader() {
    const titles = {
      friends: "Bạn bè (DM)",
      servers: "Máy chủ cộng đồng",
      private: "Phòng Private",
      settings: "Cài đặt",
    };
    $("home-title").textContent = titles[state.activeTab] || "EChat";
    $("home-subtitle").textContent = state.session
      ? `@${state.session.username} · 🔒 E2EE`
      : "🔒 E2EE";

    const actions = $("home-actions");
    if (state.activeTab === "friends") {
      const reqCount = (state.overview.incoming_requests || []).length;
      actions.innerHTML = `
        <button class="icon-btn" id="act-requests" title="Lời mời kết bạn">
          👥
          ${reqCount > 0 ? `<span class="mini-badge">${reqCount}</span>` : ""}
        </button>
        <button class="icon-btn" id="act-search" title="Tìm bạn">🔍</button>
      `;
      $("act-requests").onclick = openFriendRequestsModal;
      $("act-search").onclick = openSearchUsersModal;
    } else if (state.activeTab === "private") {
      actions.innerHTML = `
        <button class="icon-btn" id="act-join-priv" title="Nhập mã phòng">🔑</button>
        <button class="icon-btn" id="act-create-priv" title="Tạo phòng Private">＋</button>
      `;
      $("act-join-priv").onclick = openJoinPrivateModal;
      $("act-create-priv").onclick = openCreatePrivateModal;
    } else {
      actions.innerHTML = "";
    }
  }

  function renderHomeContent() {
    const wrap = $("home-content");
    if (state.activeTab === "friends") {
      const friends = state.overview.friends || [];
      if (!friends.length) {
        wrap.innerHTML = `
          <div class="empty-state">
            <div class="empty-ico">💬</div>
            <div>Chưa có bạn bè nào</div>
            <button class="btn primary sm" id="empty-search-btn">🔍 Tìm & Kết bạn</button>
          </div>
        `;
        $("empty-search-btn").onclick = openSearchUsersModal;
        return;
      }
      wrap.innerHTML = `<div class="list-stack">${friends.map((f) => `
        <div class="conv-item" data-dm="${esc(f.user_id)}">
          <div class="avatar">
            ${esc((f.username || "?")[0].toUpperCase())}
            ${f.is_online ? `<span class="online-dot"></span>` : ""}
          </div>
          <div class="conv-main">
            <div class="conv-row">
              <span class="conv-name">${esc(f.username)}</span>
              <span class="conv-time">${esc(fmtTime(f.last_message_at))}</span>
            </div>
            <div class="conv-row">
              <span class="conv-preview ${f.is_typing ? "typing" : ""}">
                ${f.is_typing ? "đang gõ..." : esc(f.last_message || "Bắt đầu cuộc trò chuyện E2EE")}
              </span>
              ${f.unread_count > 0 ? `<span class="unread-pill">${f.unread_count}</span>` : ""}
            </div>
          </div>
        </div>
      `).join("")}</div>`;

      wrap.querySelectorAll("[data-dm]").forEach((el) => {
        el.onclick = () => {
          const f = friends.find((x) => x.user_id === el.dataset.dm);
          if (f) openDmChat(f);
        };
      });
    } else if (state.activeTab === "servers") {
      const rooms = state.overview.rooms || [];
      wrap.innerHTML = `<div class="list-stack">${rooms.map((r) => `
        <div class="conv-item" data-room="${r.id}">
          <div class="avatar server">#</div>
          <div class="conv-main">
            <div class="conv-row">
              <span class="conv-name">${esc(r.name)}</span>
              <span class="tag-pill ${r.is_joined ? "accent" : ""}">${r.is_joined ? "Đã tham gia" : `${r.member_count}/${r.max_members}`}</span>
            </div>
            <div class="conv-row">
              <span class="conv-preview">
                ${r.last_message ? `${r.last_sender ? esc(r.last_sender) + ": " : ""}${esc(r.last_message)}` : esc(r.description || `${r.online_count} đang online`)}
              </span>
              ${r.unread_count > 0 ? `<span class="unread-pill">${r.unread_count}</span>` : ""}
            </div>
          </div>
        </div>
      `).join("")}</div>`;

      wrap.querySelectorAll("[data-room]").forEach((el) => {
        el.onclick = () => {
          const r = rooms.find((x) => x.id === Number(el.dataset.room));
          if (r) openRoomChat(r);
        };
      });
    } else if (state.activeTab === "private") {
      const rooms = state.overview.private_rooms || [];
      if (!rooms.length) {
        wrap.innerHTML = `
          <div class="empty-state">
            <div class="empty-ico">🔐</div>
            <div>Chưa tham gia phòng Private nào</div>
            <div style="display:flex;gap:8px;margin-top:6px;">
              <button class="btn primary sm" id="empty-create-priv">＋ Tạo phòng</button>
              <button class="btn secondary sm" id="empty-join-priv">🔑 Nhập mã 6 ký tự</button>
            </div>
          </div>
        `;
        $("empty-create-priv").onclick = openCreatePrivateModal;
        $("empty-join-priv").onclick = openJoinPrivateModal;
        return;
      }
      wrap.innerHTML = `<div class="list-stack">${rooms.map((r) => `
        <div class="conv-item" data-proom="${r.id}">
          <div class="avatar private">🔐</div>
          <div class="conv-main">
            <div class="conv-row">
              <span class="conv-name">${esc(r.name)}</span>
              ${r.invite_code ? `<span class="tag-pill accent">${esc(r.invite_code)}</span>` : ""}
            </div>
            <div class="conv-row">
              <span class="conv-preview">
                ${r.last_message ? `${r.last_sender ? esc(r.last_sender) + ": " : ""}${esc(r.last_message)}` : `${r.member_count} thành viên · ${r.online_count} online`}
              </span>
              ${r.unread_count > 0 ? `<span class="unread-pill">${r.unread_count}</span>` : ""}
            </div>
          </div>
        </div>
      `).join("")}</div>`;

      wrap.querySelectorAll("[data-proom]").forEach((el) => {
        el.onclick = () => {
          const r = rooms.find((x) => x.id === Number(el.dataset.proom));
          if (r) openRoomChat(r);
        };
      });
    } else if (state.activeTab === "settings") {
      const isModern = state.settings.chat_ui_style !== "basic";
      wrap.innerHTML = `
        <div class="settings-group">
          <div class="settings-row">
            <div>
              <div class="settings-row-title">@${esc(state.session?.username || "")}</div>
              <div class="settings-row-sub">🔒 E2EE X25519 + AES-256-GCM đang bật</div>
            </div>
            <span class="tag-pill accent">v0.11.0</span>
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-row" id="set-ui-style" style="cursor:pointer;">
            <div>
              <div class="settings-row-title">Giao diện khung chat</div>
              <div class="settings-row-sub">${isModern ? "Hiện đại (2 bên)" : "Cơ bản (1 bên)"}</div>
            </div>
            <button class="btn secondary sm">Đổi</button>
          </div>
          <div class="settings-row" id="set-my-files" style="cursor:pointer;">
            <div>
              <div class="settings-row-title">Quản lý file & dung lượng</div>
              <div class="settings-row-sub">Xem và dọn file đã tải lên (100 MB)</div>
            </div>
            <span>›</span>
          </div>
          <div class="settings-row" id="set-server" style="cursor:pointer;">
            <div>
              <div class="settings-row-title">Cấu hình máy chủ Supabase</div>
              <div class="settings-row-sub">${esc(state.bootstrap?.supabase_url || "Mặc định nhúng sẵn")}</div>
            </div>
            <span>›</span>
          </div>
        </div>

        <button class="btn danger full" id="btn-logout">Đăng xuất</button>
      `;

      $("set-ui-style").onclick = async () => {
        const nextStyle = isModern ? "basic" : "modern";
        try {
          state.settings = await invoke("save_settings", {
            chatUiStyle: nextStyle,
            notificationsEnabled: state.settings.notifications_enabled,
          });
          renderHomeContent();
          toast(`Đã chuyển sang giao diện ${nextStyle === "modern" ? "Hiện đại (2 bên)" : "Cơ bản (1 bên)"}`, "ok");
        } catch (err) {
          toast(String(err), "error");
        }
      };
      $("set-my-files").onclick = openMyFilesModal;
      $("set-server").onclick = () => openSetupScreen(true);
      $("btn-logout").onclick = async () => {
        try {
          await invoke("logout");
        } catch (_) {}
        state.session = null;
        state.activeChat = null;
        stopPolling();
        showScreen("screen-auth");
      };
    }
  }

  // ==================== CHAT OPEN & MESSAGES ====================
  async function openDmChat(friend) {
    state.activeChat = {
      type: "dm",
      id: friend.user_id,
      name: friend.username,
      peerLastReadId: friend.peer_last_read_id || 0,
    };
    state.messages = [];
    state.hasOlder = true;
    state.lastChatRev = friend.chat_rev || 0;
    clearComposerExtras();

    $("chat-title").textContent = friend.username;
    $("chat-e2ee-pill").textContent = "🔒 E2EE";
    $("btn-chat-code").classList.add("hidden");
    $("chat-announcement").classList.add("hidden");
    syncActiveChatMeta();
    showScreen("screen-chat");
    await loadChatMessages(true);
  }

  async function openRoomChat(room) {
    if (!room.is_joined) {
      try {
        await invoke("join_room", { roomId: room.id });
        toast(`Đã tham gia ${room.name}`, "ok");
        await refreshOverview(false);
      } catch (err) {
        toast(`Không thể vào phòng: ${err}`, "error");
        return;
      }
    }
    state.activeChat = {
      type: "room",
      id: room.id,
      name: room.name,
      isPrivate: !!room.is_private,
      inviteCode: room.invite_code || null,
      isOwner: !!room.is_owner,
      announcement: room.announcement || "",
      peerLastReadId: room.peer_last_read_id || 0,
    };
    state.messages = [];
    state.hasOlder = true;
    state.lastChatRev = room.chat_rev || 0;
    clearComposerExtras();

    $("chat-title").textContent = room.name;
    $("chat-e2ee-pill").textContent = room.is_private ? "🔐 Private" : "🔐 AES-256";
    $("btn-chat-code").classList.toggle("hidden", !room.invite_code);
    syncActiveChatMeta();
    showScreen("screen-chat");
    await loadChatMessages(true);
  }

  async function loadChatMessages(initial = false) {
    if (!state.activeChat) return;
    try {
      const list = state.activeChat.type === "dm"
        ? await invoke("get_dm_messages", { friendId: state.activeChat.id, afterId: 0, beforeId: null, limit: 60 })
        : await invoke("get_room_messages", { roomId: state.activeChat.id, afterId: 0, beforeId: null, limit: 60 });

      state.messages = list;
      state.hasOlder = list.length >= 60;
      renderMessages(initial);
    } catch (err) {
      toast(`Lỗi tải tin nhắn: ${err}`, "error");
    }
  }

  async function pollActiveChat() {
    if (!state.activeChat) return;
    let currentRev = null;
    if (state.activeChat.type === "dm") {
      const f = state.overview.friends.find((x) => x.user_id === state.activeChat.id);
      currentRev = f?.chat_rev ?? null;
    } else {
      const all = [...(state.overview.rooms || []), ...(state.overview.private_rooms || [])];
      const r = all.find((x) => x.id === state.activeChat.id);
      currentRev = r?.chat_rev ?? null;
    }

    const box = $("chat-messages");
    const nearBottom = box.scrollHeight - box.scrollTop - box.clientHeight < 90;

    if (currentRev !== null && currentRev !== state.lastChatRev) {
      state.lastChatRev = currentRev;
      // Refresh latest window to catch new, edited, recalled, or read updates cleanly
      const list = state.activeChat.type === "dm"
        ? await invoke("get_dm_messages", { friendId: state.activeChat.id, afterId: 0, beforeId: null, limit: 60 })
        : await invoke("get_room_messages", { roomId: state.activeChat.id, afterId: 0, beforeId: null, limit: 60 });

      const oldestNew = list[0]?.id ?? Infinity;
      const preservedOlder = state.messages.filter((m) => m.id < oldestNew);
      state.messages = [...preservedOlder, ...list];
      renderMessages(nearBottom);
    } else if (state.messages.length > 0) {
      // Check incremental newer messages just in case
      const lastId = state.messages[state.messages.length - 1].id;
      const newer = state.activeChat.type === "dm"
        ? await invoke("get_dm_messages", { friendId: state.activeChat.id, afterId: lastId, beforeId: null, limit: 30 })
        : await invoke("get_room_messages", { roomId: state.activeChat.id, afterId: lastId, beforeId: null, limit: 30 });
      if (newer.length > 0) {
        const existingIds = new Set(state.messages.map((m) => m.id));
        const unique = newer.filter((m) => !existingIds.has(m.id));
        if (unique.length > 0) {
          state.messages = [...state.messages, ...unique];
          renderMessages(nearBottom);
        }
      }
    }
  }

  async function loadOlderMessages() {
    if (!state.activeChat || state.loadingOlder || !state.hasOlder || !state.messages.length) return;
    state.loadingOlder = true;
    const oldestId = state.messages[0].id;
    const box = $("chat-messages");
    const prevHeight = box.scrollHeight;
    try {
      const older = state.activeChat.type === "dm"
        ? await invoke("get_dm_messages", { friendId: state.activeChat.id, afterId: 0, beforeId: oldestId, limit: 60 })
        : await invoke("get_room_messages", { roomId: state.activeChat.id, afterId: 0, beforeId: oldestId, limit: 60 });
      if (older.length < 60) state.hasOlder = false;
      const existing = new Set(state.messages.map((m) => m.id));
      const uniqueOlder = older.filter((m) => !existing.has(m.id));
      state.messages = [...uniqueOlder, ...state.messages];
      renderMessages(false);
      box.scrollTop = box.scrollHeight - prevHeight;
    } catch (err) {
      toast(`Lỗi tải tin cũ: ${err}`, "error");
    } finally {
      state.loadingOlder = false;
    }
  }

  function renderMessages(scrollToBottom = false) {
    const box = $("chat-messages");
    box.classList.toggle("style-basic", state.settings.chat_ui_style === "basic");
    const myId = state.session?.user_id;
    const isRoom = state.activeChat?.type === "room";
    const peerLastRead = state.activeChat?.peerLastReadId || 0;

    let html = "";
    if (state.hasOlder && state.messages.length >= 60) {
      html += `<div class="load-more-wrap"><button class="btn secondary sm" id="btn-load-older">↑ Tải thêm tin nhắn cũ</button></div>`;
    }
    if (!state.messages.length) {
      html += `<div class="empty-state"><div class="empty-ico">🔒</div><div>Chưa có tin nhắn nào.<br/>Mọi nội dung đều được mã hóa đầu cuối.</div></div>`;
    }

    let prevSender = null;
    for (const m of state.messages) {
      const isMe = m.sender_id === myId;
      const showSender = isRoom && !isMe && prevSender !== m.sender_id;
      prevSender = m.sender_id;

      let replyHtml = "";
      if (m.reply_to_id) {
        const rName = m.reply_to_sender_username || (m.reply_to_sender_id === myId ? "Bạn" : "Tin nhắn");
        const rBody = m.reply_to_recalled
          ? "Tin nhắn đã thu hồi"
          : (m.reply_to_content || (m.reply_to_has_attachments ? "[Đính kèm]" : ""));
        replyHtml = `
          <div class="msg-reply-box">
            <div class="msg-reply-sender">${esc(rName)}</div>
            <div class="msg-reply-content">${esc(rBody)}</div>
          </div>
        `;
      }

      let attHtml = "";
      if (!m.is_recalled && m.attachments && m.attachments.length > 0) {
        attHtml = `<div class="msg-attachments">${m.attachments.map((att) => {
          const isImg = att.kind !== "file";
          if (isImg) {
            const cached = state.thumbUrls.get(att.id);
            return `
              <div class="att-img-wrap" data-img-id="${esc(att.id)}" data-img-name="${esc(att.filename)}">
                ${cached ? `<img src="${cached}" alt="${esc(att.filename)}" />` : `<span class="muted" style="font-size:12px;">Đang tải ảnh...</span>`}
              </div>
            `;
          }
          return `
            <div class="att-file-card" data-file-id="${esc(att.id)}" data-file-name="${esc(att.filename)}">
              <span class="att-file-badge">${fileBadge(att.filename)}</span>
              <div class="att-file-info">
                <div class="att-file-name">${esc(att.filename)}</div>
                <div class="att-file-size">${fmtBytes(att.original_size || 0)} · Chạm để tải</div>
              </div>
            </div>
          `;
        }).join("")}</div>`;
      }

      const bodyHtml = m.is_recalled
        ? `<div class="msg-recalled">Tin nhắn đã được thu hồi</div>`
        : `${attHtml}${m.content ? `<div>${esc(m.content)}</div>` : ""}`;

      const readTick = isMe
        ? (m.read_at || m.id <= peerLastRead
            ? `<span class="msg-read">✓✓</span>`
            : `<span>✓</span>`)
        : "";
      const editedTag = m.edited_at && !m.is_recalled ? `<span>đã sửa</span>` : "";

      html += `
        <div class="msg-row ${isMe ? "me" : ""}" data-msg-id="${m.id}">
          ${showSender ? `<div class="msg-sender">${esc(m.sender_username || "")}</div>` : ""}
          <div class="msg-bubble">
            ${replyHtml}
            ${bodyHtml}
            <div class="msg-meta">
              ${editedTag}
              <span>${fmtTime(m.created_at)}</span>
              ${readTick}
            </div>
          </div>
        </div>
      `;
    }

    box.innerHTML = html;

    const btnOlder = $("btn-load-older");
    if (btnOlder) btnOlder.onclick = loadOlderMessages;

    // Bind bubble actions (tap bubble -> open action sheet)
    box.querySelectorAll(".msg-row").forEach((row) => {
      const mid = Number(row.dataset.msgId);
      const msg = state.messages.find((x) => x.id === mid);
      const bubble = row.querySelector(".msg-bubble");
      if (bubble && msg) {
        bubble.onclick = (e) => {
          if (e.target.closest(".att-img-wrap") || e.target.closest(".att-file-card")) return;
          openMessageActionsModal(msg);
        };
      }
    });

    // Bind image previews & lazy-fetch thumbs
    box.querySelectorAll(".att-img-wrap").forEach((el) => {
      const id = el.dataset.imgId;
      const name = el.dataset.imgName || "image.jpg";
      el.onclick = () => openLightbox(id, name);
      if (!state.thumbUrls.has(id)) {
        invoke("get_attachment_thumb", { attachmentId: id })
          .then((dataUrl) => {
            state.thumbUrls.set(id, dataUrl);
            const target = box.querySelector(`.att-img-wrap[data-img-id="${id}"]`);
            if (target) target.innerHTML = `<img src="${dataUrl}" alt="${esc(name)}" />`;
          })
          .catch(() => {});
      }
    });

    // Bind document downloads
    box.querySelectorAll(".att-file-card").forEach((el) => {
      const id = el.dataset.fileId;
      el.onclick = () => downloadAttachment(id);
    });

    if (scrollToBottom) {
      requestAnimationFrame(() => {
        box.scrollTop = box.scrollHeight;
      });
    }
  }

  // ==================== COMPOSER & SEND ====================
  function clearComposerExtras() {
    state.replyTo = null;
    state.editTarget = null;
    state.pendingFiles = [];
    renderReplyBar();
    renderPendingFiles();
  }

  function renderReplyBar() {
    const bar = $("chat-reply-bar");
    if (state.editTarget) {
      $("reply-banner-title").textContent = "Đang chỉnh sửa tin nhắn";
      $("reply-banner-text").textContent = state.editTarget.content;
      bar.classList.remove("hidden");
    } else if (state.replyTo) {
      $("reply-banner-title").textContent = `Trả lời ${state.replyTo.sender}`;
      $("reply-banner-text").textContent = state.replyTo.content || "[Đính kèm]";
      bar.classList.remove("hidden");
    } else {
      bar.classList.add("hidden");
    }
  }

  function renderPendingFiles() {
    const bar = $("pending-attachments");
    if (!state.pendingFiles.length) {
      bar.classList.add("hidden");
      bar.innerHTML = "";
      return;
    }
    bar.classList.remove("hidden");
    bar.innerHTML = state.pendingFiles.map((item, idx) => `
      <div class="pending-chip">
        <span>${item.isImage ? "🖼" : "📎"} ${esc(item.file.name)} (${fmtBytes(item.file.size)})</span>
        <button data-rm-pending="${idx}">✕</button>
      </div>
    `).join("");
    bar.querySelectorAll("[data-rm-pending]").forEach((b) => {
      b.onclick = () => {
        state.pendingFiles.splice(Number(b.dataset.rmPending), 1);
        renderPendingFiles();
      };
    });
  }

  async function handleSend() {
    if (!state.activeChat || state.sending) return;
    const input = $("chat-input");
    const text = input.value.trim();

    if (state.editTarget) {
      if (!text) return;
      state.sending = true;
      $("btn-send").disabled = true;
      try {
        await invoke("edit_message", {
          isRoom: state.activeChat.type === "room",
          friendId: state.activeChat.type === "dm" ? state.activeChat.id : null,
          roomId: state.activeChat.type === "room" ? state.activeChat.id : null,
          messageId: state.editTarget.id,
          content: text,
        });
        input.value = "";
        autoResizeInput();
        state.editTarget = null;
        renderReplyBar();
        await loadChatMessages(false);
        toast("Đã cập nhật tin nhắn", "ok");
      } catch (err) {
        toast(`Lỗi sửa tin: ${err}`, "error");
      } finally {
        state.sending = false;
        $("btn-send").disabled = false;
      }
      return;
    }

    if (!text && !state.pendingFiles.length) return;
    state.sending = true;
    $("btn-send").disabled = true;
    try {
      const attachmentIds = [];
      for (const item of state.pendingFiles) {
        toast(`Đang tải lên ${item.file.name}...`);
        const b64 = await fileToBase64(item.file);
        const id = item.isImage
          ? await invoke("upload_image_b64", { filename: item.file.name, mimeType: item.file.type || null, dataB64: b64 })
          : await invoke("upload_file_b64", { filename: item.file.name, mimeType: item.file.type || null, dataB64: b64 });
        attachmentIds.push(id);
      }

      const replyId = state.replyTo?.id ?? null;
      const sent = state.activeChat.type === "dm"
        ? await invoke("send_dm_message", {
            friendId: state.activeChat.id,
            content: text,
            attachmentIds: attachmentIds.length ? attachmentIds : null,
            replyToId: replyId,
          })
        : await invoke("send_room_message", {
            roomId: state.activeChat.id,
            content: text,
            attachmentIds: attachmentIds.length ? attachmentIds : null,
            replyToId: replyId,
          });

      input.value = "";
      autoResizeInput();
      clearComposerExtras();
      sendTypingSignal(false);

      if (!state.messages.some((m) => m.id === sent.id)) {
        state.messages.push(sent);
      }
      renderMessages(true);
    } catch (err) {
      toast(`Gửi thất bại: ${err}`, "error");
    } finally {
      state.sending = false;
      $("btn-send").disabled = false;
    }
  }

  function sendTypingSignal(isTyping) {
    if (!state.activeChat || state.isTypingSent === isTyping) return;
    state.isTypingSent = isTyping;
    invoke("set_typing", {
      dmPeerId: state.activeChat.type === "dm" ? state.activeChat.id : null,
      roomId: state.activeChat.type === "room" ? state.activeChat.id : null,
      isTyping,
    }).catch(() => {});
  }

  function autoResizeInput() {
    const el = $("chat-input");
    el.style.height = "auto";
    el.style.height = Math.min(el.scrollHeight, 120) + "px";
  }

  // ==================== MODALS & ACTIONS ====================
  function openMessageActionsModal(msg) {
    const isMe = msg.sender_id === state.session?.user_id;
    const isRoom = state.activeChat?.type === "room";
    const senderName = isMe ? "Bạn" : (msg.sender_username || state.activeChat?.name || "");

    openModal("Tùy chọn tin nhắn", `
      <div class="action-list">
        ${!msg.is_recalled ? `<button class="btn secondary full" id="ma-reply">↩ Trả lời tin nhắn</button>` : ""}
        ${!msg.is_recalled && msg.content ? `<button class="btn secondary full" id="ma-copy">📋 Sao chép nội dung</button>` : ""}
        ${isMe && !msg.is_recalled ? `<button class="btn secondary full" id="ma-edit">✏ Chỉnh sửa</button>` : ""}
        ${isMe && !msg.is_recalled ? `<button class="btn danger full" id="ma-recall">↺ Thu hồi với mọi người</button>` : ""}
        <button class="btn danger full" id="ma-del-me">🗑 Xóa ở phía tôi</button>
      </div>
    `);

    if ($("ma-reply")) {
      $("ma-reply").onclick = () => {
        state.editTarget = null;
        state.replyTo = { id: msg.id, sender: senderName, content: msg.content };
        renderReplyBar();
        closeModal();
        $("chat-input").focus();
      };
    }
    if ($("ma-copy")) {
      $("ma-copy").onclick = async () => {
        try {
          await navigator.clipboard.writeText(msg.content);
          toast("Đã sao chép", "ok");
        } catch (_) {
          toast("Không sao chép được", "error");
        }
        closeModal();
      };
    }
    if ($("ma-edit")) {
      $("ma-edit").onclick = () => {
        state.replyTo = null;
        state.editTarget = { id: msg.id, content: msg.content };
        renderReplyBar();
        $("chat-input").value = msg.content;
        autoResizeInput();
        closeModal();
        $("chat-input").focus();
      };
    }
    if ($("ma-recall")) {
      $("ma-recall").onclick = async () => {
        closeModal();
        try {
          await invoke("recall_message", { isRoom, messageId: msg.id });
          await loadChatMessages(false);
          toast("Đã thu hồi tin nhắn", "ok");
        } catch (err) {
          toast(String(err), "error");
        }
      };
    }
    $("ma-del-me").onclick = async () => {
      closeModal();
      try {
        await invoke("delete_message", { isRoom, messageId: msg.id, forEveryone: false });
        state.messages = state.messages.filter((m) => m.id !== msg.id);
        renderMessages(false);
        toast("Đã xóa tin nhắn", "ok");
      } catch (err) {
        toast(String(err), "error");
      }
    };
  }

  function openChatMenuModal() {
    if (!state.activeChat) return;
    if (state.activeChat.type === "dm") {
      openModal(`Hội thoại: ${state.activeChat.name}`, `
        <div class="action-list">
          <button class="btn danger full" id="cm-unfriend">Hủy kết bạn</button>
        </div>
      `);
      $("cm-unfriend").onclick = async () => {
        const fid = state.activeChat.id;
        closeModal();
        try {
          await invoke("remove_friend", { friendId: fid });
          toast("Đã hủy kết bạn", "ok");
          closeChatScreen();
          refreshOverview(true);
        } catch (err) {
          toast(String(err), "error");
        }
      };
    } else {
      const c = state.activeChat;
      openModal(`Phòng: ${c.name}`, `
        <div class="action-list">
          ${c.inviteCode ? `<div class="card row-between"><span>Mã mời: <b>${esc(c.inviteCode)}</b></span><button class="btn sm primary" id="cm-copy-code">Copy</button></div>` : ""}
          <button class="btn secondary full" id="cm-members">👥 Xem thành viên ${c.isOwner ? "& Quản trị" : ""}</button>
          ${c.isOwner ? `<button class="btn secondary full" id="cm-ann">📌 Ghim / Sửa thông báo phòng</button>` : ""}
          <button class="btn danger full" id="cm-leave">🚪 Rời phòng chat</button>
        </div>
      `);
      if ($("cm-copy-code")) {
        $("cm-copy-code").onclick = async () => {
          try { await navigator.clipboard.writeText(c.inviteCode); toast(`Đã copy mã ${c.inviteCode}`, "ok"); } catch (_) {}
        };
      }
      $("cm-members").onclick = () => openRoomMembersModal(c.id, c.isOwner);
      if ($("cm-ann")) {
        $("cm-ann").onclick = () => openAnnouncementModal(c.id, c.announcement || "");
      }
      $("cm-leave").onclick = async () => {
        const rid = c.id;
        closeModal();
        try {
          await invoke("leave_room", { roomId: rid });
          toast("Đã rời phòng", "ok");
          closeChatScreen();
          refreshOverview(true);
        } catch (err) {
          toast(String(err), "error");
        }
      };
    }
  }

  async function openRoomMembersModal(roomId, isOwner) {
    openModal("Thành viên phòng", `<div class="muted">Đang tải danh sách...</div>`);
    try {
      const members = await invoke("get_room_members", { roomId });
      const bans = isOwner ? await invoke("get_room_bans", { roomId }).catch(() => []) : [];
      let html = `<div class="list-stack">${members.map((m) => `
        <div class="card row-between" style="padding:10px 12px;">
          <div>
            <div><b>${esc(m.username)}</b> ${m.is_owner ? "👑" : ""} ${m.is_muted ? "🔇" : ""}</div>
            <div class="muted">${m.is_online ? "🟢 Online" : "Offline"}</div>
          </div>
          <div style="display:flex;gap:6px;">
            ${!m.is_self && m.relation === "none" ? `<button class="btn sm primary" data-add-u="${esc(m.user_id)}">+ Bạn</button>` : ""}
            ${isOwner && !m.is_self && !m.is_owner ? `
              <button class="btn sm secondary" data-mute-u="${esc(m.user_id)}">${m.is_muted ? "Bỏ cấm" : "Mute"}</button>
              <button class="btn sm danger" data-kick-u="${esc(m.user_id)}">Kick</button>
              <button class="btn sm danger" data-ban-u="${esc(m.user_id)}">Ban</button>
            ` : ""}
          </div>
        </div>
      `).join("")}</div>`;

      if (isOwner && bans.length > 0) {
        html += `<h4 style="margin:8px 0 0;">Danh sách bị Ban</h4><div class="list-stack">${bans.map((b) => `
          <div class="card row-between" style="padding:10px 12px;">
            <span>🚫 ${esc(b.username)}</span>
            <button class="btn sm secondary" data-unban-u="${esc(b.user_id)}">Gỡ Ban</button>
          </div>
        `).join("")}</div>`;
      }

      $("modal-body").innerHTML = html;
      $("modal-body").querySelectorAll("[data-add-u]").forEach((b) => {
        b.onclick = async () => {
          try { await invoke("send_friend_request", { targetUserId: b.dataset.addU }); toast("Đã gửi lời mời kết bạn", "ok"); b.remove(); } catch (e) { toast(String(e), "error"); }
        };
      });
      $("modal-body").querySelectorAll("[data-mute-u]").forEach((b) => {
        b.onclick = async () => {
          try { await invoke("toggle_mute_room_member", { roomId, targetUserId: b.dataset.muteU }); openRoomMembersModal(roomId, isOwner); } catch (e) { toast(String(e), "error"); }
        };
      });
      $("modal-body").querySelectorAll("[data-kick-u]").forEach((b) => {
        b.onclick = async () => {
          try { await invoke("kick_room_member", { roomId, targetUserId: b.dataset.kickU }); toast("Đã kick thành viên", "ok"); openRoomMembersModal(roomId, isOwner); } catch (e) { toast(String(e), "error"); }
        };
      });
      $("modal-body").querySelectorAll("[data-ban-u]").forEach((b) => {
        b.onclick = async () => {
          try { await invoke("ban_room_member", { roomId, targetUserId: b.dataset.banU }); toast("Đã ban thành viên", "ok"); openRoomMembersModal(roomId, isOwner); } catch (e) { toast(String(e), "error"); }
        };
      });
      $("modal-body").querySelectorAll("[data-unban-u]").forEach((b) => {
        b.onclick = async () => {
          try { await invoke("unban_room_member", { roomId, targetUserId: b.dataset.unbanU }); toast("Đã gỡ ban", "ok"); openRoomMembersModal(roomId, isOwner); } catch (e) { toast(String(e), "error"); }
        };
      });
    } catch (err) {
      $("modal-body").innerHTML = `<div class="muted">${esc(err)}</div>`;
    }
  }

  function openAnnouncementModal(roomId, current) {
    openModal("Thông báo ghim đầu phòng", `
      <form id="form-ann" class="form-stack">
        <textarea id="ann-input" rows="3" placeholder="Nhập nội dung ghim (để trống để gỡ ghim)...">${esc(current)}</textarea>
        <button type="submit" class="btn primary full">Lưu thông báo</button>
      </form>
    `);
    $("form-ann").onsubmit = async (e) => {
      e.preventDefault();
      try {
        const text = await invoke("set_room_announcement", { roomId, announcement: $("ann-input").value });
        if (state.activeChat && state.activeChat.id === roomId) {
          state.activeChat.announcement = text;
          $("chat-announcement-text").textContent = text;
          $("chat-announcement").classList.toggle("hidden", !text.trim());
        }
        closeModal();
        toast("Đã cập nhật thông báo", "ok");
      } catch (err) {
        toast(String(err), "error");
      }
    };
  }

  function openSearchUsersModal() {
    openModal("Tìm kiếm & Kết bạn", `
      <form id="form-search-u" style="display:flex;gap:8px;">
        <input id="search-u-input" type="text" placeholder="Nhập username..." required />
        <button type="submit" class="btn primary sm">Tìm</button>
      </form>
      <div id="search-u-results" class="list-stack"></div>
    `);
    $("form-search-u").onsubmit = async (e) => {
      e.preventDefault();
      const q = $("search-u-input").value.trim();
      if (!q) return;
      $("search-u-results").innerHTML = `<div class="muted">Đang tìm...</div>`;
      try {
        const res = await invoke("search_users", { query: q });
        if (!res.length) {
          $("search-u-results").innerHTML = `<div class="muted">Không tìm thấy người dùng nào.</div>`;
          return;
        }
        $("search-u-results").innerHTML = res.map((u) => {
          let actionBtn = `<button class="btn sm primary" data-send-req="${esc(u.user_id)}">Kết bạn</button>`;
          if (u.relation === "friends") actionBtn = `<span class="tag-pill accent">Bạn bè</span>`;
          else if (u.relation === "outgoing") actionBtn = `<span class="tag-pill">Đã gửi</span>`;
          else if (u.relation === "incoming") actionBtn = `<button class="btn sm primary" data-acc-req="${esc(u.friendship_id)}">Chấp nhận</button>`;
          return `
            <div class="card row-between" style="padding:10px 12px;">
              <div><b>${esc(u.username)}</b><div class="muted">${u.is_online ? "🟢 Online" : "Offline"}</div></div>
              ${actionBtn}
            </div>
          `;
        }).join("");

        $("search-u-results").querySelectorAll("[data-send-req]").forEach((b) => {
          b.onclick = async () => {
            try {
              await invoke("send_friend_request", { targetUserId: b.dataset.sendReq });
              toast("Đã gửi lời mời kết bạn", "ok");
              b.outerHTML = `<span class="tag-pill">Đã gửi</span>`;
              refreshOverview(false);
            } catch (err) { toast(String(err), "error"); }
          };
        });
        $("search-u-results").querySelectorAll("[data-acc-req]").forEach((b) => {
          b.onclick = async () => {
            try {
              await invoke("respond_friend_request", { friendshipId: b.dataset.accReq, accept: true });
              toast("Đã trở thành bạn bè!", "ok");
              b.outerHTML = `<span class="tag-pill accent">Bạn bè</span>`;
              refreshOverview(true);
            } catch (err) { toast(String(err), "error"); }
          };
        });
      } catch (err) {
        $("search-u-results").innerHTML = `<div class="muted">${esc(err)}</div>`;
      }
    };
  }

  function openFriendRequestsModal() {
    const inc = state.overview.incoming_requests || [];
    const out = state.overview.outgoing_requests || [];
    openModal("Lời mời kết bạn", `
      <div><b>Lời mời đến (${inc.length})</b></div>
      <div class="list-stack">
        ${inc.length ? inc.map((r) => `
          <div class="card row-between" style="padding:10px 12px;">
            <div><b>${esc(r.username)}</b><div class="muted">${fmtTime(r.created_at)}</div></div>
            <div style="display:flex;gap:6px;">
              <button class="btn sm primary" data-fr-yes="${esc(r.friendship_id)}">Đồng ý</button>
              <button class="btn sm danger" data-fr-no="${esc(r.friendship_id)}">Từ chối</button>
            </div>
          </div>
        `).join("") : `<div class="muted">Không có lời mời đến.</div>`}
      </div>
      <div style="margin-top:8px;"><b>Đã gửi đi (${out.length})</b></div>
      <div class="list-stack">
        ${out.length ? out.map((r) => `
          <div class="card row-between" style="padding:10px 12px;">
            <span>${esc(r.username)}</span>
            <span class="tag-pill">Chờ duyệt</span>
          </div>
        `).join("") : `<div class="muted">Chưa gửi lời mời nào.</div>`}
      </div>
    `);

    const handleResp = async (id, accept) => {
      try {
        await invoke("respond_friend_request", { friendshipId: id, accept });
        toast(accept ? "Đã chấp nhận kết bạn" : "Đã từ chối lời mời", "ok");
        await refreshOverview(true);
        openFriendRequestsModal();
      } catch (err) { toast(String(err), "error"); }
    };
    $("modal-body").querySelectorAll("[data-fr-yes]").forEach((b) => (b.onclick = () => handleResp(b.dataset.frYes, true)));
    $("modal-body").querySelectorAll("[data-fr-no]").forEach((b) => (b.onclick = () => handleResp(b.dataset.frNo, false)));
  }

  function openCreatePrivateModal() {
    openModal("Tạo phòng Private mới", `
      <form id="form-create-priv" class="form-stack">
        <label class="field">
          <span>Tên phòng</span>
          <input id="cp-name" type="text" placeholder="vd: Nhóm dự án mật" required maxlength="48" />
        </label>
        <label class="field">
          <span>Mô tả (tùy chọn)</span>
          <input id="cp-desc" type="text" placeholder="Mô tả ngắn..." maxlength="120" />
        </label>
        <button type="submit" class="btn primary full">Tạo phòng & Sinh mã 6 ký tự</button>
      </form>
    `);
    $("form-create-priv").onsubmit = async (e) => {
      e.preventDefault();
      try {
        const res = await invoke("create_private_room", {
          name: $("cp-name").value.trim(),
          description: $("cp-desc").value.trim(),
        });
        closeModal();
        toast(`Đã tạo phòng! Mã mời: ${res.invite_code}`, "ok");
        await refreshOverview(true);
      } catch (err) {
        toast(String(err), "error");
      }
    };
  }

  function openJoinPrivateModal() {
    openModal("Tham gia phòng bằng mã mời", `
      <form id="form-join-priv" class="form-stack">
        <label class="field">
          <span>Mã phòng 6 ký tự</span>
          <input id="jp-code" type="text" placeholder="VD: A7K9P2" required maxlength="10" style="text-transform:uppercase;letter-spacing:2px;font-weight:700;" />
        </label>
        <button type="submit" class="btn primary full">Tham gia phòng</button>
      </form>
    `);
    $("form-join-priv").onsubmit = async (e) => {
      e.preventDefault();
      try {
        const res = await invoke("join_private_room", { inviteCode: $("jp-code").value.trim() });
        closeModal();
        toast(`Đã vào phòng ${res.name}`, "ok");
        await refreshOverview(true);
      } catch (err) {
        toast(String(err), "error");
      }
    };
  }

  async function openMyFilesModal() {
    openModal("File & Dung lượng (100 MB)", `<div class="muted">Đang tải...</div>`);
    try {
      const ov = await invoke("list_my_files");
      const pct = ov.quota_bytes > 0 ? Math.min(100, Math.round((ov.used_bytes / ov.quota_bytes) * 100)) : 0;
      $("modal-body").innerHTML = `
        <div class="card">
          <div class="row-between" style="margin-bottom:8px;">
            <span>Đã dùng: <b>${fmtBytes(ov.used_bytes)}</b> / ${fmtBytes(ov.quota_bytes)}</span>
            <span class="tag-pill">${pct}%</span>
          </div>
          <div class="quota-bar"><div class="quota-fill" style="width:${pct}%"></div></div>
        </div>
        <div class="list-stack">
          ${ov.files.length ? ov.files.map((f) => `
            <div class="card row-between" style="padding:10px 12px;">
              <div style="min-width:0;flex:1;">
                <div class="att-file-name">${esc(f.filename)}</div>
                <div class="muted">${fmtBytes(f.original_size)} · ${esc(f.context_label || fmtTime(f.created_at))}</div>
              </div>
              <button class="btn sm danger" data-del-file="${esc(f.id)}">Xóa</button>
            </div>
          `).join("") : `<div class="muted">Bạn chưa tải lên file nào.</div>`}
        </div>
      `;
      $("modal-body").querySelectorAll("[data-del-file]").forEach((b) => {
        b.onclick = async () => {
          try {
            await invoke("delete_my_file", { attachmentId: b.dataset.delFile });
            toast("Đã xóa file & giải phóng dung lượng", "ok");
            openMyFilesModal();
          } catch (err) { toast(String(err), "error"); }
        };
      });
    } catch (err) {
      $("modal-body").innerHTML = `<div class="muted">${esc(err)}</div>`;
    }
  }

  async function openLightbox(attId, filename) {
    state.lightboxAttId = attId;
    $("lightbox-name").textContent = filename;
    const cached = state.thumbUrls.get(attId);
    $("lightbox-img").src = cached || "";
    $("lightbox").classList.remove("hidden");
    if (!cached) {
      try {
        const url = await invoke("get_attachment_thumb", { attachmentId: attId });
        state.thumbUrls.set(attId, url);
        if (state.lightboxAttId === attId) $("lightbox-img").src = url;
      } catch (err) {
        toast(`Không tải được ảnh: ${err}`, "error");
      }
    }
  }

  async function downloadAttachment(attId) {
    toast("Đang tải file gốc...");
    try {
      const payload = await invoke("download_attachment", { attachmentId: attId });
      triggerBlobDownload(payload.filename, payload.mime_type, payload.data_b64);
      toast(`Đã tải xong ${payload.filename}`, "ok");
    } catch (err) {
      toast(`Lỗi tải file: ${err}`, "error");
    }
  }

  function closeChatScreen() {
    sendTypingSignal(false);
    state.activeChat = null;
    state.messages = [];
    clearComposerExtras();
    showScreen("screen-home");
    renderHome();
  }

  // ==================== EVENT WIRING ====================
  $("form-setup").onsubmit = async (e) => {
    e.preventDefault();
    const btn = $("btn-setup-save");
    btn.disabled = true;
    btn.textContent = "Đang kiểm tra kết nối...";
    try {
      await invoke("save_server_config", {
        supabaseUrl: $("setup-url").value.trim(),
        supabaseAnonKey: $("setup-key").value.trim(),
        roomKdfDomain: $("setup-domain").value.trim() || null,
      });
      toast("Kết nối Supabase thành công!", "ok");
      await boot();
    } catch (err) {
      toast(String(err), "error");
    } finally {
      btn.disabled = false;
      btn.textContent = "Kiểm tra & Lưu cấu hình";
    }
  };

  $("btn-setup-cancel").onclick = () => {
    if (state.session) showScreen("screen-home");
    else showScreen("screen-auth");
  };

  $("btn-open-setup").onclick = () => openSetupScreen(true);

  document.querySelectorAll("[data-auth-mode]").forEach((btn) => {
    btn.onclick = () => {
      state.authMode = btn.dataset.authMode;
      document.querySelectorAll("[data-auth-mode]").forEach((b) => b.classList.toggle("active", b === btn));
      $("btn-auth-submit").textContent = state.authMode === "login" ? "Đăng nhập" : "Tạo tài khoản & Sinh khóa E2EE";
    };
  });

  $("form-auth").onsubmit = async (e) => {
    e.preventDefault();
    const btn = $("btn-auth-submit");
    const username = $("auth-username").value.trim();
    const password = $("auth-password").value;
    btn.disabled = true;
    btn.textContent = state.authMode === "login" ? "Đang giải mã khóa E2EE..." : "Đang tạo khóa E2EE...";
    try {
      const cmd = state.authMode === "login" ? "login" : "register";
      state.session = await invoke(cmd, { username, password });
      $("auth-password").value = "";
      toast(`Xin chào @${state.session.username}!`, "ok");
      enterHome();
    } catch (err) {
      toast(String(err), "error");
    } finally {
      btn.disabled = false;
      btn.textContent = state.authMode === "login" ? "Đăng nhập" : "Tạo tài khoản & Sinh khóa E2EE";
    }
  };

  document.querySelectorAll(".nav-item").forEach((btn) => {
    btn.onclick = () => {
      state.activeTab = btn.dataset.tab;
      renderHome();
    };
  });

  $("btn-chat-back").onclick = closeChatScreen;
  $("btn-chat-menu").onclick = openChatMenuModal;
  $("btn-chat-code").onclick = async () => {
    const code = state.activeChat?.inviteCode;
    if (!code) return;
    try {
      await navigator.clipboard.writeText(code);
      toast(`Đã sao chép mã phòng: ${code}`, "ok");
    } catch (_) {
      toast(`Mã phòng: ${code}`, "ok");
    }
  };

  $("btn-cancel-reply").onclick = () => {
    state.replyTo = null;
    state.editTarget = null;
    renderReplyBar();
  };

  $("btn-pick-image").onclick = () => $("input-pick-image").click();
  $("btn-pick-file").onclick = () => $("input-pick-file").click();

  $("input-pick-image").onchange = (e) => {
    const files = Array.from(e.target.files || []).slice(0, 9);
    for (const file of files) state.pendingFiles.push({ file, isImage: true });
    e.target.value = "";
    renderPendingFiles();
  };

  $("input-pick-file").onchange = (e) => {
    const files = Array.from(e.target.files || []).slice(0, 5);
    for (const file of files) state.pendingFiles.push({ file, isImage: false });
    e.target.value = "";
    renderPendingFiles();
  };

  $("chat-input").oninput = () => {
    autoResizeInput();
    if ($("chat-input").value.trim()) {
      sendTypingSignal(true);
      clearTimeout(state.typingTimer);
      state.typingTimer = setTimeout(() => sendTypingSignal(false), 3500);
    } else {
      sendTypingSignal(false);
    }
  };

  $("btn-send").onclick = handleSend;
  $("btn-modal-close").onclick = closeModal;
  $("modal-overlay").onclick = (e) => {
    if (e.target === $("modal-overlay")) closeModal();
  };

  $("btn-lightbox-close").onclick = () => $("lightbox").classList.add("hidden");
  $("btn-lightbox-download").onclick = () => {
    if (state.lightboxAttId) downloadAttachment(state.lightboxAttId);
  };

  boot();
})();
