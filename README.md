<p align="center">
  <img src="assets/echat-icon.svg" alt="EChat Logo" width="110" height="110" />
</p>

<h1 align="center">EChat</h1>
<img width="1115" height="628" alt="image" src="https://github.com/user-attachments/assets/166b90a1-6d5d-48ee-997b-27ec6fe29401" />

<p align="center">
  <strong>Ứng dụng chat Terminal (TUI) hiện đại viết bằng Rust — Mã hóa đầu cuối (E2EE), hoạt động trên 1 database Supabase duy nhất.</strong>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-2021-black?style=flat-square&logo=rust" alt="Rust" />
  <img src="https://img.shields.io/badge/Backend-Supabase-3ECF8E?style=flat-square&logo=supabase&logoColor=white" alt="Supabase" />
  <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11-0078D6?style=flat-square" alt="Windows" />
  <img src="https://img.shields.io/badge/Security-E2EE%20X25519%20%2B%20AES--256--GCM-111111?style=flat-square" alt="E2EE" />
</p>

---

**EChat** là ứng dụng nhắn tin chạy trực tiếp trong Terminal (lấy cảm hứng từ [tuigram](https://github.com/preiter93/tuigram), xây dựng bằng `Ratatui` + `Crossterm` + `Tokio`), đóng gói thành **1 file `.exe` độc lập (~4 MB)** không phụ thuộc DLL ngoài và dùng **1 dự án Supabase duy nhất** (Cloud hoặc Self-hosted) làm toàn bộ backend.

## Tính năng nổi bật

### Bảo mật & Mã hóa đầu cuối (E2EE)
- **Zero-Knowledge E2EE cho chat 1-1 (DM)**: Trao đổi khóa **X25519 ECDH** + mã hóa nội dung **AES-256-GCM**. Khóa riêng của người dùng được bọc bằng **PBKDF2-HMAC-SHA256 (200.000 vòng)** từ mật khẩu; server không bao giờ thấy khóa gốc hay nội dung tin nhắn rõ.
- **Mã hóa phòng chat**: Toàn bộ tin nhắn trong Máy chủ cộng đồng và Phòng Private được mã hóa **AES-256-GCM** theo khóa riêng của từng phòng.
- **Xác thực an toàn**: Đăng ký / đăng nhập tối giản bằng `username` + `password` (băm `bcrypt` trên Postgres), chống brute-force & giới hạn tần suất (rate limiting). Phiên đăng nhập và khóa cục bộ được mã hóa bằng **Windows DPAPI** lưu tại `%APPDATA%\echat\session.toml`.
- **Không lộ `service_role`**: Ứng dụng chỉ dùng `anon/publishable key`; toàn bộ bảng dữ liệu đều bật RLS + `REVOKE ALL`, mọi thao tác đi qua RPC `SECURITY DEFINER`.

### Chat hiện đại & Trải nghiệm mượt mà
- **2 chế độ giao diện**: Chuyển đổi nhanh (`u` hoặc click `[🎨2bên]`) giữa **Hiện đại (2 bên)** (bong bóng đối phương bên trái, của bạn bên phải) và **Cơ bản (1 bên)**.
- **Đầy đủ tương tác chat**:
  - Gộp tin nhắn liên tiếp của cùng một người gửi.
  - **Đã gửi (`✓`) / Đã xem (`✓✓`)** cập nhật trực tiếp theo thời gian thực.
  - **Đang gõ... (Typing Indicator)**: Hiển thị tên người đang gõ trong DM và tối đa 3 người (`... và X người đang gõ...`) trong phòng chat.
  - **Reply / Quote tin nhắn** (double-click tin nhắn hoặc nhấn `R` + `Alt+↑/↓`), nội dung quote cũng được mã hóa E2EE.
  - **Cuộn vô hạn (Infinite Scroll)**: Tự động tải ngược lịch sử theo từng trang (60 tin/lần) mượt mà với bộ đệm layout `O(1)`.
- **Soạn thảo nhiều dòng & Copy tự nhiên**:
  - Hỗ trợ xuống dòng trong ô nhập (`Ctrl+Enter`, `Shift+Enter`, `Ctrl+J`), ô nhập tự giãn chiều cao (1–6 dòng) và điều hướng mũi tên `↑/↓`.
  - Bôi đen trong ô nhập (`Ctrl+A`, `Shift+←/→/↑/↓`, `Ctrl+C/X`) và **kéo chuột bôi đen trực tiếp trên khung chat để copy**, hoặc chuột phải để copy toàn bộ tin nhắn.
  - Tối ưu hiển thị **Tiếng Việt UTF-8 & Emoji** trên Windows 10/11 (tự thiết lập code page `65001` + VT100 + nâng cấp font console).

### Hệ thống Phòng chat & Bạn bè
- **Tìm kiếm & Kết bạn 1-1**: Tìm user (`/`), quản lý lời mời kết bạn đến/đi (`f`), trạng thái Online / Last seen.
- **10 Máy chủ cộng đồng (`Máy chủ 1` → `Máy chủ 10`)**: Mỗi máy chủ giới hạn tối đa **500 thành viên** (xử lý nguyên tử `SELECT ... FOR UPDATE`).
- **Phòng Private theo mã mời 6 ký tự**: Tự tạo phòng riêng (`n`) sinh mã 6 ký tự duy nhất không trùng, chia sẻ để bạn bè tham gia (`J`). Chủ phòng có đầy đủ quyền **Ghim thông báo trên đầu phòng (`a`)**, **Mute (cấm chat)**, **Kick (xóa)**, và **Ban / Unban (`m`)**.

### Social Net (Menu số 4 — Mạng xã hội Terminal)
- **Bảng tin cuộn vô hạn (Infinite Scroll)**: Lọc theo **Mới nhất** (`new`), **Nổi bật** (`top`) hoặc **Bài của tôi**, tự động nạp trang tiếp theo khi cuộn xuống gần cuối.
- **Khung đăng bài trực tiếp kèm ảnh**: Soạn thảo nhiều dòng ngay trên bảng tin, đính kèm tối đa **9 ảnh/bài** từ máy (`p`/`Ctrl+P`) hoặc dán thẳng từ Clipboard (`Ctrl+V`), hiển thị thumbnail HD ngay trong bài viết và click để mở trình xem HD & tải ảnh gốc.
- **Bình luận 3 cấp & Bình chọn (UpVote / DownVote)**: Hỗ trợ bình luận phân cấp cây 3 tầng (`Cấp 1 → Cấp 2 → Cấp 3`) và phản ứng **UpVote (`▲`) / DownVote (`▼`)** cho cả bài viết lẫn bình luận.

### Gửi Ảnh, Tài liệu & Dán trực tiếp từ Clipboard
- **Gửi nhiều ảnh (tối đa 9 ảnh/lần)**: Tự tối ưu bản preview HD xem ngay trong app (click vào ảnh để mở trình xem HD) đồng thời lưu ảnh gốc không nén để tải về bất cứ lúc nào.
- **Chia sẻ tài liệu (`Word`, `Excel`, `PowerPoint`, `PDF`, `ZIP`, `TXT`...)**: Tối đa 5 file/lần (tối đa 50 MB/file), lưu trên **Supabase Storage** với hạn mức mặc định **100 MB / người dùng** kèm trình **Quản lý file & dọn dung lượng (`M`)**.
- **Dán trực tiếp từ Clipboard (`Ctrl+V` / `Alt+V` / Chuột phải / nút `📋 Dán`)**: Hỗ trợ dán thẳng file từ Windows Explorer (`CF_HDROP`), ảnh chụp màn hình (`Win+Shift+S`), hoặc đoạn văn bản nhiều dòng.

### Thông báo Windows & Tự động cập nhật
- **Thông báo Desktop gốc (Windows Toast)**: Dùng trực tiếp Win32 `Shell_NotifyIconW` (không gọi PowerShell, không lag), tự hiện thông báo & nháy Taskbar khi cửa sổ đang ẩn; bật/tắt chi tiết từng mục trong Cài đặt (`S` hoặc `,`).
- **Tự động cập nhật (Auto-Update)**: Kiểm tra & tải bản mới trực tiếp từ GitHub Releases (`U` hoặc `echat.exe --update`), tự thay thế binary và dọn file cũ.

---

## Cài đặt & Triển khai (Self-Host)

### Bước 1: Khởi tạo Database trên Supabase (chỉ làm 1 lần)
1. Tạo 1 dự án Supabase (hoặc dùng Supabase Self-hosted của bạn).
2. Mở **Supabase Dashboard → SQL Editor**, dán toàn bộ nội dung file [`supabase/schema.sql`](supabase/schema.sql) và bấm **Run**.
   - Script an toàn khi chạy lại nhiều lần (idempotent), tự tạo các bảng, RLS, RPC, 10 máy chủ cộng đồng và private Storage bucket `echat-files`.

### Bước 2: Cấu hình kết nối
Bạn có **3 cách** cấu hình `supabase_url` và `supabase_anon_key`:

1. **Nhúng sẵn vào `echat.exe` khi build (Khuyên dùng khi phân phối 1 file duy nhất)**:
   - Copy [`echat.build.toml.example`](echat.build.toml.example) thành `echat.build.toml` (file này đã có trong `.gitignore`, **không bao giờ bị push lên Git**):
     ```toml
     supabase_url = "https://YOUR-PROJECT-ID.supabase.co"
     supabase_anon_key = "YOUR-SUPABASE-ANON-PUBLIC-KEY"
     github_repo = "YOUR-USER/YOUR-RELEASES-REPO"
     room_kdf_domain = "echat-e2ee-v1-room-domain::v1"
     ```
   - Hoặc truyền qua biến môi trường / GitHub Secrets: `ECHAT_BUILD_SUPABASE_URL`, `ECHAT_BUILD_SUPABASE_ANON_KEY`, `ECHAT_BUILD_GITHUB_REPO`, `ECHAT_BUILD_ROOM_KDF_DOMAIN`.
2. **File cấu hình chạy lúc mở app**: Copy [`echat.toml.example`](echat.toml.example) thành `echat.toml` đặt cạnh `echat.exe` (hoặc dùng `.env`).
3. **Nhập trực tiếp trong app**: Nếu chưa cấu hình sẵn, lần đầu mở `echat.exe` sẽ tự hiện màn hình Setup để nhập URL và Anon Key.

### Bước 3: Tự build file `.exe` trên Windows

**Yêu cầu**: Đã cài [Rust (`rustup`)](https://rustup.rs/).

- Với toolchain GNU (`x86_64-pc-windows-gnu`, không cần Visual Studio):
  ```powershell
  powershell -ExecutionPolicy Bypass -File .\build.ps1
  ```
- Hoặc với toolchain MSVC (`x86_64-pc-windows-msvc`):
  ```powershell
  cargo test
  cargo build --release
  ```

File thực thi có sẵn icon nhúng được xuất tại `dist\echat.exe` (hoặc `target\release\echat.exe`).

---

## Phím tắt & Điều khiển chính

Nhấn **`F1`** hoặc **`?`** bất cứ lúc nào trong app để mở bảng phím tắt đầy đủ.

| Nhóm | Phím / Thao tác | Chức năng |
|------|-----------------|-----------|
| **Điều hướng** | `1` / `2` / `3` / `4` | Chuyển tab Bạn bè (DM) / Máy chủ / Phòng Private / Social Net |
| | `j`/`k`, `↑`/`↓` | Chọn hội thoại hoặc phòng chat |
| | `PgUp` / `PgDn` / `End` / Cuộn chuột | Cuộn vô hạn xem lịch sử / Về tin mới nhất |
| **Soạn tin** | `i` / `Enter` | Vào phòng / Nhập & gửi tin nhắn |
| | `Ctrl+Enter` / `Shift+Enter` / `Ctrl+J` | Xuống dòng trong ô nhập tin |
| | `Ctrl+A`, `Shift+←/→/↑/↓` | Bôi đen chọn chữ trong ô nhập (`Ctrl+C`/`X`) |
| | `R` hoặc **Double-click tin nhắn** | Reply / Quote tin nhắn (`Alt+↑/↓` đổi tin trả lời) |
| | `Kéo chuột` / `Chuột phải` | Bôi đen & tự copy / Copy toàn bộ tin nhắn |
| **Media & File** | `Ctrl+V` / `Alt+V` / nút `📋 Dán` | Dán ảnh chụp màn hình, file, hoặc text vào chat |
| | `p` / `F` | Gửi ảnh (tối đa 9) / Gửi tài liệu (tối đa 5) |
| | `v` hoặc **Click ảnh/file** | Xem ảnh HD / Tải ảnh & tài liệu gốc |
| | `M` | Quản lý file đã upload & bộ nhớ 100 MB |
| **Phòng & Bạn** | `/` hoặc `s` | Tìm kiếm người dùng & kết bạn |
| | `f` | Xem & duyệt lời mời kết bạn |
| | `n` / `J` | Tạo phòng Private / Nhập mã 6 ký tự vào phòng |
| | `a` / `m` | Ghim thông báo (Chủ phòng) / Quản lý thành viên |
| | `D` | Hủy kết bạn / Rời phòng / Xóa bài viết & bình luận |
| **Social Net** | `4` | Mở tab **Social Net** (`4:Net`) |
| | `c` / `i` / `p` | Viết bài mới / Đính kèm ảnh vào bài (tối đa 9 ảnh) |
| | `a` (`+`) / `z` (`-`) | **UpVote** (`▲`) / **DownVote** (`▼`) bài viết hoặc bình luận |
| | `Enter` / `R` / `t` | Mở bình luận 3 cấp / Trả lời bình luận (≤3 cấp) / Đổi bộ lọc |
| **Hệ thống** | `u` | Đổi giao diện chat (Hiện đại 2 bên / Cơ bản 1 bên) |
| | `S` hoặc `,` | Cài đặt Thông báo Toast & Giao diện |
| | `U` | Kiểm tra & tự động cập nhật phiên bản mới |
| | `L` / `q` / `Ctrl+C` | Đăng xuất / Thoát ứng dụng |

---

## Cấu trúc thư mục

```text
EChat/
├── assets/                 # Icon trắng đen tối giản (SVG, PNG, ICO nhúng vào .exe)
├── src/
│   ├── main.rs             # Điểm vào, CLI flags (--config, --url, --key, --update)
│   ├── app.rs              # Trạng thái ứng dụng, sự kiện bàn phím/chuột, async tasks
│   ├── crypto.rs           # E2EE (X25519 ECDH, PBKDF2-HMAC-SHA256, AES-256-GCM)
│   ├── dpapi.rs            # Mã hóa token & khóa cục bộ bằng Windows DPAPI
│   ├── supabase.rs         # Client gọi Supabase RPC & Storage API
│   ├── input.rs            # Bộ đệm nhập văn bản nhiều dòng UTF-8 & vùng chọn
│   ├── media.rs            # Nén ảnh preview HD, chia chunk ảnh gốc & xử lý file
│   ├── clipboard.rs        # Đọc/ghi clipboard Windows (Text, CF_HDROP, PNG/CF_DIB)
│   ├── notify.rs           # Thông báo Windows Toast gốc (Win32 Shell_NotifyIconW)
│   ├── console.rs          # Khởi tạo UTF-8 (CP 65001), VT100 & Emoji trên Windows
│   ├── updater.rs          # Auto-updater từ GitHub Releases
│   └── ui/                 # Các màn hình & modal Ratatui (chat, help, settings, ...)
├── supabase/schema.sql     # Toàn bộ schema Postgres, RLS, RPC & Storage bucket
├── build.rs                # Đọc echat.build.toml & nhúng icon COFF thuần Rust
├── build.ps1               # Script test & build 1 lệnh trên Windows
├── echat.build.toml.example
└── echat.toml.example
```

## Phát hành bản mới (Auto-Update)

1. Tăng số phiên bản `version = "X.Y.Z"` trong `Cargo.toml`.
2. Build file `echat.exe` (có cấu hình `github_repo` trong `echat.build.toml` hoặc GitHub Secrets).
3. Tạo GitHub Release với tag `vX.Y.Z` và đính kèm file `echat.exe`. Các máy đang chạy bản cũ sẽ tự nhận được thông báo cập nhật và nâng cấp bằng phím `U`.

## Lưu ý bảo mật khi fork / tự phát hành

- **Không bao giờ commit** `echat.build.toml`, `echat.toml`, `.env`, `session.toml`, hoặc `dist/echat.exe` lên repository công khai.
- Khi đã triển khai cho người dùng, giữ nguyên giá trị `room_kdf_domain` để đảm bảo các tin nhắn phòng chat cũ vẫn giải mã được bình thường.
