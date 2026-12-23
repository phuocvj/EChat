-- ============================================================================
-- EChat - Supabase Single-Database Backend Schema
-- ============================================================================
-- Run this entire script ONCE in your Supabase Dashboard -> SQL Editor.
-- It creates tables (with strict RLS) and RPC functions for:
--   - Simple username + password registration & login (bcrypt via pgcrypto)
--   - Searching users
--   - Friend requests (send, accept, decline/cancel, remove friend)
--   - 1-on-1 real-time-polled messaging with unread counts & online presence
--   - Community chat rooms (Máy chủ 1..10, max 500 members per server)
-- ============================================================================

CREATE EXTENSION IF NOT EXISTS pgcrypto;

-- ----------------------------------------------------------------------------
-- 1. Tables
-- ----------------------------------------------------------------------------

CREATE TABLE IF NOT EXISTS public.app_users (
    id                  UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    username            TEXT NOT NULL,
    password_hash       TEXT NOT NULL,
    storage_quota_bytes BIGINT NOT NULL DEFAULT 104857600,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT app_users_username_len CHECK (char_length(username) BETWEEN 3 AND 24),
    CONSTRAINT app_users_username_fmt CHECK (username ~ '^[A-Za-z0-9_.-]+$')
);

-- Default 100 MB (104,857,600 bytes) storage quota per user on existing databases
ALTER TABLE public.app_users
    ADD COLUMN IF NOT EXISTS storage_quota_bytes BIGINT NOT NULL DEFAULT 104857600;

-- Per-user E2EE X25519 key vault (private key is encrypted client-side with password-derived KEK)
ALTER TABLE public.app_users ADD COLUMN IF NOT EXISTS e2ee_public_key TEXT;
ALTER TABLE public.app_users ADD COLUMN IF NOT EXISTS e2ee_encrypted_private_key TEXT;
ALTER TABLE public.app_users ADD COLUMN IF NOT EXISTS e2ee_key_salt TEXT;

CREATE UNIQUE INDEX IF NOT EXISTS idx_app_users_username_lower
    ON public.app_users (lower(username));

CREATE TABLE IF NOT EXISTS public.user_sessions (
    token      TEXT PRIMARY KEY,
    user_id    UUID NOT NULL REFERENCES public.app_users(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL DEFAULT (now() + interval '30 days')
);

CREATE INDEX IF NOT EXISTS idx_user_sessions_user_id
    ON public.user_sessions (user_id);

CREATE TABLE IF NOT EXISTS public.friendships (
    id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    requester_id UUID NOT NULL REFERENCES public.app_users(id) ON DELETE CASCADE,
    addressee_id UUID NOT NULL REFERENCES public.app_users(id) ON DELETE CASCADE,
    status       TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'accepted')),
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT friendships_no_self CHECK (requester_id <> addressee_id)
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_friendships_pair
    ON public.friendships (LEAST(requester_id, addressee_id), GREATEST(requester_id, addressee_id));

CREATE INDEX IF NOT EXISTS idx_friendships_requester ON public.friendships (requester_id);
CREATE INDEX IF NOT EXISTS idx_friendships_addressee ON public.friendships (addressee_id);

CREATE TABLE IF NOT EXISTS public.messages (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    sender_id   UUID NOT NULL REFERENCES public.app_users(id) ON DELETE CASCADE,
    receiver_id UUID NOT NULL REFERENCES public.app_users(id) ON DELETE CASCADE,
    content     TEXT NOT NULL DEFAULT '' CHECK (char_length(content) BETWEEN 0 AND 8000),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    read_at     TIMESTAMPTZ,
    reply_to_id BIGINT REFERENCES public.messages(id) ON DELETE SET NULL,
    CONSTRAINT messages_no_self CHECK (sender_id <> receiver_id)
);

ALTER TABLE public.messages
    ADD COLUMN IF NOT EXISTS reply_to_id BIGINT REFERENCES public.messages(id) ON DELETE SET NULL;
ALTER TABLE public.messages
    ADD COLUMN IF NOT EXISTS is_recalled BOOLEAN NOT NULL DEFAULT false;
ALTER TABLE public.messages
    ADD COLUMN IF NOT EXISTS recalled_at TIMESTAMPTZ;
ALTER TABLE public.messages
    ADD COLUMN IF NOT EXISTS edited_at TIMESTAMPTZ;

-- Allow encrypted ciphertext payloads (E2E1:...) up to 8000 chars
DO $$
BEGIN
    ALTER TABLE public.messages DROP CONSTRAINT IF EXISTS messages_content_check;
    ALTER TABLE public.messages ADD CONSTRAINT messages_content_check CHECK (char_length(content) BETWEEN 0 AND 8000);
EXCEPTION WHEN duplicate_object THEN NULL;
END $$;

CREATE INDEX IF NOT EXISTS idx_messages_pair_id
    ON public.messages (LEAST(sender_id, receiver_id), GREATEST(sender_id, receiver_id), id DESC);

CREATE INDEX IF NOT EXISTS idx_messages_unread
    ON public.messages (receiver_id, sender_id)
    WHERE read_at IS NULL;

-- Community & Private chat rooms
-- Public servers: id 1..10 (Máy chủ 1 -> Máy chủ 10, max 500 members)
-- Private rooms:  id >= 1001, unique 6-char invite_code, owner_id, pinned announcement
CREATE TABLE IF NOT EXISTS public.community_rooms (
    id           INT PRIMARY KEY,
    name         TEXT NOT NULL,
    description  TEXT NOT NULL DEFAULT '',
    max_members  INT NOT NULL DEFAULT 500 CHECK (max_members > 0),
    is_private   BOOLEAN NOT NULL DEFAULT false,
    invite_code  TEXT,
    owner_id     UUID REFERENCES public.app_users(id) ON DELETE SET NULL,
    announcement TEXT NOT NULL DEFAULT '',
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Safe idempotent column additions for existing databases
ALTER TABLE public.community_rooms ADD COLUMN IF NOT EXISTS is_private   BOOLEAN NOT NULL DEFAULT false;
ALTER TABLE public.community_rooms ADD COLUMN IF NOT EXISTS invite_code  TEXT;
ALTER TABLE public.community_rooms ADD COLUMN IF NOT EXISTS owner_id     UUID REFERENCES public.app_users(id) ON DELETE SET NULL;
ALTER TABLE public.community_rooms ADD COLUMN IF NOT EXISTS announcement TEXT NOT NULL DEFAULT '';
ALTER TABLE public.community_rooms ADD COLUMN IF NOT EXISTS room_key_seed TEXT NOT NULL DEFAULT encode(gen_random_bytes(32), 'base64');

UPDATE public.community_rooms
SET room_key_seed = encode(gen_random_bytes(32), 'base64')
WHERE room_key_seed IS NULL OR length(trim(room_key_seed)) = 0;

CREATE SEQUENCE IF NOT EXISTS public.private_room_id_seq START WITH 1001 INCREMENT BY 1;

CREATE UNIQUE INDEX IF NOT EXISTS idx_community_rooms_invite_code
    ON public.community_rooms (upper(invite_code))
    WHERE invite_code IS NOT NULL;

CREATE TABLE IF NOT EXISTS public.room_members (
    room_id              INT NOT NULL REFERENCES public.community_rooms(id) ON DELETE CASCADE,
    user_id              UUID NOT NULL REFERENCES public.app_users(id) ON DELETE CASCADE,
    joined_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_read_message_id BIGINT NOT NULL DEFAULT 0,
    is_muted             BOOLEAN NOT NULL DEFAULT false,
    PRIMARY KEY (room_id, user_id)
);

ALTER TABLE public.room_members ADD COLUMN IF NOT EXISTS is_muted BOOLEAN NOT NULL DEFAULT false;

CREATE INDEX IF NOT EXISTS idx_room_members_user_id
    ON public.room_members (user_id, room_id);

CREATE TABLE IF NOT EXISTS public.room_bans (
    room_id   INT NOT NULL REFERENCES public.community_rooms(id) ON DELETE CASCADE,
    user_id   UUID NOT NULL REFERENCES public.app_users(id) ON DELETE CASCADE,
    banned_by UUID REFERENCES public.app_users(id) ON DELETE SET NULL,
    banned_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (room_id, user_id)
);

CREATE TABLE IF NOT EXISTS public.room_messages (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    room_id    INT NOT NULL REFERENCES public.community_rooms(id) ON DELETE CASCADE,
    sender_id  UUID NOT NULL REFERENCES public.app_users(id) ON DELETE CASCADE,
    content     TEXT NOT NULL DEFAULT '' CHECK (char_length(content) BETWEEN 0 AND 8000),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    reply_to_id BIGINT REFERENCES public.room_messages(id) ON DELETE SET NULL
);

ALTER TABLE public.room_messages
    ADD COLUMN IF NOT EXISTS reply_to_id BIGINT REFERENCES public.room_messages(id) ON DELETE SET NULL;
ALTER TABLE public.room_messages
    ADD COLUMN IF NOT EXISTS is_recalled BOOLEAN NOT NULL DEFAULT false;
ALTER TABLE public.room_messages
    ADD COLUMN IF NOT EXISTS recalled_at TIMESTAMPTZ;
ALTER TABLE public.room_messages
    ADD COLUMN IF NOT EXISTS edited_at TIMESTAMPTZ;

DO $$
BEGIN
    ALTER TABLE public.room_messages DROP CONSTRAINT IF EXISTS room_messages_content_check;
    ALTER TABLE public.room_messages ADD CONSTRAINT room_messages_content_check CHECK (char_length(content) BETWEEN 0 AND 8000);
EXCEPTION WHEN duplicate_object THEN NULL;
END $$;

CREATE INDEX IF NOT EXISTS idx_room_messages_room_id_desc
    ON public.room_messages (room_id, id DESC);

-- Attachments: images (preview + lossless chunks) & documents (Supabase Storage bucket `echat-files`)
CREATE TABLE IF NOT EXISTS public.chat_attachments (
    id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    uploader_id     UUID NOT NULL REFERENCES public.app_users(id) ON DELETE CASCADE,
    dm_message_id   BIGINT REFERENCES public.messages(id) ON DELETE CASCADE,
    room_message_id BIGINT REFERENCES public.room_messages(id) ON DELETE CASCADE,
    sort_order      INT NOT NULL DEFAULT 0,
    kind            TEXT NOT NULL DEFAULT 'image' CHECK (kind IN ('image', 'file')),
    filename        TEXT NOT NULL,
    mime_type       TEXT NOT NULL,
    width           INT NOT NULL DEFAULT 0,
    height          INT NOT NULL DEFAULT 0,
    original_size   INT NOT NULL CHECK (original_size BETWEEN 1 AND 52428800),
    thumb_size      INT NOT NULL DEFAULT 0,
    thumb_data      BYTEA,
    storage_bucket  TEXT,
    storage_path    TEXT,
    total_chunks    INT NOT NULL DEFAULT 1 CHECK (total_chunks BETWEEN 0 AND 64),
    is_complete     BOOLEAN NOT NULL DEFAULT false,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Safe idempotent upgrades for existing databases
ALTER TABLE public.chat_attachments ADD COLUMN IF NOT EXISTS kind           TEXT NOT NULL DEFAULT 'image';
ALTER TABLE public.chat_attachments ADD COLUMN IF NOT EXISTS storage_bucket TEXT;
ALTER TABLE public.chat_attachments ADD COLUMN IF NOT EXISTS storage_path   TEXT;
ALTER TABLE public.chat_attachments ALTER COLUMN thumb_data DROP NOT NULL;

DO $$
BEGIN
    ALTER TABLE public.chat_attachments DROP CONSTRAINT IF EXISTS chat_attachments_original_size_check;
    ALTER TABLE public.chat_attachments ADD CONSTRAINT chat_attachments_original_size_check CHECK (original_size BETWEEN 1 AND 52428800);
    ALTER TABLE public.chat_attachments DROP CONSTRAINT IF EXISTS chat_attachments_total_chunks_check;
    ALTER TABLE public.chat_attachments ADD CONSTRAINT chat_attachments_total_chunks_check CHECK (total_chunks BETWEEN 0 AND 64);
EXCEPTION WHEN duplicate_object THEN NULL;
END $$;

CREATE INDEX IF NOT EXISTS idx_chat_attachments_uploader
    ON public.chat_attachments (uploader_id, created_at DESC);

CREATE INDEX IF NOT EXISTS idx_chat_attachments_storage_path
    ON public.chat_attachments (storage_path)
    WHERE storage_path IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_chat_attachments_dm
    ON public.chat_attachments (dm_message_id, sort_order)
    WHERE dm_message_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_chat_attachments_room
    ON public.chat_attachments (room_message_id, sort_order)
    WHERE room_message_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS public.chat_attachment_chunks (
    attachment_id UUID NOT NULL REFERENCES public.chat_attachments(id) ON DELETE CASCADE,
    chunk_index   INT NOT NULL CHECK (chunk_index >= 0),
    chunk_data    BYTEA NOT NULL,
    PRIMARY KEY (attachment_id, chunk_index)
);

-- Seed 10 community servers (idempotent: safe to re-run)
INSERT INTO public.community_rooms (id, name, description, max_members, is_private)
SELECT
    g,
    'Máy chủ ' || g,
    'Phòng chat cộng đồng Máy chủ ' || g || ' (tối đa 500 thành viên)',
    500,
    false
FROM generate_series(1, 10) AS g
ON CONFLICT (id) DO NOTHING;

-- Rate limiting & brute-force protection table
CREATE TABLE IF NOT EXISTS public.rate_limits (
    bucket       TEXT PRIMARY KEY,
    hit_count    INT NOT NULL DEFAULT 0,
    window_start TIMESTAMPTZ NOT NULL DEFAULT now(),
    locked_until TIMESTAMPTZ
);

-- Ephemeral live typing indicator (at most 1 row per user, 5s TTL)
CREATE TABLE IF NOT EXISTS public.typing_status (
    user_id    UUID PRIMARY KEY REFERENCES public.app_users(id) ON DELETE CASCADE,
    dm_peer_id UUID REFERENCES public.app_users(id) ON DELETE CASCADE,
    room_id    INT REFERENCES public.community_rooms(id) ON DELETE CASCADE,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_typing_status_dm
    ON public.typing_status (dm_peer_id, updated_at DESC)
    WHERE dm_peer_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_typing_status_room
    ON public.typing_status (room_id, updated_at DESC)
    WHERE room_id IS NOT NULL;

-- Per-user hidden messages ("Xóa ở phía tôi")
CREATE TABLE IF NOT EXISTS public.message_hidden (
    user_id    UUID NOT NULL REFERENCES public.app_users(id) ON DELETE CASCADE,
    message_id BIGINT NOT NULL REFERENCES public.messages(id) ON DELETE CASCADE,
    hidden_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, message_id)
);

CREATE TABLE IF NOT EXISTS public.room_message_hidden (
    user_id    UUID NOT NULL REFERENCES public.app_users(id) ON DELETE CASCADE,
    message_id BIGINT NOT NULL REFERENCES public.room_messages(id) ON DELETE CASCADE,
    hidden_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, message_id)
);

-- Lightweight conversation revision counter for real-time recall/delete sync
CREATE TABLE IF NOT EXISTS public.conversation_revisions (
    conv_key   TEXT PRIMARY KEY,
    rev        BIGINT NOT NULL DEFAULT 1,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- ============================================================================
-- Social Net (Menu #4): Posts, 3-Level Nested Comments & UpVote/DownVote
-- ============================================================================

CREATE TABLE IF NOT EXISTS public.social_posts (
    id          BIGSERIAL PRIMARY KEY,
    author_id   UUID NOT NULL REFERENCES public.app_users(id) ON DELETE CASCADE,
    content     TEXT NOT NULL DEFAULT '' CHECK (char_length(content) <= 8000),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS idx_social_posts_id_desc
    ON public.social_posts (id DESC);

CREATE INDEX IF NOT EXISTS idx_social_posts_author_id
    ON public.social_posts (author_id, id DESC);

-- Link chat_attachments to social_posts (for multi-image posts, reusing preview + lossless chunks)
ALTER TABLE public.chat_attachments
    ADD COLUMN IF NOT EXISTS social_post_id BIGINT REFERENCES public.social_posts(id) ON DELETE CASCADE;

CREATE INDEX IF NOT EXISTS idx_chat_attachments_social_post
    ON public.chat_attachments (social_post_id, sort_order)
    WHERE social_post_id IS NOT NULL;

-- 3-level nested comments (depth 1 = root comment, depth 2 = reply, depth 3 = nested reply)
CREATE TABLE IF NOT EXISTS public.social_comments (
    id          BIGSERIAL PRIMARY KEY,
    post_id     BIGINT NOT NULL REFERENCES public.social_posts(id) ON DELETE CASCADE,
    author_id   UUID NOT NULL REFERENCES public.app_users(id) ON DELETE CASCADE,
    parent_id   BIGINT REFERENCES public.social_comments(id) ON DELETE CASCADE,
    root_id     BIGINT REFERENCES public.social_comments(id) ON DELETE CASCADE,
    depth       SMALLINT NOT NULL DEFAULT 1 CHECK (depth BETWEEN 1 AND 3),
    content     TEXT NOT NULL CHECK (char_length(trim(content)) BETWEEN 1 AND 4000),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS idx_social_comments_post_id
    ON public.social_comments (post_id, id ASC);

CREATE INDEX IF NOT EXISTS idx_social_comments_parent_id
    ON public.social_comments (parent_id)
    WHERE parent_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_social_comments_root_id
    ON public.social_comments (root_id)
    WHERE root_id IS NOT NULL;

-- Reactions / Votes (UpVote = +1, DownVote = -1) on both posts and comments
CREATE TABLE IF NOT EXISTS public.social_votes (
    id          BIGSERIAL PRIMARY KEY,
    user_id     UUID NOT NULL REFERENCES public.app_users(id) ON DELETE CASCADE,
    post_id     BIGINT REFERENCES public.social_posts(id) ON DELETE CASCADE,
    comment_id  BIGINT REFERENCES public.social_comments(id) ON DELETE CASCADE,
    vote        SMALLINT NOT NULL CHECK (vote IN (-1, 1)),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK ((post_id IS NOT NULL)::int + (comment_id IS NOT NULL)::int = 1)
);

CREATE UNIQUE INDEX IF NOT EXISTS uq_social_votes_user_post
    ON public.social_votes (user_id, post_id)
    WHERE post_id IS NOT NULL;

CREATE UNIQUE INDEX IF NOT EXISTS uq_social_votes_user_comment
    ON public.social_votes (user_id, comment_id)
    WHERE comment_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_social_votes_post_id
    ON public.social_votes (post_id)
    WHERE post_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_social_votes_comment_id
    ON public.social_votes (comment_id)
    WHERE comment_id IS NOT NULL;

-- One-time schema migration tracker
CREATE TABLE IF NOT EXISTS public.echat_migrations (
    name       TEXT PRIMARY KEY,
    applied_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- ONE-TIME v0.6.0 MIGRATION: Wipe all old unencrypted messages & sessions so E2EE starts clean.
-- Preserves all user accounts, friendships, servers, and private rooms. Safe to re-run schema.sql!
DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM public.echat_migrations WHERE name = 'v0.6.0_e2ee_reset_messages'
    ) THEN
        DELETE FROM public.chat_attachment_chunks;
        DELETE FROM public.chat_attachments;
        DELETE FROM public.messages;
        DELETE FROM public.room_messages;
        UPDATE public.room_members SET last_read_message_id = 0;
        DELETE FROM public.user_sessions;
        BEGIN
            DELETE FROM storage.objects WHERE bucket_id = 'echat-files';
        EXCEPTION WHEN OTHERS THEN
            NULL;
        END;
        INSERT INTO public.echat_migrations (name) VALUES ('v0.6.0_e2ee_reset_messages');
    END IF;
END $$;

-- ----------------------------------------------------------------------------
-- 2. Lock Down Direct Table Access (RLS + Revoke)
-- All client operations go exclusively through validated SECURITY DEFINER RPCs.
-- ----------------------------------------------------------------------------

ALTER TABLE public.app_users       ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.user_sessions   ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.friendships     ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.messages        ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.community_rooms ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.room_members    ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.room_bans       ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.room_messages          ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.rate_limits            ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.chat_attachments       ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.chat_attachment_chunks ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.echat_migrations       ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.typing_status          ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.message_hidden         ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.room_message_hidden    ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.conversation_revisions ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.social_posts           ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.social_comments        ENABLE ROW LEVEL SECURITY;
ALTER TABLE public.social_votes           ENABLE ROW LEVEL SECURITY;

REVOKE ALL ON TABLE public.app_users              FROM anon, authenticated;
REVOKE ALL ON TABLE public.user_sessions          FROM anon, authenticated;
REVOKE ALL ON TABLE public.friendships            FROM anon, authenticated;
REVOKE ALL ON TABLE public.messages               FROM anon, authenticated;
REVOKE ALL ON TABLE public.community_rooms        FROM anon, authenticated;
REVOKE ALL ON TABLE public.room_members           FROM anon, authenticated;
REVOKE ALL ON TABLE public.room_bans              FROM anon, authenticated;
REVOKE ALL ON TABLE public.room_messages          FROM anon, authenticated;
REVOKE ALL ON TABLE public.rate_limits            FROM anon, authenticated;
REVOKE ALL ON TABLE public.chat_attachments       FROM anon, authenticated;
REVOKE ALL ON TABLE public.chat_attachment_chunks FROM anon, authenticated;
REVOKE ALL ON TABLE public.echat_migrations       FROM anon, authenticated;
REVOKE ALL ON TABLE public.typing_status          FROM anon, authenticated;
REVOKE ALL ON TABLE public.message_hidden         FROM anon, authenticated;
REVOKE ALL ON TABLE public.room_message_hidden    FROM anon, authenticated;
REVOKE ALL ON TABLE public.conversation_revisions FROM anon, authenticated;
REVOKE ALL ON TABLE public.social_posts           FROM anon, authenticated;
REVOKE ALL ON TABLE public.social_comments        FROM anon, authenticated;
REVOKE ALL ON TABLE public.social_votes           FROM anon, authenticated;

-- ----------------------------------------------------------------------------
-- 3. Internal Helper: Resolve & Refresh Session
-- ----------------------------------------------------------------------------

CREATE OR REPLACE FUNCTION public._echat_resolve_session(p_token TEXT)
RETURNS UUID
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_user_id UUID;
BEGIN
    IF p_token IS NULL OR length(trim(p_token)) = 0 THEN
        RAISE EXCEPTION 'UNAUTHORIZED: Missing session token';
    END IF;

    SELECT s.user_id INTO v_user_id
    FROM public.user_sessions s
    WHERE s.token = p_token
      AND s.expires_at > now();

    IF v_user_id IS NULL THEN
        RAISE EXCEPTION 'UNAUTHORIZED: Invalid or expired session';
    END IF;

    UPDATE public.app_users
    SET last_seen_at = now()
    WHERE id = v_user_id;

    RETURN v_user_id;
END;
$$;

REVOKE ALL ON FUNCTION public._echat_resolve_session(TEXT) FROM PUBLIC, anon, authenticated;

-- Internal Helper: Fixed-window rate limiter (anti-spam)
CREATE OR REPLACE FUNCTION public._echat_consume_rate_limit(
    p_bucket TEXT,
    p_max_hits INT,
    p_window_seconds INT,
    p_error_msg TEXT
)
RETURNS VOID
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_row  RECORD;
    v_wait INT;
BEGIN
    INSERT INTO public.rate_limits (bucket, hit_count, window_start, locked_until)
    VALUES (p_bucket, 0, now(), NULL)
    ON CONFLICT (bucket) DO NOTHING;

    SELECT * INTO v_row
    FROM public.rate_limits
    WHERE bucket = p_bucket
    FOR UPDATE;

    IF v_row.locked_until IS NOT NULL AND v_row.locked_until > now() THEN
        v_wait := GREATEST(1, CEIL(EXTRACT(EPOCH FROM (v_row.locked_until - now())))::int);
        RAISE EXCEPTION '% (thử lại sau %s)', p_error_msg, v_wait;
    END IF;

    IF v_row.window_start + make_interval(secs => p_window_seconds) <= now() THEN
        UPDATE public.rate_limits
        SET hit_count = 1, window_start = now(), locked_until = NULL
        WHERE bucket = p_bucket;
        RETURN;
    END IF;

    IF v_row.hit_count >= p_max_hits THEN
        v_wait := GREATEST(
            1,
            CEIL(EXTRACT(EPOCH FROM ((v_row.window_start + make_interval(secs => p_window_seconds)) - now())))::int
        );
        RAISE EXCEPTION '% (thử lại sau %s)', p_error_msg, v_wait;
    END IF;

    UPDATE public.rate_limits
    SET hit_count = v_row.hit_count + 1
    WHERE bucket = p_bucket;
END;
$$;

REVOKE ALL ON FUNCTION public._echat_consume_rate_limit(TEXT, INT, INT, TEXT) FROM PUBLIC, anon, authenticated;

-- ----------------------------------------------------------------------------
-- 4. Public RPC Functions
-- ----------------------------------------------------------------------------

-- 4.1 Ping / Health Check
CREATE OR REPLACE FUNCTION public.echat_ping()
RETURNS JSONB
LANGUAGE sql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
    SELECT jsonb_build_object(
        'ok', true,
        'app', 'echat',
        'version', 1
    );
$$;

-- 4.2 Register (username + password only, with anti-flood limit)
CREATE OR REPLACE FUNCTION public.echat_register(p_username TEXT, p_password TEXT)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_username TEXT := trim(COALESCE(p_username, ''));
    v_password TEXT := COALESCE(p_password, '');
    v_user_id  UUID;
    v_token    TEXT;
BEGIN
    PERFORM public._echat_consume_rate_limit(
        'reg:global',
        20,
        60,
        'Hệ thống đang có quá nhiều lượt đăng ký cùng lúc'
    );

    IF char_length(v_username) < 3 OR char_length(v_username) > 24 THEN
        RAISE EXCEPTION 'Username must be 3-24 characters';
    END IF;

    IF v_username !~ '^[A-Za-z0-9_.-]+$' THEN
        RAISE EXCEPTION 'Username may only contain letters, numbers, _, ., -';
    END IF;

    IF char_length(v_password) < 4 THEN
        RAISE EXCEPTION 'Password must be at least 4 characters';
    END IF;

    IF EXISTS (SELECT 1 FROM public.app_users WHERE lower(username) = lower(v_username)) THEN
        RAISE EXCEPTION 'Username "%" is already taken', v_username;
    END IF;

    INSERT INTO public.app_users (username, password_hash)
    VALUES (v_username, crypt(v_password, gen_salt('bf')))
    RETURNING id INTO v_user_id;

    v_token := encode(gen_random_bytes(32), 'hex');

    INSERT INTO public.user_sessions (token, user_id)
    VALUES (v_token, v_user_id);

    RETURN jsonb_build_object(
        'user_id', v_user_id,
        'username', v_username,
        'token', v_token
    );
END;
$$;

-- 4.3 Login (with persistent brute-force lockout: 5 failed attempts / 5 min -> 5 min lock)
-- Note: returns {"error": "..."} on auth failure so the failed attempt counter COMMITS cleanly.
CREATE OR REPLACE FUNCTION public.echat_login(p_username TEXT, p_password TEXT)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_username TEXT := trim(COALESCE(p_username, ''));
    v_password TEXT := COALESCE(p_password, '');
    v_bucket   TEXT := 'login:' || lower(v_username);
    v_rl       RECORD;
    v_hits     INT;
    v_wait     INT;
    v_user     RECORD;
    v_token    TEXT;
BEGIN
    IF char_length(v_username) = 0 THEN
        RETURN jsonb_build_object('error', 'Vui lòng nhập tài khoản');
    END IF;

    INSERT INTO public.rate_limits (bucket, hit_count, window_start, locked_until)
    VALUES (v_bucket, 0, now(), NULL)
    ON CONFLICT (bucket) DO NOTHING;

    SELECT * INTO v_rl
    FROM public.rate_limits
    WHERE bucket = v_bucket
    FOR UPDATE;

    IF v_rl.locked_until IS NOT NULL AND v_rl.locked_until > now() THEN
        v_wait := GREATEST(1, CEIL(EXTRACT(EPOCH FROM (v_rl.locked_until - now())))::int);
        RETURN jsonb_build_object(
            'error',
            format('Nhập sai quá nhiều lần. Tài khoản tạm khóa %s giây.', v_wait)
        );
    END IF;

    SELECT id, username, password_hash, e2ee_public_key, e2ee_encrypted_private_key, e2ee_key_salt
    INTO v_user
    FROM public.app_users
    WHERE lower(username) = lower(v_username);

    IF NOT FOUND OR v_user.password_hash <> crypt(v_password, v_user.password_hash) THEN
        IF v_rl.window_start + interval '5 minutes' <= now() THEN
            v_hits := 1;
            UPDATE public.rate_limits
            SET hit_count = 1, window_start = now(), locked_until = NULL
            WHERE bucket = v_bucket;
        ELSE
            v_hits := v_rl.hit_count + 1;
            IF v_hits >= 5 THEN
                UPDATE public.rate_limits
                SET hit_count = v_hits, locked_until = now() + interval '5 minutes'
                WHERE bucket = v_bucket;
                RETURN jsonb_build_object(
                    'error',
                    'Sai mật khẩu 5 lần liên tiếp. Tạm khóa đăng nhập 5 phút.'
                );
            ELSE
                UPDATE public.rate_limits
                SET hit_count = v_hits
                WHERE bucket = v_bucket;
            END IF;
        END IF;

        RETURN jsonb_build_object(
            'error',
            format('Sai tài khoản hoặc mật khẩu (còn %s lần thử)', GREATEST(0, 5 - v_hits))
        );
    END IF;

    -- Clear brute-force counter on successful login
    DELETE FROM public.rate_limits WHERE bucket = v_bucket;

    UPDATE public.app_users
    SET last_seen_at = now()
    WHERE id = v_user.id;

    -- Clean up expired sessions opportunistically
    DELETE FROM public.user_sessions
    WHERE user_id = v_user.id AND expires_at <= now();

    v_token := encode(gen_random_bytes(32), 'hex');

    INSERT INTO public.user_sessions (token, user_id)
    VALUES (v_token, v_user.id);

    RETURN jsonb_build_object(
        'user_id', v_user.id,
        'username', v_user.username,
        'token', v_token,
        'e2ee_public_key', v_user.e2ee_public_key,
        'e2ee_encrypted_private_key', v_user.e2ee_encrypted_private_key,
        'e2ee_key_salt', v_user.e2ee_key_salt
    );
END;
$$;

-- 4.4 Logout
CREATE OR REPLACE FUNCTION public.echat_logout(p_token TEXT)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid UUID;
BEGIN
    DELETE FROM public.user_sessions
    WHERE token = p_token
    RETURNING user_id INTO v_uid;

    IF v_uid IS NOT NULL THEN
        DELETE FROM public.typing_status WHERE user_id = v_uid;
        IF NOT EXISTS (
            SELECT 1 FROM public.user_sessions
            WHERE user_id = v_uid AND expires_at > now()
        ) THEN
            UPDATE public.app_users
            SET last_seen_at = now() - interval '2 minutes'
            WHERE id = v_uid;
        END IF;
    END IF;

    RETURN jsonb_build_object('ok', true);
END;
$$;

-- 4.5 Validate existing session
CREATE OR REPLACE FUNCTION public.echat_me(p_token TEXT)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid  UUID;
    v_name TEXT;
    v_pub  TEXT;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    SELECT username, e2ee_public_key INTO v_name, v_pub
    FROM public.app_users
    WHERE id = v_uid;

    RETURN jsonb_build_object(
        'user_id', v_uid,
        'username', v_name,
        'e2ee_public_key', v_pub
    );
END;
$$;

-- 4.5b Store User's E2EE Keypair (X25519 public key + password-encrypted private key)
CREATE OR REPLACE FUNCTION public.echat_set_e2ee_keys(
    p_token TEXT,
    p_public_key TEXT,
    p_encrypted_private_key TEXT,
    p_key_salt TEXT
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid UUID;
    v_existing TEXT;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    IF p_public_key IS NULL OR length(trim(p_public_key)) < 32 OR length(p_public_key) > 128 THEN
        RAISE EXCEPTION 'Khóa công khai E2EE không hợp lệ';
    END IF;
    IF p_encrypted_private_key IS NULL OR length(trim(p_encrypted_private_key)) < 40 OR length(p_encrypted_private_key) > 512 THEN
        RAISE EXCEPTION 'Khóa bí mật mã hóa E2EE không hợp lệ';
    END IF;
    IF p_key_salt IS NULL OR length(trim(p_key_salt)) < 16 OR length(p_key_salt) > 128 THEN
        RAISE EXCEPTION 'Muối khóa E2EE không hợp lệ';
    END IF;

    SELECT e2ee_public_key INTO v_existing
    FROM public.app_users
    WHERE id = v_uid
    FOR UPDATE;

    -- Only set if user does not already have a keypair (prevents accidental overwrite)
    IF v_existing IS NULL OR length(trim(v_existing)) = 0 THEN
        UPDATE public.app_users
        SET e2ee_public_key = trim(p_public_key),
            e2ee_encrypted_private_key = trim(p_encrypted_private_key),
            e2ee_key_salt = trim(p_key_salt)
        WHERE id = v_uid;
    END IF;

    RETURN jsonb_build_object('ok', true);
END;
$$;

-- 4.6 Search users
CREATE OR REPLACE FUNCTION public.echat_search_users(p_token TEXT, p_query TEXT DEFAULT '')
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid    UUID;
    v_query  TEXT := trim(COALESCE(p_query, ''));
    v_result JSONB;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    SELECT COALESCE(jsonb_agg(row_data), '[]'::jsonb) INTO v_result
    FROM (
        SELECT jsonb_build_object(
            'user_id', u.id,
            'username', u.username,
            'is_online', (u.last_seen_at > now() - interval '60 seconds'),
            'friendship_id', f.id,
            'relation', CASE
                WHEN f.id IS NULL THEN 'none'
                WHEN f.status = 'accepted' THEN 'friends'
                WHEN f.requester_id = v_uid THEN 'outgoing'
                ELSE 'incoming'
            END
        ) AS row_data
        FROM public.app_users u
        LEFT JOIN public.friendships f
            ON LEAST(f.requester_id, f.addressee_id) = LEAST(v_uid, u.id)
           AND GREATEST(f.requester_id, f.addressee_id) = GREATEST(v_uid, u.id)
        WHERE u.id <> v_uid
          AND (v_query = '' OR u.username ILIKE '%' || v_query || '%')
        ORDER BY
            (u.last_seen_at > now() - interval '60 seconds') DESC,
            u.username ASC
        LIMIT 30
    ) sub;

    RETURN v_result;
END;
$$;

-- 4.7 Send Friend Request (auto-accepts if target already sent you one)
CREATE OR REPLACE FUNCTION public.echat_send_friend_request(p_token TEXT, p_target_user_id UUID)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid      UUID;
    v_existing RECORD;
    v_new_id   UUID;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    PERFORM public._echat_consume_rate_limit(
        'freq:' || v_uid::text,
        15,
        300,
        'Bạn gửi lời mời kết bạn quá nhanh'
    );

    IF p_target_user_id IS NULL OR p_target_user_id = v_uid THEN
        RAISE EXCEPTION 'Cannot add yourself as a friend';
    END IF;

    IF NOT EXISTS (SELECT 1 FROM public.app_users WHERE id = p_target_user_id) THEN
        RAISE EXCEPTION 'Target user not found';
    END IF;

    SELECT * INTO v_existing
    FROM public.friendships
    WHERE LEAST(requester_id, addressee_id) = LEAST(v_uid, p_target_user_id)
      AND GREATEST(requester_id, addressee_id) = GREATEST(v_uid, p_target_user_id);

    IF FOUND THEN
        IF v_existing.status = 'accepted' THEN
            RETURN jsonb_build_object('status', 'already_friends', 'friendship_id', v_existing.id);
        ELSIF v_existing.requester_id = v_uid THEN
            RETURN jsonb_build_object('status', 'pending', 'friendship_id', v_existing.id);
        ELSE
            -- They already requested us: accept immediately!
            UPDATE public.friendships
            SET status = 'accepted', updated_at = now()
            WHERE id = v_existing.id;
            RETURN jsonb_build_object('status', 'accepted', 'friendship_id', v_existing.id);
        END IF;
    END IF;

    INSERT INTO public.friendships (requester_id, addressee_id, status)
    VALUES (v_uid, p_target_user_id, 'pending')
    RETURNING id INTO v_new_id;

    RETURN jsonb_build_object('status', 'pending', 'friendship_id', v_new_id);
END;
$$;

-- 4.8 Respond to Friend Request (accept, decline, or cancel outgoing)
CREATE OR REPLACE FUNCTION public.echat_respond_friend_request(
    p_token TEXT,
    p_friendship_id UUID,
    p_accept BOOLEAN
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid UUID;
    v_row RECORD;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    SELECT * INTO v_row
    FROM public.friendships
    WHERE id = p_friendship_id
      AND status = 'pending';

    IF NOT FOUND THEN
        RAISE EXCEPTION 'Friend request not found';
    END IF;

    IF p_accept THEN
        IF v_row.addressee_id <> v_uid THEN
            RAISE EXCEPTION 'Only the recipient can accept a friend request';
        END IF;

        UPDATE public.friendships
        SET status = 'accepted', updated_at = now()
        WHERE id = p_friendship_id;

        RETURN jsonb_build_object('status', 'accepted');
    ELSE
        IF v_row.addressee_id <> v_uid AND v_row.requester_id <> v_uid THEN
            RAISE EXCEPTION 'Not authorized to modify this friend request';
        END IF;

        DELETE FROM public.friendships WHERE id = p_friendship_id;
        RETURN jsonb_build_object('status', 'removed');
    END IF;
END;
$$;

-- 4.9 Remove Friend
CREATE OR REPLACE FUNCTION public.echat_remove_friend(p_token TEXT, p_friend_id UUID)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid UUID;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    DELETE FROM public.friendships
    WHERE LEAST(requester_id, addressee_id) = LEAST(v_uid, p_friend_id)
      AND GREATEST(requester_id, addressee_id) = GREATEST(v_uid, p_friend_id);

    RETURN jsonb_build_object('ok', true);
END;
$$;

-- 4.10 Overview (Heartbeat + Friends + Pending Requests + Community Rooms)
CREATE OR REPLACE FUNCTION public.echat_get_overview(p_token TEXT)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid      UUID;
    v_friends  JSONB;
    v_incoming JSONB;
    v_outgoing JSONB;
    v_rooms         JSONB;
    v_private_rooms JSONB;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    SELECT COALESCE(jsonb_agg(friend_row), '[]'::jsonb) INTO v_friends
    FROM (
        SELECT jsonb_build_object(
            'user_id', u.id,
            'username', u.username,
            'is_online', (u.last_seen_at > now() - interval '60 seconds'),
            'last_seen_at', u.last_seen_at,
            'unread_count', COALESCE(unread.cnt, 0),
            'last_message', last_msg.content,
            'last_message_at', last_msg.created_at,
            'public_key', u.e2ee_public_key,
            'peer_last_read_id', COALESCE((
                SELECT max(m2.id)
                FROM public.messages m2
                WHERE m2.sender_id = v_uid
                  AND m2.receiver_id = u.id
                  AND m2.read_at IS NOT NULL
            ), 0),
            'is_typing', EXISTS (
                SELECT 1
                FROM public.typing_status ts
                WHERE ts.user_id = u.id
                  AND ts.dm_peer_id = v_uid
                  AND ts.updated_at > now() - interval '5 seconds'
            ),
            'chat_rev', COALESCE((
                SELECT cr.rev
                FROM public.conversation_revisions cr
                WHERE cr.conv_key = 'dm:' || LEAST(v_uid, u.id)::text || ':' || GREATEST(v_uid, u.id)::text
            ), 0)
        ) AS friend_row
        FROM public.friendships f
        JOIN public.app_users u
            ON u.id = CASE WHEN f.requester_id = v_uid THEN f.addressee_id ELSE f.requester_id END
        LEFT JOIN LATERAL (
            SELECT count(*)::int AS cnt
            FROM public.messages m
            WHERE m.sender_id = u.id
              AND m.receiver_id = v_uid
              AND m.read_at IS NULL
              AND NOT EXISTS (
                  SELECT 1 FROM public.message_hidden mh
                  WHERE mh.user_id = v_uid AND mh.message_id = m.id
              )
        ) unread ON true
        LEFT JOIN LATERAL (
            SELECT
                CASE WHEN COALESCE(m.is_recalled, false) THEN 'Tin nhắn này đã bị thu hồi' ELSE m.content END AS content,
                m.created_at
            FROM public.messages m
            WHERE LEAST(m.sender_id, m.receiver_id) = LEAST(v_uid, u.id)
              AND GREATEST(m.sender_id, m.receiver_id) = GREATEST(v_uid, u.id)
              AND NOT EXISTS (
                  SELECT 1 FROM public.message_hidden mh
                  WHERE mh.user_id = v_uid AND mh.message_id = m.id
              )
            ORDER BY m.id DESC
            LIMIT 1
        ) last_msg ON true
        WHERE f.status = 'accepted'
          AND (f.requester_id = v_uid OR f.addressee_id = v_uid)
        ORDER BY
            COALESCE(last_msg.created_at, f.updated_at) DESC,
            u.username ASC
    ) sub;

    SELECT COALESCE(jsonb_agg(req_row), '[]'::jsonb) INTO v_incoming
    FROM (
        SELECT jsonb_build_object(
            'friendship_id', f.id,
            'user_id', u.id,
            'username', u.username,
            'created_at', f.created_at
        ) AS req_row
        FROM public.friendships f
        JOIN public.app_users u ON u.id = f.requester_id
        WHERE f.addressee_id = v_uid
          AND f.status = 'pending'
        ORDER BY f.created_at DESC
    ) sub;

    SELECT COALESCE(jsonb_agg(req_row), '[]'::jsonb) INTO v_outgoing
    FROM (
        SELECT jsonb_build_object(
            'friendship_id', f.id,
            'user_id', u.id,
            'username', u.username,
            'created_at', f.created_at
        ) AS req_row
        FROM public.friendships f
        JOIN public.app_users u ON u.id = f.addressee_id
        WHERE f.requester_id = v_uid
          AND f.status = 'pending'
        ORDER BY f.created_at DESC
    ) sub;

    SELECT COALESCE(jsonb_agg(room_row), '[]'::jsonb) INTO v_rooms
    FROM (
        SELECT jsonb_build_object(
            'id', r.id,
            'name', r.name,
            'description', r.description,
            'max_members', r.max_members,
            'member_count', COALESCE(stats.member_count, 0),
            'online_count', COALESCE(stats.online_count, 0),
            'is_joined', (my_mem.user_id IS NOT NULL),
            'is_private', COALESCE(r.is_private, false),
            'invite_code', r.invite_code,
            'is_owner', COALESCE(r.owner_id = v_uid, false),
            'is_muted', COALESCE(my_mem.is_muted, false),
            'announcement', COALESCE(r.announcement, ''),
            'unread_count', CASE
                WHEN my_mem.user_id IS NULL THEN 0
                ELSE COALESCE(unread.cnt, 0)
            END,
            'last_message', last_msg.content,
            'last_sender', last_msg.sender_username,
            'last_message_at', last_msg.created_at,
            'room_key_seed', CASE WHEN my_mem.user_id IS NOT NULL THEN r.room_key_seed ELSE NULL END,
            'peer_last_read_id', CASE
                WHEN my_mem.user_id IS NULL THEN 0
                ELSE COALESCE((
                    SELECT max(rm2.last_read_message_id)
                    FROM public.room_members rm2
                    WHERE rm2.room_id = r.id AND rm2.user_id <> v_uid
                ), 0)
            END,
            'typing_users', CASE
                WHEN my_mem.user_id IS NULL THEN '[]'::jsonb
                ELSE COALESCE((
                    SELECT jsonb_agg(u2.username ORDER BY ts.updated_at DESC)
                    FROM public.typing_status ts
                    JOIN public.app_users u2 ON u2.id = ts.user_id
                    WHERE ts.room_id = r.id
                      AND ts.user_id <> v_uid
                      AND ts.updated_at > now() - interval '5 seconds'
                ), '[]'::jsonb)
            END,
            'chat_rev', COALESCE((
                SELECT cr.rev
                FROM public.conversation_revisions cr
                WHERE cr.conv_key = 'room:' || r.id::text
            ), 0)
        ) AS room_row
        FROM public.community_rooms r
        LEFT JOIN public.room_members my_mem
            ON my_mem.room_id = r.id AND my_mem.user_id = v_uid
        LEFT JOIN LATERAL (
            SELECT
                count(*)::int AS member_count,
                count(*) FILTER (WHERE u.last_seen_at > now() - interval '60 seconds')::int AS online_count
            FROM public.room_members rm
            JOIN public.app_users u ON u.id = rm.user_id
            WHERE rm.room_id = r.id
        ) stats ON true
        LEFT JOIN LATERAL (
            SELECT count(*)::int AS cnt
            FROM public.room_messages m
            WHERE m.room_id = r.id
              AND m.id > COALESCE(my_mem.last_read_message_id, 0)
              AND m.sender_id <> v_uid
              AND NOT EXISTS (
                  SELECT 1 FROM public.room_message_hidden rmh
                  WHERE rmh.user_id = v_uid AND rmh.message_id = m.id
              )
        ) unread ON my_mem.user_id IS NOT NULL
        LEFT JOIN LATERAL (
            SELECT
                CASE WHEN COALESCE(m.is_recalled, false) THEN 'Tin nhắn này đã bị thu hồi' ELSE m.content END AS content,
                m.created_at,
                u.username AS sender_username
            FROM public.room_messages m
            JOIN public.app_users u ON u.id = m.sender_id
            WHERE m.room_id = r.id
              AND NOT EXISTS (
                  SELECT 1 FROM public.room_message_hidden rmh
                  WHERE rmh.user_id = v_uid AND rmh.message_id = m.id
              )
            ORDER BY m.id DESC
            LIMIT 1
        ) last_msg ON true
        WHERE r.is_private = false
        ORDER BY r.id ASC
    ) sub;

    SELECT COALESCE(jsonb_agg(room_row), '[]'::jsonb) INTO v_private_rooms
    FROM (
        SELECT jsonb_build_object(
            'id', r.id,
            'name', r.name,
            'description', r.description,
            'max_members', r.max_members,
            'member_count', COALESCE(stats.member_count, 0),
            'online_count', COALESCE(stats.online_count, 0),
            'is_joined', true,
            'is_private', true,
            'invite_code', r.invite_code,
            'is_owner', COALESCE(r.owner_id = v_uid, false),
            'is_muted', COALESCE(my_mem.is_muted, false),
            'announcement', COALESCE(r.announcement, ''),
            'unread_count', COALESCE(unread.cnt, 0),
            'last_message', last_msg.content,
            'last_sender', last_msg.sender_username,
            'last_message_at', last_msg.created_at,
            'room_key_seed', r.room_key_seed,
            'peer_last_read_id', COALESCE((
                SELECT max(rm2.last_read_message_id)
                FROM public.room_members rm2
                WHERE rm2.room_id = r.id AND rm2.user_id <> v_uid
            ), 0),
            'typing_users', COALESCE((
                SELECT jsonb_agg(u2.username ORDER BY ts.updated_at DESC)
                FROM public.typing_status ts
                JOIN public.app_users u2 ON u2.id = ts.user_id
                WHERE ts.room_id = r.id
                  AND ts.user_id <> v_uid
                  AND ts.updated_at > now() - interval '5 seconds'
            ), '[]'::jsonb),
            'chat_rev', COALESCE((
                SELECT cr.rev
                FROM public.conversation_revisions cr
                WHERE cr.conv_key = 'room:' || r.id::text
            ), 0)
        ) AS room_row
        FROM public.room_members my_mem
        JOIN public.community_rooms r ON r.id = my_mem.room_id
        LEFT JOIN LATERAL (
            SELECT
                count(*)::int AS member_count,
                count(*) FILTER (WHERE u.last_seen_at > now() - interval '60 seconds')::int AS online_count
            FROM public.room_members rm
            JOIN public.app_users u ON u.id = rm.user_id
            WHERE rm.room_id = r.id
        ) stats ON true
        LEFT JOIN LATERAL (
            SELECT count(*)::int AS cnt
            FROM public.room_messages m
            WHERE m.room_id = r.id
              AND m.id > my_mem.last_read_message_id
              AND m.sender_id <> v_uid
              AND NOT EXISTS (
                  SELECT 1 FROM public.room_message_hidden rmh
                  WHERE rmh.user_id = v_uid AND rmh.message_id = m.id
              )
        ) unread ON true
        LEFT JOIN LATERAL (
            SELECT
                CASE WHEN COALESCE(m.is_recalled, false) THEN 'Tin nhắn này đã bị thu hồi' ELSE m.content END AS content,
                m.created_at,
                u.username AS sender_username
            FROM public.room_messages m
            JOIN public.app_users u ON u.id = m.sender_id
            WHERE m.room_id = r.id
              AND NOT EXISTS (
                  SELECT 1 FROM public.room_message_hidden rmh
                  WHERE rmh.user_id = v_uid AND rmh.message_id = m.id
              )
            ORDER BY m.id DESC
            LIMIT 1
        ) last_msg ON true
        WHERE my_mem.user_id = v_uid
          AND r.is_private = true
        ORDER BY COALESCE(last_msg.created_at, my_mem.joined_at) DESC, r.id DESC
    ) sub;

    RETURN jsonb_build_object(
        'friends', v_friends,
        'incoming_requests', v_incoming,
        'outgoing_requests', v_outgoing,
        'rooms', v_rooms,
        'private_rooms', v_private_rooms
    );
END;
$$;

-- 4.11 Get Messages (supports live incremental p_after_id AND infinite-scroll p_before_id)
DROP FUNCTION IF EXISTS public.echat_get_messages(TEXT, UUID, BIGINT, INT);
CREATE OR REPLACE FUNCTION public.echat_get_messages(
    p_token TEXT,
    p_friend_id UUID,
    p_after_id BIGINT DEFAULT 0,
    p_limit INT DEFAULT 60,
    p_before_id BIGINT DEFAULT 0
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid      UUID;
    v_limit    INT := LEAST(GREATEST(COALESCE(p_limit, 60), 1), 200);
    v_messages JSONB;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    IF NOT EXISTS (
        SELECT 1 FROM public.friendships f
        WHERE f.status = 'accepted'
          AND LEAST(f.requester_id, f.addressee_id) = LEAST(v_uid, p_friend_id)
          AND GREATEST(f.requester_id, f.addressee_id) = GREATEST(v_uid, p_friend_id)
    ) THEN
        RAISE EXCEPTION 'You can only view messages with accepted friends';
    END IF;

    -- Mark incoming messages as read only on initial/live fetches (not historical scrollback)
    IF COALESCE(p_before_id, 0) <= 0 THEN
        UPDATE public.messages
        SET read_at = now()
        WHERE sender_id = p_friend_id
          AND receiver_id = v_uid
          AND read_at IS NULL;
    END IF;

    IF COALESCE(p_before_id, 0) > 0 THEN
        SELECT COALESCE(jsonb_agg(msg_row ORDER BY id ASC), '[]'::jsonb) INTO v_messages
        FROM (
            SELECT
                m.id,
                jsonb_build_object(
                    'id', m.id,
                    'sender_id', m.sender_id,
                    'receiver_id', m.receiver_id,
                    'content', CASE WHEN COALESCE(m.is_recalled, false) THEN '' ELSE m.content END,
                    'created_at', m.created_at,
                    'read_at', m.read_at,
                    'edited_at', m.edited_at,
                    'is_recalled', COALESCE(m.is_recalled, false),
                    'reply_to_id', m.reply_to_id,
                    'reply_to_sender_id', pm.sender_id,
                    'reply_to_sender_username', pu.username,
                    'reply_to_content', CASE WHEN COALESCE(pm.is_recalled, false) THEN '' ELSE pm.content END,
                    'reply_to_recalled', COALESCE(pm.is_recalled, false),
                    'reply_to_has_attachments', (pm.id IS NOT NULL AND EXISTS (
                        SELECT 1 FROM public.chat_attachments pa WHERE pa.dm_message_id = pm.id
                    )),
                    'attachments', COALESCE((
                        SELECT jsonb_agg(jsonb_build_object(
                            'id', a.id,
                            'kind', COALESCE(a.kind, 'image'),
                            'filename', a.filename,
                            'mime_type', a.mime_type,
                            'width', a.width,
                            'height', a.height,
                            'original_size', a.original_size,
                            'thumb_size', a.thumb_size,
                            'total_chunks', a.total_chunks,
                            'storage_bucket', a.storage_bucket,
                            'storage_path', a.storage_path
                        ) ORDER BY a.sort_order ASC)
                        FROM public.chat_attachments a
                        WHERE a.dm_message_id = m.id
                    ), '[]'::jsonb)
                ) AS msg_row
            FROM public.messages m
            LEFT JOIN public.messages pm ON pm.id = m.reply_to_id
            LEFT JOIN public.app_users pu ON pu.id = pm.sender_id
            WHERE LEAST(m.sender_id, m.receiver_id) = LEAST(v_uid, p_friend_id)
              AND GREATEST(m.sender_id, m.receiver_id) = GREATEST(v_uid, p_friend_id)
              AND NOT EXISTS (
                  SELECT 1 FROM public.message_hidden mh
                  WHERE mh.user_id = v_uid AND mh.message_id = m.id
              )
              AND m.id < p_before_id
            ORDER BY m.id DESC
            LIMIT v_limit
        ) sub;
    ELSIF COALESCE(p_after_id, 0) > 0 THEN
        SELECT COALESCE(jsonb_agg(msg_row ORDER BY id ASC), '[]'::jsonb) INTO v_messages
        FROM (
            SELECT
                m.id,
                jsonb_build_object(
                    'id', m.id,
                    'sender_id', m.sender_id,
                    'receiver_id', m.receiver_id,
                    'content', CASE WHEN COALESCE(m.is_recalled, false) THEN '' ELSE m.content END,
                    'created_at', m.created_at,
                    'read_at', m.read_at,
                    'edited_at', m.edited_at,
                    'is_recalled', COALESCE(m.is_recalled, false),
                    'reply_to_id', m.reply_to_id,
                    'reply_to_sender_id', pm.sender_id,
                    'reply_to_sender_username', pu.username,
                    'reply_to_content', CASE WHEN COALESCE(pm.is_recalled, false) THEN '' ELSE pm.content END,
                    'reply_to_recalled', COALESCE(pm.is_recalled, false),
                    'reply_to_has_attachments', (pm.id IS NOT NULL AND EXISTS (
                        SELECT 1 FROM public.chat_attachments pa WHERE pa.dm_message_id = pm.id
                    )),
                    'attachments', COALESCE((
                        SELECT jsonb_agg(jsonb_build_object(
                            'id', a.id,
                            'kind', COALESCE(a.kind, 'image'),
                            'filename', a.filename,
                            'mime_type', a.mime_type,
                            'width', a.width,
                            'height', a.height,
                            'original_size', a.original_size,
                            'thumb_size', a.thumb_size,
                            'total_chunks', a.total_chunks,
                            'storage_bucket', a.storage_bucket,
                            'storage_path', a.storage_path
                        ) ORDER BY a.sort_order ASC)
                        FROM public.chat_attachments a
                        WHERE a.dm_message_id = m.id
                    ), '[]'::jsonb)
                ) AS msg_row
            FROM public.messages m
            LEFT JOIN public.messages pm ON pm.id = m.reply_to_id
            LEFT JOIN public.app_users pu ON pu.id = pm.sender_id
            WHERE LEAST(m.sender_id, m.receiver_id) = LEAST(v_uid, p_friend_id)
              AND GREATEST(m.sender_id, m.receiver_id) = GREATEST(v_uid, p_friend_id)
              AND NOT EXISTS (
                  SELECT 1 FROM public.message_hidden mh
                  WHERE mh.user_id = v_uid AND mh.message_id = m.id
              )
              AND m.id > p_after_id
            ORDER BY m.id ASC
            LIMIT v_limit
        ) sub;
    ELSE
        SELECT COALESCE(jsonb_agg(msg_row ORDER BY id ASC), '[]'::jsonb) INTO v_messages
        FROM (
            SELECT
                m.id,
                jsonb_build_object(
                    'id', m.id,
                    'sender_id', m.sender_id,
                    'receiver_id', m.receiver_id,
                    'content', CASE WHEN COALESCE(m.is_recalled, false) THEN '' ELSE m.content END,
                    'created_at', m.created_at,
                    'read_at', m.read_at,
                    'edited_at', m.edited_at,
                    'is_recalled', COALESCE(m.is_recalled, false),
                    'reply_to_id', m.reply_to_id,
                    'reply_to_sender_id', pm.sender_id,
                    'reply_to_sender_username', pu.username,
                    'reply_to_content', CASE WHEN COALESCE(pm.is_recalled, false) THEN '' ELSE pm.content END,
                    'reply_to_recalled', COALESCE(pm.is_recalled, false),
                    'reply_to_has_attachments', (pm.id IS NOT NULL AND EXISTS (
                        SELECT 1 FROM public.chat_attachments pa WHERE pa.dm_message_id = pm.id
                    )),
                    'attachments', COALESCE((
                        SELECT jsonb_agg(jsonb_build_object(
                            'id', a.id,
                            'kind', COALESCE(a.kind, 'image'),
                            'filename', a.filename,
                            'mime_type', a.mime_type,
                            'width', a.width,
                            'height', a.height,
                            'original_size', a.original_size,
                            'thumb_size', a.thumb_size,
                            'total_chunks', a.total_chunks,
                            'storage_bucket', a.storage_bucket,
                            'storage_path', a.storage_path
                        ) ORDER BY a.sort_order ASC)
                        FROM public.chat_attachments a
                        WHERE a.dm_message_id = m.id
                    ), '[]'::jsonb)
                ) AS msg_row
            FROM public.messages m
            LEFT JOIN public.messages pm ON pm.id = m.reply_to_id
            LEFT JOIN public.app_users pu ON pu.id = pm.sender_id
            WHERE LEAST(m.sender_id, m.receiver_id) = LEAST(v_uid, p_friend_id)
              AND GREATEST(m.sender_id, m.receiver_id) = GREATEST(v_uid, p_friend_id)
              AND NOT EXISTS (
                  SELECT 1 FROM public.message_hidden mh
                  WHERE mh.user_id = v_uid AND mh.message_id = m.id
              )
            ORDER BY m.id DESC
            LIMIT v_limit
        ) sub;
    END IF;

    RETURN v_messages;
END;
$$;

-- 4.12 Send Message (supports 0..9 attachments + optional reply/quote)
DROP FUNCTION IF EXISTS public.echat_send_message(TEXT, UUID, TEXT);
DROP FUNCTION IF EXISTS public.echat_send_message(TEXT, UUID, TEXT, UUID[]);
CREATE OR REPLACE FUNCTION public.echat_send_message(
    p_token TEXT,
    p_friend_id UUID,
    p_content TEXT,
    p_attachment_ids UUID[] DEFAULT NULL,
    p_reply_to_id BIGINT DEFAULT NULL
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid         UUID;
    v_content     TEXT := trim(COALESCE(p_content, ''));
    v_att_ids     UUID[] := COALESCE(p_attachment_ids, ARRAY[]::UUID[]);
    v_att_count   INT := COALESCE(array_length(v_att_ids, 1), 0);
    v_valid_count        INT;
    v_reply_id           BIGINT := NULL;
    v_parent_sender_id   UUID := NULL;
    v_parent_sender_name TEXT := NULL;
    v_parent_content     TEXT := NULL;
    v_parent_att         BOOLEAN := false;
    v_msg                RECORD;
    v_attachments        JSONB;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    PERFORM public._echat_consume_rate_limit(
        'dm:' || v_uid::text,
        12,
        10,
        'Bạn gửi tin nhắn quá nhanh, hãy chậm lại'
    );

    IF v_att_count > 9 THEN
        RAISE EXCEPTION 'Chỉ có thể gửi tối đa 9 ảnh mỗi lần';
    END IF;

    IF (char_length(v_content) = 0 AND v_att_count = 0) OR char_length(v_content) > 8000 THEN
        RAISE EXCEPTION 'Message must have text (1-8000 chars) or attachments';
    END IF;

    IF NOT EXISTS (
        SELECT 1 FROM public.friendships f
        WHERE f.status = 'accepted'
          AND LEAST(f.requester_id, f.addressee_id) = LEAST(v_uid, p_friend_id)
          AND GREATEST(f.requester_id, f.addressee_id) = GREATEST(v_uid, p_friend_id)
    ) THEN
        RAISE EXCEPTION 'You can only send messages to accepted friends';
    END IF;

    IF p_reply_to_id IS NOT NULL THEN
        SELECT pm.id, pm.sender_id, pu.username, pm.content
        INTO v_reply_id, v_parent_sender_id, v_parent_sender_name, v_parent_content
        FROM public.messages pm
        JOIN public.app_users pu ON pu.id = pm.sender_id
        WHERE pm.id = p_reply_to_id
          AND LEAST(pm.sender_id, pm.receiver_id) = LEAST(v_uid, p_friend_id)
          AND GREATEST(pm.sender_id, pm.receiver_id) = GREATEST(v_uid, p_friend_id);
        IF FOUND THEN
            v_parent_att := EXISTS (
                SELECT 1 FROM public.chat_attachments pa WHERE pa.dm_message_id = v_reply_id
            );
        ELSE
            v_reply_id := NULL;
            v_parent_sender_id := NULL;
            v_parent_sender_name := NULL;
            v_parent_content := NULL;
        END IF;
    END IF;

    IF v_att_count > 0 THEN
        SELECT count(*)::int INTO v_valid_count
        FROM public.chat_attachments
        WHERE id = ANY(v_att_ids)
          AND uploader_id = v_uid
          AND is_complete = true
          AND dm_message_id IS NULL
          AND room_message_id IS NULL
          AND social_post_id IS NULL;

        IF v_valid_count <> v_att_count THEN
            RAISE EXCEPTION 'Một hoặc nhiều ảnh chưa tải lên xong hoặc không hợp lệ';
        END IF;
    END IF;

    INSERT INTO public.messages (sender_id, receiver_id, content, reply_to_id)
    VALUES (v_uid, p_friend_id, v_content, v_reply_id)
    RETURNING * INTO v_msg;

    DELETE FROM public.typing_status WHERE user_id = v_uid;

    IF v_att_count > 0 THEN
        UPDATE public.chat_attachments a
        SET dm_message_id = v_msg.id,
            sort_order = ord.idx - 1
        FROM unnest(v_att_ids) WITH ORDINALITY AS ord(att_id, idx)
        WHERE a.id = ord.att_id;
    END IF;

    SELECT COALESCE(jsonb_agg(jsonb_build_object(
        'id', a.id,
        'kind', COALESCE(a.kind, 'image'),
        'filename', a.filename,
        'mime_type', a.mime_type,
        'width', a.width,
        'height', a.height,
        'original_size', a.original_size,
        'thumb_size', a.thumb_size,
        'total_chunks', a.total_chunks,
        'storage_bucket', a.storage_bucket,
        'storage_path', a.storage_path
    ) ORDER BY a.sort_order ASC), '[]'::jsonb)
    INTO v_attachments
    FROM public.chat_attachments a
    WHERE a.dm_message_id = v_msg.id;

    RETURN jsonb_build_object(
        'id', v_msg.id,
        'sender_id', v_msg.sender_id,
        'receiver_id', v_msg.receiver_id,
        'content', v_msg.content,
        'created_at', v_msg.created_at,
        'read_at', v_msg.read_at,
        'reply_to_id', v_msg.reply_to_id,
        'reply_to_sender_id', v_parent_sender_id,
        'reply_to_sender_username', v_parent_sender_name,
        'reply_to_content', v_parent_content,
        'reply_to_has_attachments', v_parent_att,
        'attachments', v_attachments
    );
END;
$$;

-- 4.13 Join Community Room (concurrency-safe max 500 members cap)
CREATE OR REPLACE FUNCTION public.echat_join_room(p_token TEXT, p_room_id INT)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid        UUID;
    v_room       RECORD;
    v_count      INT;
    v_latest_msg BIGINT;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    PERFORM public._echat_consume_rate_limit(
        'join:' || v_uid::text,
        15,
        300,
        'Bạn thao tác vào phòng quá nhanh'
    );

    -- Lock room row to enforce max_members atomically under concurrent joins
    SELECT id, name, max_members, is_private, room_key_seed INTO v_room
    FROM public.community_rooms
    WHERE id = p_room_id
    FOR UPDATE;

    IF NOT FOUND THEN
        RAISE EXCEPTION 'Community server not found';
    END IF;

    IF v_room.is_private THEN
        RAISE EXCEPTION 'Phòng riêng cần tham gia bằng mã mời 6 ký tự';
    END IF;

    IF EXISTS (
        SELECT 1 FROM public.room_members
        WHERE room_id = p_room_id AND user_id = v_uid
    ) THEN
        SELECT count(*)::int INTO v_count
        FROM public.room_members
        WHERE room_id = p_room_id;

        RETURN jsonb_build_object(
            'status', 'already_joined',
            'room_id', v_room.id,
            'member_count', v_count,
            'max_members', v_room.max_members,
            'room_key_seed', v_room.room_key_seed
        );
    END IF;

    SELECT count(*)::int INTO v_count
    FROM public.room_members
    WHERE room_id = p_room_id;

    IF v_count >= v_room.max_members THEN
        RAISE EXCEPTION '% đã đầy (%/% thành viên)', v_room.name, v_count, v_room.max_members;
    END IF;

    SELECT COALESCE(max(id), 0) INTO v_latest_msg
    FROM public.room_messages
    WHERE room_id = p_room_id;

    INSERT INTO public.room_members (room_id, user_id, last_read_message_id)
    VALUES (p_room_id, v_uid, v_latest_msg);

    RETURN jsonb_build_object(
        'status', 'joined',
        'room_id', v_room.id,
        'member_count', v_count + 1,
        'max_members', v_room.max_members,
        'room_key_seed', v_room.room_key_seed
    );
END;
$$;

-- 4.14 Leave Community or Private Room (frees member slot; transfers ownership or cleans up empty private room)
CREATE OR REPLACE FUNCTION public.echat_leave_room(p_token TEXT, p_room_id INT)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid        UUID;
    v_room       RECORD;
    v_next_owner UUID;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    SELECT id, is_private, owner_id INTO v_room
    FROM public.community_rooms
    WHERE id = p_room_id
    FOR UPDATE;

    DELETE FROM public.room_members
    WHERE room_id = p_room_id AND user_id = v_uid;

    IF FOUND AND v_room.is_private AND v_room.owner_id = v_uid THEN
        SELECT user_id INTO v_next_owner
        FROM public.room_members
        WHERE room_id = p_room_id
        ORDER BY joined_at ASC
        LIMIT 1;

        IF v_next_owner IS NULL THEN
            DELETE FROM public.community_rooms WHERE id = p_room_id;
        ELSE
            UPDATE public.community_rooms
            SET owner_id = v_next_owner
            WHERE id = p_room_id;
        END IF;
    END IF;

    RETURN jsonb_build_object('ok', true, 'room_id', p_room_id);
END;
$$;

-- 4.15 Get Community Room Messages (supports live p_after_id AND infinite-scroll p_before_id)
DROP FUNCTION IF EXISTS public.echat_get_room_messages(TEXT, INT, BIGINT, INT);
CREATE OR REPLACE FUNCTION public.echat_get_room_messages(
    p_token TEXT,
    p_room_id INT,
    p_after_id BIGINT DEFAULT 0,
    p_limit INT DEFAULT 60,
    p_before_id BIGINT DEFAULT 0
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid      UUID;
    v_limit    INT := LEAST(GREATEST(COALESCE(p_limit, 60), 1), 200);
    v_messages JSONB;
    v_max_id   BIGINT;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    IF NOT EXISTS (
        SELECT 1 FROM public.room_members
        WHERE room_id = p_room_id AND user_id = v_uid
    ) THEN
        RAISE EXCEPTION 'Bạn cần tham gia máy chủ này để xem tin nhắn';
    END IF;

    IF COALESCE(p_before_id, 0) > 0 THEN
        SELECT
            COALESCE(jsonb_agg(msg_row ORDER BY id ASC), '[]'::jsonb)
        INTO v_messages
        FROM (
            SELECT
                m.id,
                jsonb_build_object(
                    'id', m.id,
                    'room_id', m.room_id,
                    'sender_id', m.sender_id,
                    'sender_username', u.username,
                    'content', CASE WHEN COALESCE(m.is_recalled, false) THEN '' ELSE m.content END,
                    'created_at', m.created_at,
                    'edited_at', m.edited_at,
                    'is_recalled', COALESCE(m.is_recalled, false),
                    'reply_to_id', m.reply_to_id,
                    'reply_to_sender_id', pm.sender_id,
                    'reply_to_sender_username', pu.username,
                    'reply_to_content', CASE WHEN COALESCE(pm.is_recalled, false) THEN '' ELSE pm.content END,
                    'reply_to_recalled', COALESCE(pm.is_recalled, false),
                    'reply_to_has_attachments', (pm.id IS NOT NULL AND EXISTS (
                        SELECT 1 FROM public.chat_attachments pa WHERE pa.room_message_id = pm.id
                    )),
                    'attachments', COALESCE((
                        SELECT jsonb_agg(jsonb_build_object(
                            'id', a.id,
                            'kind', COALESCE(a.kind, 'image'),
                            'filename', a.filename,
                            'mime_type', a.mime_type,
                            'width', a.width,
                            'height', a.height,
                            'original_size', a.original_size,
                            'thumb_size', a.thumb_size,
                            'total_chunks', a.total_chunks,
                            'storage_bucket', a.storage_bucket,
                            'storage_path', a.storage_path
                        ) ORDER BY a.sort_order ASC)
                        FROM public.chat_attachments a
                        WHERE a.room_message_id = m.id
                    ), '[]'::jsonb)
                ) AS msg_row
            FROM public.room_messages m
            JOIN public.app_users u ON u.id = m.sender_id
            LEFT JOIN public.room_messages pm ON pm.id = m.reply_to_id
            LEFT JOIN public.app_users pu ON pu.id = pm.sender_id
            WHERE m.room_id = p_room_id
              AND NOT EXISTS (
                  SELECT 1 FROM public.room_message_hidden rmh
                  WHERE rmh.user_id = v_uid AND rmh.message_id = m.id
              )
              AND m.id < p_before_id
            ORDER BY m.id DESC
            LIMIT v_limit
        ) sub;
        RETURN v_messages;
    ELSIF COALESCE(p_after_id, 0) > 0 THEN
        SELECT
            COALESCE(jsonb_agg(msg_row ORDER BY id ASC), '[]'::jsonb),
            max(id)
        INTO v_messages, v_max_id
        FROM (
            SELECT
                m.id,
                jsonb_build_object(
                    'id', m.id,
                    'room_id', m.room_id,
                    'sender_id', m.sender_id,
                    'sender_username', u.username,
                    'content', CASE WHEN COALESCE(m.is_recalled, false) THEN '' ELSE m.content END,
                    'created_at', m.created_at,
                    'edited_at', m.edited_at,
                    'is_recalled', COALESCE(m.is_recalled, false),
                    'reply_to_id', m.reply_to_id,
                    'reply_to_sender_id', pm.sender_id,
                    'reply_to_sender_username', pu.username,
                    'reply_to_content', CASE WHEN COALESCE(pm.is_recalled, false) THEN '' ELSE pm.content END,
                    'reply_to_recalled', COALESCE(pm.is_recalled, false),
                    'reply_to_has_attachments', (pm.id IS NOT NULL AND EXISTS (
                        SELECT 1 FROM public.chat_attachments pa WHERE pa.room_message_id = pm.id
                    )),
                    'attachments', COALESCE((
                        SELECT jsonb_agg(jsonb_build_object(
                            'id', a.id,
                            'kind', COALESCE(a.kind, 'image'),
                            'filename', a.filename,
                            'mime_type', a.mime_type,
                            'width', a.width,
                            'height', a.height,
                            'original_size', a.original_size,
                            'thumb_size', a.thumb_size,
                            'total_chunks', a.total_chunks,
                            'storage_bucket', a.storage_bucket,
                            'storage_path', a.storage_path
                        ) ORDER BY a.sort_order ASC)
                        FROM public.chat_attachments a
                        WHERE a.room_message_id = m.id
                    ), '[]'::jsonb)
                ) AS msg_row
            FROM public.room_messages m
            JOIN public.app_users u ON u.id = m.sender_id
            LEFT JOIN public.room_messages pm ON pm.id = m.reply_to_id
            LEFT JOIN public.app_users pu ON pu.id = pm.sender_id
            WHERE m.room_id = p_room_id
              AND NOT EXISTS (
                  SELECT 1 FROM public.room_message_hidden rmh
                  WHERE rmh.user_id = v_uid AND rmh.message_id = m.id
              )
              AND m.id > p_after_id
            ORDER BY m.id ASC
            LIMIT v_limit
        ) sub;
    ELSE
        SELECT
            COALESCE(jsonb_agg(msg_row ORDER BY id ASC), '[]'::jsonb),
            max(id)
        INTO v_messages, v_max_id
        FROM (
            SELECT
                m.id,
                jsonb_build_object(
                    'id', m.id,
                    'room_id', m.room_id,
                    'sender_id', m.sender_id,
                    'sender_username', u.username,
                    'content', CASE WHEN COALESCE(m.is_recalled, false) THEN '' ELSE m.content END,
                    'created_at', m.created_at,
                    'edited_at', m.edited_at,
                    'is_recalled', COALESCE(m.is_recalled, false),
                    'reply_to_id', m.reply_to_id,
                    'reply_to_sender_id', pm.sender_id,
                    'reply_to_sender_username', pu.username,
                    'reply_to_content', CASE WHEN COALESCE(pm.is_recalled, false) THEN '' ELSE pm.content END,
                    'reply_to_recalled', COALESCE(pm.is_recalled, false),
                    'reply_to_has_attachments', (pm.id IS NOT NULL AND EXISTS (
                        SELECT 1 FROM public.chat_attachments pa WHERE pa.room_message_id = pm.id
                    )),
                    'attachments', COALESCE((
                        SELECT jsonb_agg(jsonb_build_object(
                            'id', a.id,
                            'kind', COALESCE(a.kind, 'image'),
                            'filename', a.filename,
                            'mime_type', a.mime_type,
                            'width', a.width,
                            'height', a.height,
                            'original_size', a.original_size,
                            'thumb_size', a.thumb_size,
                            'total_chunks', a.total_chunks,
                            'storage_bucket', a.storage_bucket,
                            'storage_path', a.storage_path
                        ) ORDER BY a.sort_order ASC)
                        FROM public.chat_attachments a
                        WHERE a.room_message_id = m.id
                    ), '[]'::jsonb)
                ) AS msg_row
            FROM public.room_messages m
            JOIN public.app_users u ON u.id = m.sender_id
            LEFT JOIN public.room_messages pm ON pm.id = m.reply_to_id
            LEFT JOIN public.app_users pu ON pu.id = pm.sender_id
            WHERE m.room_id = p_room_id
              AND NOT EXISTS (
                  SELECT 1 FROM public.room_message_hidden rmh
                  WHERE rmh.user_id = v_uid AND rmh.message_id = m.id
              )
            ORDER BY m.id DESC
            LIMIT v_limit
        ) sub;
    END IF;

    IF v_max_id IS NOT NULL THEN
        UPDATE public.room_members
        SET last_read_message_id = GREATEST(last_read_message_id, v_max_id)
        WHERE room_id = p_room_id AND user_id = v_uid;
    END IF;

    RETURN v_messages;
END;
$$;

-- 4.16 Send Community or Private Room Message (supports attachments + reply/quote + mute)
DROP FUNCTION IF EXISTS public.echat_send_room_message(TEXT, INT, TEXT);
DROP FUNCTION IF EXISTS public.echat_send_room_message(TEXT, INT, TEXT, UUID[]);
CREATE OR REPLACE FUNCTION public.echat_send_room_message(
    p_token TEXT,
    p_room_id INT,
    p_content TEXT,
    p_attachment_ids UUID[] DEFAULT NULL,
    p_reply_to_id BIGINT DEFAULT NULL
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid         UUID;
    v_username    TEXT;
    v_muted       BOOLEAN;
    v_content     TEXT := trim(COALESCE(p_content, ''));
    v_att_ids     UUID[] := COALESCE(p_attachment_ids, ARRAY[]::UUID[]);
    v_att_count   INT := COALESCE(array_length(v_att_ids, 1), 0);
    v_valid_count        INT;
    v_reply_id           BIGINT := NULL;
    v_parent_sender_id   UUID := NULL;
    v_parent_sender_name TEXT := NULL;
    v_parent_content     TEXT := NULL;
    v_parent_att         BOOLEAN := false;
    v_msg                RECORD;
    v_attachments        JSONB;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    PERFORM public._echat_consume_rate_limit(
        'room_msg:' || v_uid::text,
        8,
        10,
        'Bạn nhắn quá nhanh trong phòng'
    );

    IF v_att_count > 9 THEN
        RAISE EXCEPTION 'Chỉ có thể gửi tối đa 9 ảnh mỗi lần';
    END IF;

    IF (char_length(v_content) = 0 AND v_att_count = 0) OR char_length(v_content) > 8000 THEN
        RAISE EXCEPTION 'Message must have text (1-8000 chars) or attachments';
    END IF;

    SELECT rm.is_muted INTO v_muted
    FROM public.room_members rm
    WHERE rm.room_id = p_room_id AND rm.user_id = v_uid;

    IF NOT FOUND THEN
        RAISE EXCEPTION 'Bạn cần tham gia phòng này trước khi nhắn tin';
    END IF;

    IF v_muted THEN
        RAISE EXCEPTION 'Bạn đang bị chủ phòng cấm chat (Muted) trong phòng này';
    END IF;

    IF p_reply_to_id IS NOT NULL THEN
        SELECT pm.id, pm.sender_id, pu.username, pm.content
        INTO v_reply_id, v_parent_sender_id, v_parent_sender_name, v_parent_content
        FROM public.room_messages pm
        JOIN public.app_users pu ON pu.id = pm.sender_id
        WHERE pm.id = p_reply_to_id
          AND pm.room_id = p_room_id;
        IF FOUND THEN
            v_parent_att := EXISTS (
                SELECT 1 FROM public.chat_attachments pa WHERE pa.room_message_id = v_reply_id
            );
        ELSE
            v_reply_id := NULL;
            v_parent_sender_id := NULL;
            v_parent_sender_name := NULL;
            v_parent_content := NULL;
        END IF;
    END IF;

    IF v_att_count > 0 THEN
        SELECT count(*)::int INTO v_valid_count
        FROM public.chat_attachments
        WHERE id = ANY(v_att_ids)
          AND uploader_id = v_uid
          AND is_complete = true
          AND dm_message_id IS NULL
          AND room_message_id IS NULL
          AND social_post_id IS NULL;

        IF v_valid_count <> v_att_count THEN
            RAISE EXCEPTION 'Một hoặc nhiều ảnh chưa tải lên xong hoặc không hợp lệ';
        END IF;
    END IF;

    SELECT username INTO v_username
    FROM public.app_users
    WHERE id = v_uid;

    INSERT INTO public.room_messages (room_id, sender_id, content, reply_to_id)
    VALUES (p_room_id, v_uid, v_content, v_reply_id)
    RETURNING * INTO v_msg;

    DELETE FROM public.typing_status WHERE user_id = v_uid;

    IF v_att_count > 0 THEN
        UPDATE public.chat_attachments a
        SET room_message_id = v_msg.id,
            sort_order = ord.idx - 1
        FROM unnest(v_att_ids) WITH ORDINALITY AS ord(att_id, idx)
        WHERE a.id = ord.att_id;
    END IF;

    UPDATE public.room_members
    SET last_read_message_id = GREATEST(last_read_message_id, v_msg.id)
    WHERE room_id = p_room_id AND user_id = v_uid;

    SELECT COALESCE(jsonb_agg(jsonb_build_object(
        'id', a.id,
        'kind', COALESCE(a.kind, 'image'),
        'filename', a.filename,
        'mime_type', a.mime_type,
        'width', a.width,
        'height', a.height,
        'original_size', a.original_size,
        'thumb_size', a.thumb_size,
        'total_chunks', a.total_chunks,
        'storage_bucket', a.storage_bucket,
        'storage_path', a.storage_path
    ) ORDER BY a.sort_order ASC), '[]'::jsonb)
    INTO v_attachments
    FROM public.chat_attachments a
    WHERE a.room_message_id = v_msg.id;

    RETURN jsonb_build_object(
        'id', v_msg.id,
        'room_id', v_msg.room_id,
        'sender_id', v_msg.sender_id,
        'sender_username', v_username,
        'content', v_msg.content,
        'created_at', v_msg.created_at,
        'reply_to_id', v_msg.reply_to_id,
        'reply_to_sender_id', v_parent_sender_id,
        'reply_to_sender_username', v_parent_sender_name,
        'reply_to_content', v_parent_content,
        'reply_to_has_attachments', v_parent_att,
        'attachments', v_attachments
    );
END;
$$;

-- 4.17 List Members in a Community or Private Room
CREATE OR REPLACE FUNCTION public.echat_get_room_members(
    p_token TEXT,
    p_room_id INT
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid    UUID;
    v_room   RECORD;
    v_result JSONB;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    SELECT id, is_private, owner_id INTO v_room
    FROM public.community_rooms
    WHERE id = p_room_id;

    IF NOT FOUND THEN
        RAISE EXCEPTION 'Phòng không tồn tại';
    END IF;

    IF v_room.is_private AND NOT EXISTS (
        SELECT 1 FROM public.room_members
        WHERE room_id = p_room_id AND user_id = v_uid
    ) THEN
        RAISE EXCEPTION 'Bạn không phải thành viên của phòng riêng này';
    END IF;

    SELECT COALESCE(jsonb_agg(row_data), '[]'::jsonb) INTO v_result
    FROM (
        SELECT jsonb_build_object(
            'user_id', u.id,
            'username', u.username,
            'is_online', (u.last_seen_at > now() - interval '60 seconds'),
            'is_self', (u.id = v_uid),
            'is_owner', COALESCE(u.id = v_room.owner_id, false),
            'is_muted', COALESCE(rm.is_muted, false),
            'relation', CASE
                WHEN u.id = v_uid THEN 'self'
                WHEN f.id IS NULL THEN 'none'
                WHEN f.status = 'accepted' THEN 'friends'
                WHEN f.requester_id = v_uid THEN 'outgoing'
                ELSE 'incoming'
            END,
            'joined_at', rm.joined_at
        ) AS row_data
        FROM public.room_members rm
        JOIN public.app_users u ON u.id = rm.user_id
        LEFT JOIN public.friendships f
            ON u.id <> v_uid
           AND LEAST(f.requester_id, f.addressee_id) = LEAST(v_uid, u.id)
           AND GREATEST(f.requester_id, f.addressee_id) = GREATEST(v_uid, u.id)
        WHERE rm.room_id = p_room_id
        ORDER BY
            COALESCE(u.id = v_room.owner_id, false) DESC,
            (u.last_seen_at > now() - interval '60 seconds') DESC,
            u.username ASC
        LIMIT 500
    ) sub;

    RETURN v_result;
END;
$$;

-- 4.18 Create Private Room (auto-generates unique, easy-to-read 6-char alphanumeric code)
CREATE OR REPLACE FUNCTION public.echat_create_private_room(
    p_token TEXT,
    p_name TEXT,
    p_description TEXT DEFAULT ''
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid      UUID;
    v_name     TEXT := trim(COALESCE(p_name, ''));
    v_desc     TEXT := trim(COALESCE(p_description, ''));
    v_alphabet TEXT := 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789';
    v_bytes    BYTEA;
    v_code     TEXT;
    v_room_id  INT;
    v_seed     TEXT;
    v_tries    INT := 0;
    i          INT;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    PERFORM public._echat_consume_rate_limit(
        'create_room:' || v_uid::text,
        5,
        600,
        'Bạn tạo phòng riêng quá nhiều lần liên tiếp'
    );

    IF char_length(v_name) < 2 OR char_length(v_name) > 40 THEN
        RAISE EXCEPTION 'Tên phòng phải từ 2 đến 40 ký tự';
    END IF;

    IF char_length(v_desc) > 160 THEN
        RAISE EXCEPTION 'Mô tả phòng tối đa 160 ký tự';
    END IF;

    LOOP
        v_tries := v_tries + 1;
        IF v_tries > 30 THEN
            RAISE EXCEPTION 'Không thể sinh mã phòng duy nhất, vui lòng thử lại';
        END IF;

        v_bytes := gen_random_bytes(6);
        v_code := '';
        FOR i IN 0..5 LOOP
            v_code := v_code || substr(v_alphabet, (get_byte(v_bytes, i) % length(v_alphabet)) + 1, 1);
        END LOOP;

        EXIT WHEN NOT EXISTS (
            SELECT 1 FROM public.community_rooms WHERE upper(invite_code) = v_code
        );
    END LOOP;

    v_room_id := nextval('public.private_room_id_seq')::int;

    INSERT INTO public.community_rooms (
        id, name, description, max_members, is_private, invite_code, owner_id, announcement
    ) VALUES (
        v_room_id, v_name, v_desc, 200, true, v_code, v_uid, ''
    )
    RETURNING room_key_seed INTO v_seed;

    INSERT INTO public.room_members (room_id, user_id, last_read_message_id, is_muted)
    VALUES (v_room_id, v_uid, 0, false);

    RETURN jsonb_build_object(
        'room_id', v_room_id,
        'name', v_name,
        'invite_code', v_code,
        'max_members', 200,
        'room_key_seed', v_seed
    );
END;
$$;

-- 4.19 Join Private Room by 6-char Code (blocks banned users permanently)
CREATE OR REPLACE FUNCTION public.echat_join_private_room(
    p_token TEXT,
    p_invite_code TEXT
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid        UUID;
    v_code       TEXT := upper(trim(COALESCE(p_invite_code, '')));
    v_room       RECORD;
    v_count      INT;
    v_latest_msg BIGINT;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    PERFORM public._echat_consume_rate_limit(
        'join_priv:' || v_uid::text,
        15,
        300,
        'Bạn nhập mã phòng quá nhiều lần liên tiếp'
    );

    IF char_length(v_code) <> 6 OR v_code !~ '^[A-Z0-9]{6}$' THEN
        RAISE EXCEPTION 'Mã phòng phải gồm đúng 6 ký tự chữ và số';
    END IF;

    SELECT id, name, max_members, invite_code, room_key_seed INTO v_room
    FROM public.community_rooms
    WHERE is_private = true
      AND upper(invite_code) = v_code
    FOR UPDATE;

    IF NOT FOUND THEN
        RAISE EXCEPTION 'Không tìm thấy phòng với mã "%"', v_code;
    END IF;

    IF EXISTS (
        SELECT 1 FROM public.room_bans
        WHERE room_id = v_room.id AND user_id = v_uid
    ) THEN
        RAISE EXCEPTION 'Bạn đã bị chủ phòng BAN khỏi "%", không thể vào lại!', v_room.name;
    END IF;

    IF EXISTS (
        SELECT 1 FROM public.room_members
        WHERE room_id = v_room.id AND user_id = v_uid
    ) THEN
        SELECT count(*)::int INTO v_count
        FROM public.room_members
        WHERE room_id = v_room.id;

        RETURN jsonb_build_object(
            'status', 'already_joined',
            'room_id', v_room.id,
            'name', v_room.name,
            'invite_code', v_room.invite_code,
            'member_count', v_count,
            'max_members', v_room.max_members,
            'room_key_seed', v_room.room_key_seed
        );
    END IF;

    SELECT count(*)::int INTO v_count
    FROM public.room_members
    WHERE room_id = v_room.id;

    IF v_count >= v_room.max_members THEN
        RAISE EXCEPTION 'Phòng "%" đã đầy (%/% thành viên)', v_room.name, v_count, v_room.max_members;
    END IF;

    SELECT COALESCE(max(id), 0) INTO v_latest_msg
    FROM public.room_messages
    WHERE room_id = v_room.id;

    INSERT INTO public.room_members (room_id, user_id, last_read_message_id, is_muted)
    VALUES (v_room.id, v_uid, v_latest_msg, false);

    RETURN jsonb_build_object(
        'status', 'joined',
        'room_id', v_room.id,
        'name', v_room.name,
        'invite_code', v_room.invite_code,
        'member_count', v_count + 1,
        'max_members', v_room.max_members,
        'room_key_seed', v_room.room_key_seed
    );
END;
$$;

-- 4.20 Owner Moderation: Kick Member (removes member; they may rejoin with code unless banned)
CREATE OR REPLACE FUNCTION public.echat_room_kick_member(
    p_token TEXT,
    p_room_id INT,
    p_target_user_id UUID
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid   UUID;
    v_owner UUID;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    SELECT owner_id INTO v_owner
    FROM public.community_rooms
    WHERE id = p_room_id;

    IF v_owner IS NULL OR v_owner <> v_uid THEN
        RAISE EXCEPTION 'Chỉ chủ phòng mới có quyền xóa thành viên';
    END IF;

    IF p_target_user_id = v_owner THEN
        RAISE EXCEPTION 'Không thể tự xóa chủ phòng';
    END IF;

    DELETE FROM public.room_members
    WHERE room_id = p_room_id AND user_id = p_target_user_id;

    RETURN jsonb_build_object('ok', true);
END;
$$;

-- 4.21 Owner Moderation: Toggle Mute Member
CREATE OR REPLACE FUNCTION public.echat_room_toggle_mute(
    p_token TEXT,
    p_room_id INT,
    p_target_user_id UUID
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid       UUID;
    v_owner     UUID;
    v_new_muted BOOLEAN;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    SELECT owner_id INTO v_owner
    FROM public.community_rooms
    WHERE id = p_room_id;

    IF v_owner IS NULL OR v_owner <> v_uid THEN
        RAISE EXCEPTION 'Chỉ chủ phòng mới có quyền cấm chat thành viên';
    END IF;

    IF p_target_user_id = v_owner THEN
        RAISE EXCEPTION 'Không thể tự cấm chat chủ phòng';
    END IF;

    UPDATE public.room_members
    SET is_muted = NOT is_muted
    WHERE room_id = p_room_id AND user_id = p_target_user_id
    RETURNING is_muted INTO v_new_muted;

    IF NOT FOUND THEN
        RAISE EXCEPTION 'Thành viên không có trong phòng';
    END IF;

    RETURN jsonb_build_object('is_muted', v_new_muted);
END;
$$;

-- 4.22 Owner Moderation: Ban Member (removes member AND blocks re-joining by invite code)
CREATE OR REPLACE FUNCTION public.echat_room_ban_member(
    p_token TEXT,
    p_room_id INT,
    p_target_user_id UUID
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid   UUID;
    v_owner UUID;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    SELECT owner_id INTO v_owner
    FROM public.community_rooms
    WHERE id = p_room_id;

    IF v_owner IS NULL OR v_owner <> v_uid THEN
        RAISE EXCEPTION 'Chỉ chủ phòng mới có quyền ban thành viên';
    END IF;

    IF p_target_user_id = v_owner THEN
        RAISE EXCEPTION 'Không thể tự ban chủ phòng';
    END IF;

    INSERT INTO public.room_bans (room_id, user_id, banned_by)
    VALUES (p_room_id, p_target_user_id, v_uid)
    ON CONFLICT (room_id, user_id) DO NOTHING;

    DELETE FROM public.room_members
    WHERE room_id = p_room_id AND user_id = p_target_user_id;

    RETURN jsonb_build_object('ok', true);
END;
$$;

-- 4.23 Owner Moderation: Unban Member
CREATE OR REPLACE FUNCTION public.echat_room_unban_member(
    p_token TEXT,
    p_room_id INT,
    p_target_user_id UUID
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid   UUID;
    v_owner UUID;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    SELECT owner_id INTO v_owner
    FROM public.community_rooms
    WHERE id = p_room_id;

    IF v_owner IS NULL OR v_owner <> v_uid THEN
        RAISE EXCEPTION 'Chỉ chủ phòng mới có quyền gỡ ban';
    END IF;

    DELETE FROM public.room_bans
    WHERE room_id = p_room_id AND user_id = p_target_user_id;

    RETURN jsonb_build_object('ok', true);
END;
$$;

-- 4.24 Owner Moderation: List Banned Users
CREATE OR REPLACE FUNCTION public.echat_get_room_bans(
    p_token TEXT,
    p_room_id INT
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid    UUID;
    v_owner  UUID;
    v_result JSONB;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    SELECT owner_id INTO v_owner
    FROM public.community_rooms
    WHERE id = p_room_id;

    IF v_owner IS NULL OR v_owner <> v_uid THEN
        RAISE EXCEPTION 'Chỉ chủ phòng mới xem được danh sách bị ban';
    END IF;

    SELECT COALESCE(jsonb_agg(row_data), '[]'::jsonb) INTO v_result
    FROM (
        SELECT jsonb_build_object(
            'user_id', u.id,
            'username', u.username,
            'banned_at', b.banned_at
        ) AS row_data
        FROM public.room_bans b
        JOIN public.app_users u ON u.id = b.user_id
        WHERE b.room_id = p_room_id
        ORDER BY b.banned_at DESC
    ) sub;

    RETURN v_result;
END;
$$;

-- 4.25 Owner Moderation: Set or Clear Pinned Room Announcement
CREATE OR REPLACE FUNCTION public.echat_room_set_announcement(
    p_token TEXT,
    p_room_id INT,
    p_announcement TEXT
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid   UUID;
    v_owner UUID;
    v_text  TEXT := trim(COALESCE(p_announcement, ''));
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    SELECT owner_id INTO v_owner
    FROM public.community_rooms
    WHERE id = p_room_id;

    IF v_owner IS NULL OR v_owner <> v_uid THEN
        RAISE EXCEPTION 'Chỉ chủ phòng mới có quyền đặt thông báo ghim';
    END IF;

    IF char_length(v_text) > 300 THEN
        RAISE EXCEPTION 'Thông báo ghim tối đa 300 ký tự';
    END IF;

    UPDATE public.community_rooms
    SET announcement = v_text
    WHERE id = p_room_id;

    RETURN jsonb_build_object('announcement', v_text);
END;
$$;

-- Internal helper: check whether a user is authorized to read/download an attachment
CREATE OR REPLACE FUNCTION public._echat_can_access_attachment(p_user_id UUID, p_attachment_id UUID)
RETURNS BOOLEAN
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_att RECORD;
BEGIN
    SELECT uploader_id, dm_message_id, room_message_id, social_post_id INTO v_att
    FROM public.chat_attachments
    WHERE id = p_attachment_id;

    IF NOT FOUND THEN
        RETURN false;
    END IF;

    IF v_att.uploader_id = p_user_id THEN
        RETURN true;
    END IF;

    IF v_att.social_post_id IS NOT NULL THEN
        RETURN EXISTS (
            SELECT 1 FROM public.social_posts sp
            WHERE sp.id = v_att.social_post_id
        );
    END IF;

    IF v_att.dm_message_id IS NOT NULL THEN
        RETURN EXISTS (
            SELECT 1 FROM public.messages m
            WHERE m.id = v_att.dm_message_id
              AND (m.sender_id = p_user_id OR m.receiver_id = p_user_id)
        );
    END IF;

    IF v_att.room_message_id IS NOT NULL THEN
        RETURN EXISTS (
            SELECT 1
            FROM public.room_messages rm_msg
            JOIN public.room_members mem
              ON mem.room_id = rm_msg.room_id AND mem.user_id = p_user_id
            WHERE rm_msg.id = v_att.room_message_id
        );
    END IF;

    RETURN false;
END;
$$;

REVOKE ALL ON FUNCTION public._echat_can_access_attachment(UUID, UUID) FROM PUBLIC, anon, authenticated;

-- 4.26 Create Attachment Header + Optimized Preview Thumbnail
CREATE OR REPLACE FUNCTION public.echat_create_attachment(
    p_token TEXT,
    p_filename TEXT,
    p_mime_type TEXT,
    p_width INT,
    p_height INT,
    p_original_size INT,
    p_total_chunks INT,
    p_thumb_b64 TEXT
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid        UUID;
    v_thumb      BYTEA;
    v_att_id     UUID;
    v_clean_name TEXT := left(trim(COALESCE(p_filename, 'image.jpg')), 160);
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    PERFORM public._echat_consume_rate_limit(
        'upload:' || v_uid::text,
        45,
        300,
        'Bạn tải ảnh lên quá nhiều trong thời gian ngắn'
    );

    IF p_original_size IS NULL OR p_original_size < 1 OR p_original_size > 20971520 THEN
        RAISE EXCEPTION 'Mỗi ảnh tối đa 20 MB';
    END IF;

    PERFORM public._echat_check_user_quota(v_uid, p_original_size::bigint);

    IF p_total_chunks IS NULL OR p_total_chunks < 1 OR p_total_chunks > 64 THEN
        RAISE EXCEPTION 'Số lượng chunk không hợp lệ';
    END IF;

    v_thumb := decode(COALESCE(p_thumb_b64, ''), 'base64');
    IF octet_length(v_thumb) < 1 OR octet_length(v_thumb) > 300000 THEN
        RAISE EXCEPTION 'Ảnh preview tối ưu vượt quá giới hạn (300 KB)';
    END IF;

    INSERT INTO public.chat_attachments (
        uploader_id, filename, mime_type, width, height,
        original_size, thumb_size, thumb_data, total_chunks, is_complete
    ) VALUES (
        v_uid, v_clean_name, COALESCE(p_mime_type, 'image/jpeg'),
        GREATEST(0, COALESCE(p_width, 0)), GREATEST(0, COALESCE(p_height, 0)),
        p_original_size, octet_length(v_thumb), v_thumb, p_total_chunks, false
    )
    RETURNING id INTO v_att_id;

    RETURN jsonb_build_object('attachment_id', v_att_id);
END;
$$;

-- 4.27 Upload One Original-Quality Binary Chunk
CREATE OR REPLACE FUNCTION public.echat_upload_attachment_chunk(
    p_token TEXT,
    p_attachment_id UUID,
    p_chunk_index INT,
    p_chunk_b64 TEXT
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid       UUID;
    v_att       RECORD;
    v_chunk     BYTEA;
    v_have      INT;
    v_complete  BOOLEAN := false;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    SELECT id, uploader_id, total_chunks INTO v_att
    FROM public.chat_attachments
    WHERE id = p_attachment_id
    FOR UPDATE;

    IF NOT FOUND OR v_att.uploader_id <> v_uid THEN
        RAISE EXCEPTION 'Không có quyền tải lên ảnh này';
    END IF;

    IF p_chunk_index < 0 OR p_chunk_index >= v_att.total_chunks THEN
        RAISE EXCEPTION 'Chỉ số chunk không hợp lệ';
    END IF;

    v_chunk := decode(COALESCE(p_chunk_b64, ''), 'base64');
    IF octet_length(v_chunk) < 1 OR octet_length(v_chunk) > 1048576 THEN
        RAISE EXCEPTION 'Kích thước chunk vượt quá giới hạn 1 MB';
    END IF;

    INSERT INTO public.chat_attachment_chunks (attachment_id, chunk_index, chunk_data)
    VALUES (p_attachment_id, p_chunk_index, v_chunk)
    ON CONFLICT (attachment_id, chunk_index) DO UPDATE
        SET chunk_data = EXCLUDED.chunk_data;

    SELECT count(*)::int INTO v_have
    FROM public.chat_attachment_chunks
    WHERE attachment_id = p_attachment_id;

    IF v_have >= v_att.total_chunks THEN
        v_complete := true;
        UPDATE public.chat_attachments
        SET is_complete = true
        WHERE id = p_attachment_id;
    END IF;

    RETURN jsonb_build_object('ok', true, 'is_complete', v_complete);
END;
$$;

-- 4.28 Fetch Optimized Lightweight Preview Thumbnail for Fast Viewing
CREATE OR REPLACE FUNCTION public.echat_get_attachment_thumb(
    p_token TEXT,
    p_attachment_id UUID
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid UUID;
    v_att RECORD;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    IF NOT public._echat_can_access_attachment(v_uid, p_attachment_id) THEN
        RAISE EXCEPTION 'Bạn không có quyền xem ảnh này';
    END IF;

    SELECT id, filename, mime_type, width, height, original_size, thumb_size, total_chunks, thumb_data
    INTO v_att
    FROM public.chat_attachments
    WHERE id = p_attachment_id;

    RETURN jsonb_build_object(
        'id', v_att.id,
        'filename', v_att.filename,
        'mime_type', v_att.mime_type,
        'width', v_att.width,
        'height', v_att.height,
        'original_size', v_att.original_size,
        'thumb_size', v_att.thumb_size,
        'total_chunks', v_att.total_chunks,
        'thumb_b64', replace(encode(v_att.thumb_data, 'base64'), E'\n', '')
    );
END;
$$;

-- 4.29 Download Original-Quality Binary Chunk (lossless exact bytes)
CREATE OR REPLACE FUNCTION public.echat_get_attachment_chunk(
    p_token TEXT,
    p_attachment_id UUID,
    p_chunk_index INT
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid   UUID;
    v_total INT;
    v_data  BYTEA;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    IF NOT public._echat_can_access_attachment(v_uid, p_attachment_id) THEN
        RAISE EXCEPTION 'Bạn không có quyền tải ảnh này';
    END IF;

    SELECT total_chunks INTO v_total
    FROM public.chat_attachments
    WHERE id = p_attachment_id;

    SELECT chunk_data INTO v_data
    FROM public.chat_attachment_chunks
    WHERE attachment_id = p_attachment_id
      AND chunk_index = p_chunk_index;

    IF v_data IS NULL THEN
        RAISE EXCEPTION 'Không tìm thấy dữ liệu chunk %', p_chunk_index;
    END IF;

    RETURN jsonb_build_object(
        'chunk_index', p_chunk_index,
        'total_chunks', v_total,
        'chunk_b64', replace(encode(v_data, 'base64'), E'\n', '')
    );
END;
$$;

-- ----------------------------------------------------------------------------
-- 4.30+ Document Storage (Supabase Storage bucket `echat-files`, 100 MB quota/user)
-- ----------------------------------------------------------------------------

-- Create private Storage bucket `echat-files` (50 MB max single file)
INSERT INTO storage.buckets (id, name, public, file_size_limit)
VALUES ('echat-files', 'echat-files', false, 52428800)
ON CONFLICT (id) DO NOTHING;

-- SECURITY DEFINER guards so storage.objects RLS never requires direct table grants on chat_attachments
CREATE OR REPLACE FUNCTION public._echat_storage_can_insert(p_name TEXT)
RETURNS BOOLEAN
LANGUAGE sql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
    SELECT EXISTS (
        SELECT 1 FROM public.chat_attachments a
        WHERE a.storage_bucket = 'echat-files'
          AND a.storage_path = p_name
          AND a.is_complete = false
          AND a.created_at > now() - interval '20 minutes'
    );
$$;

CREATE OR REPLACE FUNCTION public._echat_storage_can_select(p_name TEXT)
RETURNS BOOLEAN
LANGUAGE sql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
    SELECT EXISTS (
        SELECT 1 FROM public.chat_attachments a
        WHERE a.storage_bucket = 'echat-files'
          AND a.storage_path = p_name
          AND a.is_complete = true
    );
$$;

CREATE OR REPLACE FUNCTION public._echat_storage_can_delete(p_name TEXT)
RETURNS BOOLEAN
LANGUAGE sql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
    SELECT NOT EXISTS (
        SELECT 1 FROM public.chat_attachments a
        WHERE a.storage_bucket = 'echat-files'
          AND a.storage_path = p_name
    );
$$;

-- Idempotent Storage RLS policies for bucket `echat-files`
DROP POLICY IF EXISTS "echat_files_reserved_insert" ON storage.objects;
CREATE POLICY "echat_files_reserved_insert"
    ON storage.objects FOR INSERT TO anon, authenticated
    WITH CHECK (bucket_id = 'echat-files' AND public._echat_storage_can_insert(name));

DROP POLICY IF EXISTS "echat_files_verified_select" ON storage.objects;
CREATE POLICY "echat_files_verified_select"
    ON storage.objects FOR SELECT TO anon, authenticated
    USING (bucket_id = 'echat-files' AND public._echat_storage_can_select(name));

DROP POLICY IF EXISTS "echat_files_orphaned_delete" ON storage.objects;
CREATE POLICY "echat_files_orphaned_delete"
    ON storage.objects FOR DELETE TO anon, authenticated
    USING (bucket_id = 'echat-files' AND public._echat_storage_can_delete(name));

-- Internal helper: enforce 100 MB (default) per-user storage quota atomically
CREATE OR REPLACE FUNCTION public._echat_check_user_quota(p_user_id UUID, p_add_bytes BIGINT)
RETURNS TABLE(used_bytes BIGINT, quota_bytes BIGINT)
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_quota BIGINT;
    v_used  BIGINT;
BEGIN
    SELECT storage_quota_bytes INTO v_quota
    FROM public.app_users
    WHERE id = p_user_id
    FOR UPDATE;

    -- Prune stale abandoned pending uploads older than 20 minutes
    DELETE FROM public.chat_attachments
    WHERE uploader_id = p_user_id
      AND is_complete = false
      AND created_at < now() - interval '20 minutes';

    SELECT COALESCE(SUM(original_size::bigint), 0) INTO v_used
    FROM public.chat_attachments
    WHERE uploader_id = p_user_id;

    IF v_used + p_add_bytes > v_quota THEN
        RAISE EXCEPTION 'Vượt giới hạn bộ nhớ (đã dùng %.2f MB / %.0f MB). Nhấn M để quản lý và xóa bớt file cũ!',
            (v_used::numeric / 1048576.0),
            (v_quota::numeric / 1048576.0);
    END IF;

    RETURN QUERY SELECT v_used, v_quota;
END;
$$;

REVOKE ALL ON FUNCTION public._echat_check_user_quota(UUID, BIGINT) FROM PUBLIC, anon, authenticated;

-- 4.30 Reserve a Supabase Storage file upload (enforces 100 MB user quota + generates unguessable path)
CREATE OR REPLACE FUNCTION public.echat_reserve_storage_file(
    p_token TEXT,
    p_filename TEXT,
    p_mime_type TEXT,
    p_file_size INT
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid        UUID;
    v_quota_row  RECORD;
    v_clean_name TEXT := left(trim(COALESCE(p_filename, 'document.bin')), 160);
    v_ext        TEXT;
    v_att_id     UUID := gen_random_uuid();
    v_secret     TEXT := encode(gen_random_bytes(16), 'hex');
    v_path       TEXT;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    PERFORM public._echat_consume_rate_limit(
        'upload_file:' || v_uid::text,
        25,
        300,
        'Bạn tải file lên quá nhanh'
    );

    IF p_file_size IS NULL OR p_file_size < 1 OR p_file_size > 52428800 THEN
        RAISE EXCEPTION 'Mỗi file tối đa 50 MB';
    END IF;

    SELECT * INTO v_quota_row FROM public._echat_check_user_quota(v_uid, p_file_size::bigint);

    v_ext := lower(regexp_replace(v_clean_name, '^.*\.([A-Za-z0-9]{1,10})$', '\1'));
    IF v_ext = lower(v_clean_name) OR length(v_ext) > 10 THEN
        v_ext := 'bin';
    END IF;

    v_path := v_uid::text || '/' || v_att_id::text || '_' || v_secret || '.' || v_ext;

    INSERT INTO public.chat_attachments (
        id, uploader_id, kind, filename, mime_type,
        width, height, original_size, thumb_size, thumb_data,
        storage_bucket, storage_path, total_chunks, is_complete
    ) VALUES (
        v_att_id, v_uid, 'file', v_clean_name, COALESCE(p_mime_type, 'application/octet-stream'),
        0, 0, p_file_size, 0, NULL,
        'echat-files', v_path, 0, false
    );

    RETURN jsonb_build_object(
        'attachment_id', v_att_id,
        'storage_bucket', 'echat-files',
        'storage_path', v_path,
        'used_bytes', v_quota_row.used_bytes + p_file_size,
        'quota_bytes', v_quota_row.quota_bytes
    );
END;
$$;

-- 4.31 Finalize Storage upload after client uploads object to Supabase Storage
CREATE OR REPLACE FUNCTION public.echat_finalize_storage_file(
    p_token TEXT,
    p_attachment_id UUID
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid UUID;
    v_att RECORD;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    SELECT id, uploader_id, storage_bucket, storage_path INTO v_att
    FROM public.chat_attachments
    WHERE id = p_attachment_id
    FOR UPDATE;

    IF NOT FOUND OR v_att.uploader_id <> v_uid THEN
        RAISE EXCEPTION 'Không tìm thấy file cần xác nhận';
    END IF;

    IF NOT EXISTS (
        SELECT 1 FROM storage.objects o
        WHERE o.bucket_id = v_att.storage_bucket
          AND o.name = v_att.storage_path
    ) THEN
        DELETE FROM public.chat_attachments WHERE id = p_attachment_id;
        RAISE EXCEPTION 'File chưa được tải lên Storage thành công';
    END IF;

    UPDATE public.chat_attachments
    SET is_complete = true
    WHERE id = p_attachment_id;

    RETURN jsonb_build_object('ok', true, 'attachment_id', p_attachment_id);
END;
$$;

-- 4.32 Authorize Download of a Storage File
CREATE OR REPLACE FUNCTION public.echat_get_file_download(
    p_token TEXT,
    p_attachment_id UUID
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid UUID;
    v_att RECORD;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    IF NOT public._echat_can_access_attachment(v_uid, p_attachment_id) THEN
        RAISE EXCEPTION 'Bạn không có quyền tải file này (hoặc chủ file đã xóa)';
    END IF;

    SELECT id, kind, filename, mime_type, original_size, storage_bucket, storage_path, total_chunks
    INTO v_att
    FROM public.chat_attachments
    WHERE id = p_attachment_id
      AND is_complete = true;

    IF NOT FOUND THEN
        RAISE EXCEPTION 'File đã bị xóa hoặc không tồn tại';
    END IF;

    RETURN jsonb_build_object(
        'id', v_att.id,
        'kind', COALESCE(v_att.kind, 'image'),
        'filename', v_att.filename,
        'mime_type', v_att.mime_type,
        'original_size', v_att.original_size,
        'storage_bucket', v_att.storage_bucket,
        'storage_path', v_att.storage_path,
        'total_chunks', v_att.total_chunks
    );
END;
$$;

-- 4.33 List Current User's Uploaded Files & 100 MB Storage Quota Summary
CREATE OR REPLACE FUNCTION public.echat_list_my_files(p_token TEXT)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid   UUID;
    v_quota BIGINT;
    v_used  BIGINT;
    v_files JSONB;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    SELECT storage_quota_bytes INTO v_quota
    FROM public.app_users
    WHERE id = v_uid;

    SELECT COALESCE(SUM(original_size::bigint), 0) INTO v_used
    FROM public.chat_attachments
    WHERE uploader_id = v_uid
      AND is_complete = true;

    SELECT COALESCE(jsonb_agg(file_row), '[]'::jsonb) INTO v_files
    FROM (
        SELECT jsonb_build_object(
            'id', a.id,
            'kind', COALESCE(a.kind, 'image'),
            'filename', a.filename,
            'mime_type', a.mime_type,
            'original_size', a.original_size,
            'storage_bucket', a.storage_bucket,
            'storage_path', a.storage_path,
            'total_chunks', a.total_chunks,
            'created_at', a.created_at,
            'context_label', CASE
                WHEN a.dm_message_id IS NOT NULL THEN COALESCE(
                    (SELECT 'DM @' || u2.username
                     FROM public.messages m
                     JOIN public.app_users u2
                       ON u2.id = CASE WHEN m.sender_id = v_uid THEN m.receiver_id ELSE m.sender_id END
                     WHERE m.id = a.dm_message_id),
                    'DM'
                )
                WHEN a.room_message_id IS NOT NULL THEN COALESCE(
                    (SELECT (CASE WHEN r.is_private THEN '🔒 ' ELSE '#' END) || r.name
                     FROM public.room_messages rm
                     JOIN public.community_rooms r ON r.id = rm.room_id
                     WHERE rm.id = a.room_message_id),
                    'Phòng chat'
                )
                WHEN a.social_post_id IS NOT NULL THEN
                    '🌐 Social Net #' || a.social_post_id::text
                ELSE 'Chưa đính kèm'
            END
        ) AS file_row
        FROM public.chat_attachments a
        WHERE a.uploader_id = v_uid
          AND a.is_complete = true
        ORDER BY a.created_at DESC
        LIMIT 200
    ) sub;

    RETURN jsonb_build_object(
        'used_bytes', v_used,
        'quota_bytes', v_quota,
        'files', v_files
    );
END;
$$;

-- 4.34 Delete User's Uploaded File (frees 100 MB quota & authorizes Storage object unlink)
CREATE OR REPLACE FUNCTION public.echat_delete_my_file(
    p_token TEXT,
    p_attachment_id UUID
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid   UUID;
    v_att   RECORD;
    v_used  BIGINT;
    v_quota BIGINT;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    SELECT id, uploader_id, filename, original_size, storage_bucket, storage_path
    INTO v_att
    FROM public.chat_attachments
    WHERE id = p_attachment_id
    FOR UPDATE;

    IF NOT FOUND OR v_att.uploader_id <> v_uid THEN
        RAISE EXCEPTION 'Không tìm thấy file hoặc bạn không phải người tải lên';
    END IF;

    DELETE FROM public.chat_attachments WHERE id = p_attachment_id;

    SELECT storage_quota_bytes INTO v_quota
    FROM public.app_users WHERE id = v_uid;

    SELECT COALESCE(SUM(original_size::bigint), 0) INTO v_used
    FROM public.chat_attachments
    WHERE uploader_id = v_uid AND is_complete = true;

    RETURN jsonb_build_object(
        'ok', true,
        'filename', v_att.filename,
        'freed_bytes', v_att.original_size,
        'storage_bucket', v_att.storage_bucket,
        'storage_path', v_att.storage_path,
        'used_bytes', v_used,
        'quota_bytes', v_quota
    );
END;
$$;

-- 4.35 Update Live Typing Status (DM or Room)
CREATE OR REPLACE FUNCTION public.echat_set_typing(
    p_token TEXT,
    p_dm_peer_id UUID DEFAULT NULL,
    p_room_id INT DEFAULT NULL,
    p_is_typing BOOLEAN DEFAULT true
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid UUID;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    IF NOT COALESCE(p_is_typing, false) OR (p_dm_peer_id IS NULL AND p_room_id IS NULL) THEN
        DELETE FROM public.typing_status WHERE user_id = v_uid;
        RETURN jsonb_build_object('ok', true);
    END IF;

    INSERT INTO public.typing_status (user_id, dm_peer_id, room_id, updated_at)
    VALUES (v_uid, p_dm_peer_id, p_room_id, now())
    ON CONFLICT (user_id) DO UPDATE
    SET dm_peer_id = EXCLUDED.dm_peer_id,
        room_id    = EXCLUDED.room_id,
        updated_at = now();

    RETURN jsonb_build_object('ok', true);
END;
$$;

-- Internal helper: bump conversation revision so other clients sync recall/delete immediately
CREATE OR REPLACE FUNCTION public._echat_bump_conv_rev(p_conv_key TEXT)
RETURNS VOID
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
BEGIN
    INSERT INTO public.conversation_revisions (conv_key, rev, updated_at)
    VALUES (p_conv_key, 1, now())
    ON CONFLICT (conv_key) DO UPDATE
    SET rev = public.conversation_revisions.rev + 1,
        updated_at = now();
END;
$$;

REVOKE ALL ON FUNCTION public._echat_bump_conv_rev(TEXT) FROM PUBLIC, anon, authenticated;

-- 4.36 Recall Own Message (DM or Room) -> replaces content with "Tin nhắn này đã bị thu hồi" for everyone
CREATE OR REPLACE FUNCTION public.echat_recall_message(
    p_token TEXT,
    p_is_room BOOLEAN,
    p_message_id BIGINT
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid         UUID;
    v_sender_id   UUID;
    v_receiver_id UUID;
    v_room_id     INT;
    v_storage     JSONB := '[]'::jsonb;
    v_conv_key    TEXT;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    IF COALESCE(p_is_room, false) THEN
        SELECT m.sender_id, m.room_id
        INTO v_sender_id, v_room_id
        FROM public.room_messages m
        WHERE m.id = p_message_id
        FOR UPDATE;

        IF NOT FOUND THEN
            RAISE EXCEPTION 'Không tìm thấy tin nhắn';
        END IF;
        IF v_sender_id <> v_uid THEN
            RAISE EXCEPTION 'Bạn chỉ có thể thu hồi tin nhắn của chính mình';
        END IF;

        SELECT COALESCE(jsonb_agg(jsonb_build_object(
            'storage_bucket', a.storage_bucket,
            'storage_path', a.storage_path
        )), '[]'::jsonb)
        INTO v_storage
        FROM public.chat_attachments a
        WHERE a.room_message_id = p_message_id
          AND a.storage_bucket IS NOT NULL
          AND a.storage_path IS NOT NULL;

        DELETE FROM public.chat_attachments WHERE room_message_id = p_message_id;

        UPDATE public.room_messages
        SET content = '',
            is_recalled = true,
            recalled_at = now()
        WHERE id = p_message_id;

        v_conv_key := 'room:' || v_room_id::text;
    ELSE
        SELECT m.sender_id, m.receiver_id
        INTO v_sender_id, v_receiver_id
        FROM public.messages m
        WHERE m.id = p_message_id
        FOR UPDATE;

        IF NOT FOUND THEN
            RAISE EXCEPTION 'Không tìm thấy tin nhắn';
        END IF;
        IF v_sender_id <> v_uid THEN
            RAISE EXCEPTION 'Bạn chỉ có thể thu hồi tin nhắn của chính mình';
        END IF;

        SELECT COALESCE(jsonb_agg(jsonb_build_object(
            'storage_bucket', a.storage_bucket,
            'storage_path', a.storage_path
        )), '[]'::jsonb)
        INTO v_storage
        FROM public.chat_attachments a
        WHERE a.dm_message_id = p_message_id
          AND a.storage_bucket IS NOT NULL
          AND a.storage_path IS NOT NULL;

        DELETE FROM public.chat_attachments WHERE dm_message_id = p_message_id;

        UPDATE public.messages
        SET content = '',
            is_recalled = true,
            recalled_at = now()
        WHERE id = p_message_id;

        v_conv_key := 'dm:' || LEAST(v_sender_id, v_receiver_id)::text || ':' || GREATEST(v_sender_id, v_receiver_id)::text;
    END IF;

    PERFORM public._echat_bump_conv_rev(v_conv_key);

    RETURN jsonb_build_object(
        'ok', true,
        'message_id', p_message_id,
        'storage_objects', v_storage
    );
END;
$$;

-- 4.37 Delete Message (p_for_everyone = false -> Xóa ở phía tôi; true -> Xóa tất cả mọi người)
CREATE OR REPLACE FUNCTION public.echat_delete_message(
    p_token TEXT,
    p_is_room BOOLEAN,
    p_message_id BIGINT,
    p_for_everyone BOOLEAN DEFAULT false
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid         UUID;
    v_sender_id   UUID;
    v_receiver_id UUID;
    v_room_id     INT;
    v_storage     JSONB := '[]'::jsonb;
    v_conv_key    TEXT;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    IF COALESCE(p_is_room, false) THEN
        SELECT m.sender_id, m.room_id
        INTO v_sender_id, v_room_id
        FROM public.room_messages m
        WHERE m.id = p_message_id
        FOR UPDATE;

        IF NOT FOUND THEN
            RAISE EXCEPTION 'Không tìm thấy tin nhắn';
        END IF;

        IF NOT EXISTS (
            SELECT 1 FROM public.room_members
            WHERE room_id = v_room_id AND user_id = v_uid
        ) THEN
            RAISE EXCEPTION 'Bạn không ở trong phòng chat này';
        END IF;

        IF COALESCE(p_for_everyone, false) THEN
            IF v_sender_id <> v_uid THEN
                RAISE EXCEPTION 'Bạn chỉ có thể xóa cho tất cả mọi người với tin nhắn của chính mình';
            END IF;

            SELECT COALESCE(jsonb_agg(jsonb_build_object(
                'storage_bucket', a.storage_bucket,
                'storage_path', a.storage_path
            )), '[]'::jsonb)
            INTO v_storage
            FROM public.chat_attachments a
            WHERE a.room_message_id = p_message_id
              AND a.storage_bucket IS NOT NULL
              AND a.storage_path IS NOT NULL;

            DELETE FROM public.room_messages WHERE id = p_message_id;
            v_conv_key := 'room:' || v_room_id::text;
            PERFORM public._echat_bump_conv_rev(v_conv_key);
        ELSE
            INSERT INTO public.room_message_hidden (user_id, message_id)
            VALUES (v_uid, p_message_id)
            ON CONFLICT (user_id, message_id) DO NOTHING;
        END IF;
    ELSE
        SELECT m.sender_id, m.receiver_id
        INTO v_sender_id, v_receiver_id
        FROM public.messages m
        WHERE m.id = p_message_id
        FOR UPDATE;

        IF NOT FOUND THEN
            RAISE EXCEPTION 'Không tìm thấy tin nhắn';
        END IF;

        IF v_sender_id <> v_uid AND v_receiver_id <> v_uid THEN
            RAISE EXCEPTION 'Bạn không có quyền thao tác tin nhắn này';
        END IF;

        IF COALESCE(p_for_everyone, false) THEN
            IF v_sender_id <> v_uid THEN
                RAISE EXCEPTION 'Bạn chỉ có thể xóa cho tất cả mọi người với tin nhắn của chính mình';
            END IF;

            SELECT COALESCE(jsonb_agg(jsonb_build_object(
                'storage_bucket', a.storage_bucket,
                'storage_path', a.storage_path
            )), '[]'::jsonb)
            INTO v_storage
            FROM public.chat_attachments a
            WHERE a.dm_message_id = p_message_id
              AND a.storage_bucket IS NOT NULL
              AND a.storage_path IS NOT NULL;

            DELETE FROM public.messages WHERE id = p_message_id;
            v_conv_key := 'dm:' || LEAST(v_sender_id, v_receiver_id)::text || ':' || GREATEST(v_sender_id, v_receiver_id)::text;
            PERFORM public._echat_bump_conv_rev(v_conv_key);
        ELSE
            INSERT INTO public.message_hidden (user_id, message_id)
            VALUES (v_uid, p_message_id)
            ON CONFLICT (user_id, message_id) DO NOTHING;
        END IF;
    END IF;

    RETURN jsonb_build_object(
        'ok', true,
        'message_id', p_message_id,
        'for_everyone', COALESCE(p_for_everyone, false),
        'storage_objects', v_storage
    );
END;
$$;

-- 4.38 Edit Own Message (DM or Room) -> updates content & sets edited_at, bumps rev for live sync
CREATE OR REPLACE FUNCTION public.echat_edit_message(
    p_token TEXT,
    p_is_room BOOLEAN,
    p_message_id BIGINT,
    p_content TEXT
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid         UUID;
    v_sender_id   UUID;
    v_receiver_id UUID;
    v_room_id     INT;
    v_recalled    BOOLEAN;
    v_has_att     BOOLEAN := false;
    v_clean       TEXT := COALESCE(p_content, '');
    v_edited_at   TIMESTAMPTZ;
    v_conv_key    TEXT;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    PERFORM public._echat_consume_rate_limit(
        'edit_msg:' || v_uid::text,
        30,
        60,
        'Bạn chỉnh sửa tin nhắn quá nhanh'
    );

    IF char_length(v_clean) > 8000 THEN
        RAISE EXCEPTION 'Nội dung tin nhắn quá dài';
    END IF;

    IF COALESCE(p_is_room, false) THEN
        SELECT m.sender_id, m.room_id, COALESCE(m.is_recalled, false)
        INTO v_sender_id, v_room_id, v_recalled
        FROM public.room_messages m
        WHERE m.id = p_message_id
        FOR UPDATE;

        IF NOT FOUND THEN
            RAISE EXCEPTION 'Không tìm thấy tin nhắn';
        END IF;
        IF v_sender_id <> v_uid THEN
            RAISE EXCEPTION 'Bạn chỉ có thể chỉnh sửa tin nhắn của chính mình';
        END IF;
        IF v_recalled THEN
            RAISE EXCEPTION 'Không thể chỉnh sửa tin nhắn đã bị thu hồi';
        END IF;

        SELECT EXISTS (
            SELECT 1 FROM public.chat_attachments WHERE room_message_id = p_message_id
        ) INTO v_has_att;

        IF char_length(trim(v_clean)) = 0 AND NOT v_has_att THEN
            RAISE EXCEPTION 'Nội dung tin nhắn không được để trống';
        END IF;

        UPDATE public.room_messages
        SET content = v_clean,
            edited_at = now()
        WHERE id = p_message_id
        RETURNING edited_at INTO v_edited_at;

        v_conv_key := 'room:' || v_room_id::text;
    ELSE
        SELECT m.sender_id, m.receiver_id, COALESCE(m.is_recalled, false)
        INTO v_sender_id, v_receiver_id, v_recalled
        FROM public.messages m
        WHERE m.id = p_message_id
        FOR UPDATE;

        IF NOT FOUND THEN
            RAISE EXCEPTION 'Không tìm thấy tin nhắn';
        END IF;
        IF v_sender_id <> v_uid THEN
            RAISE EXCEPTION 'Bạn chỉ có thể chỉnh sửa tin nhắn của chính mình';
        END IF;
        IF v_recalled THEN
            RAISE EXCEPTION 'Không thể chỉnh sửa tin nhắn đã bị thu hồi';
        END IF;

        SELECT EXISTS (
            SELECT 1 FROM public.chat_attachments WHERE dm_message_id = p_message_id
        ) INTO v_has_att;

        IF char_length(trim(v_clean)) = 0 AND NOT v_has_att THEN
            RAISE EXCEPTION 'Nội dung tin nhắn không được để trống';
        END IF;

        UPDATE public.messages
        SET content = v_clean,
            edited_at = now()
        WHERE id = p_message_id
        RETURNING edited_at INTO v_edited_at;

        v_conv_key := 'dm:' || LEAST(v_sender_id, v_receiver_id)::text || ':' || GREATEST(v_sender_id, v_receiver_id)::text;
    END IF;

    PERFORM public._echat_bump_conv_rev(v_conv_key);

    RETURN jsonb_build_object(
        'ok', true,
        'message_id', p_message_id,
        'edited_at', v_edited_at
    );
END;
$$;

-- ============================================================================
-- 4.39 - 4.46 Social Net RPCs (Posts, 3-Level Comments, UpVote/DownVote)
-- ============================================================================

-- 4.39 Get Social Feed Posts (Infinite Scroll via before_id or offset; sort: 'new' | 'top')
CREATE OR REPLACE FUNCTION public.echat_social_get_posts(
    p_token TEXT,
    p_before_id BIGINT DEFAULT NULL,
    p_limit INT DEFAULT 15,
    p_sort TEXT DEFAULT 'new',
    p_author_only BOOLEAN DEFAULT false,
    p_offset INT DEFAULT 0
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid    UUID;
    v_limit  INT := LEAST(GREATEST(COALESCE(p_limit, 15), 1), 50);
    v_offset INT := GREATEST(COALESCE(p_offset, 0), 0);
    v_sort   TEXT := lower(trim(COALESCE(p_sort, 'new')));
    v_posts  JSONB;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    IF v_sort = 'top' THEN
        SELECT COALESCE(jsonb_agg(post_obj ORDER BY sort_score DESC, post_id DESC), '[]'::jsonb)
        INTO v_posts
        FROM (
            SELECT
                p.id AS post_id,
                COALESCE((SELECT SUM(v.vote) FROM public.social_votes v WHERE v.post_id = p.id), 0) AS sort_score,
                jsonb_build_object(
                    'id', p.id,
                    'author_id', p.author_id,
                    'author_username', u.username,
                    'content', p.content,
                    'created_at', p.created_at,
                    'updated_at', p.updated_at,
                    'upvotes', COALESCE((SELECT count(*)::int FROM public.social_votes v WHERE v.post_id = p.id AND v.vote = 1), 0),
                    'downvotes', COALESCE((SELECT count(*)::int FROM public.social_votes v WHERE v.post_id = p.id AND v.vote = -1), 0),
                    'score', COALESCE((SELECT SUM(v.vote)::int FROM public.social_votes v WHERE v.post_id = p.id), 0),
                    'my_vote', COALESCE((SELECT v.vote::int FROM public.social_votes v WHERE v.post_id = p.id AND v.user_id = v_uid), 0),
                    'comment_count', COALESCE((SELECT count(*)::int FROM public.social_comments c WHERE c.post_id = p.id), 0),
                    'attachments', COALESCE((
                        SELECT jsonb_agg(jsonb_build_object(
                            'id', a.id,
                            'kind', COALESCE(a.kind, 'image'),
                            'filename', a.filename,
                            'mime_type', a.mime_type,
                            'width', a.width,
                            'height', a.height,
                            'original_size', a.original_size,
                            'thumb_size', a.thumb_size,
                            'total_chunks', a.total_chunks,
                            'storage_bucket', a.storage_bucket,
                            'storage_path', a.storage_path
                        ) ORDER BY a.sort_order ASC)
                        FROM public.chat_attachments a
                        WHERE a.social_post_id = p.id
                    ), '[]'::jsonb)
                ) AS post_obj
            FROM public.social_posts p
            JOIN public.app_users u ON u.id = p.author_id
            WHERE (NOT COALESCE(p_author_only, false) OR p.author_id = v_uid)
            ORDER BY sort_score DESC, p.id DESC
            OFFSET v_offset
            LIMIT v_limit
        ) sub;
    ELSE
        SELECT COALESCE(jsonb_agg(post_obj ORDER BY post_id DESC), '[]'::jsonb)
        INTO v_posts
        FROM (
            SELECT
                p.id AS post_id,
                jsonb_build_object(
                    'id', p.id,
                    'author_id', p.author_id,
                    'author_username', u.username,
                    'content', p.content,
                    'created_at', p.created_at,
                    'updated_at', p.updated_at,
                    'upvotes', COALESCE((SELECT count(*)::int FROM public.social_votes v WHERE v.post_id = p.id AND v.vote = 1), 0),
                    'downvotes', COALESCE((SELECT count(*)::int FROM public.social_votes v WHERE v.post_id = p.id AND v.vote = -1), 0),
                    'score', COALESCE((SELECT SUM(v.vote)::int FROM public.social_votes v WHERE v.post_id = p.id), 0),
                    'my_vote', COALESCE((SELECT v.vote::int FROM public.social_votes v WHERE v.post_id = p.id AND v.user_id = v_uid), 0),
                    'comment_count', COALESCE((SELECT count(*)::int FROM public.social_comments c WHERE c.post_id = p.id), 0),
                    'attachments', COALESCE((
                        SELECT jsonb_agg(jsonb_build_object(
                            'id', a.id,
                            'kind', COALESCE(a.kind, 'image'),
                            'filename', a.filename,
                            'mime_type', a.mime_type,
                            'width', a.width,
                            'height', a.height,
                            'original_size', a.original_size,
                            'thumb_size', a.thumb_size,
                            'total_chunks', a.total_chunks,
                            'storage_bucket', a.storage_bucket,
                            'storage_path', a.storage_path
                        ) ORDER BY a.sort_order ASC)
                        FROM public.chat_attachments a
                        WHERE a.social_post_id = p.id
                    ), '[]'::jsonb)
                ) AS post_obj
            FROM public.social_posts p
            JOIN public.app_users u ON u.id = p.author_id
            WHERE (p_before_id IS NULL OR p.id < p_before_id)
              AND (NOT COALESCE(p_author_only, false) OR p.author_id = v_uid)
            ORDER BY p.id DESC
            LIMIT v_limit
        ) sub;
    END IF;

    RETURN v_posts;
END;
$$;

-- 4.40 Create Social Post (text and/or up to 9 images)
CREATE OR REPLACE FUNCTION public.echat_social_create_post(
    p_token TEXT,
    p_content TEXT,
    p_attachment_ids UUID[] DEFAULT NULL
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid         UUID;
    v_username    TEXT;
    v_content     TEXT := trim(COALESCE(p_content, ''));
    v_att_ids     UUID[] := COALESCE(p_attachment_ids, ARRAY[]::UUID[]);
    v_att_count   INT := COALESCE(array_length(v_att_ids, 1), 0);
    v_valid_count INT;
    v_post        RECORD;
    v_attachments JSONB;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    PERFORM public._echat_consume_rate_limit(
        'social_post:' || v_uid::text,
        10,
        300,
        'Bạn đăng bài quá nhanh, hãy chờ một lát'
    );

    IF v_att_count > 9 THEN
        RAISE EXCEPTION 'Mỗi bài viết chỉ hỗ trợ tối đa 9 ảnh';
    END IF;

    IF (char_length(v_content) = 0 AND v_att_count = 0) OR char_length(v_content) > 8000 THEN
        RAISE EXCEPTION 'Bài viết cần có nội dung (1-8000 ký tự) hoặc đính kèm ít nhất 1 ảnh';
    END IF;

    IF v_att_count > 0 THEN
        SELECT count(*)::int INTO v_valid_count
        FROM public.chat_attachments
        WHERE id = ANY(v_att_ids)
          AND uploader_id = v_uid
          AND is_complete = true
          AND dm_message_id IS NULL
          AND room_message_id IS NULL
          AND social_post_id IS NULL;

        IF v_valid_count <> v_att_count THEN
            RAISE EXCEPTION 'Một hoặc nhiều ảnh chưa tải lên xong hoặc không hợp lệ';
        END IF;
    END IF;

    SELECT username INTO v_username
    FROM public.app_users
    WHERE id = v_uid;

    INSERT INTO public.social_posts (author_id, content)
    VALUES (v_uid, v_content)
    RETURNING * INTO v_post;

    IF v_att_count > 0 THEN
        UPDATE public.chat_attachments a
        SET social_post_id = v_post.id,
            sort_order = ord.idx - 1
        FROM unnest(v_att_ids) WITH ORDINALITY AS ord(att_id, idx)
        WHERE a.id = ord.att_id;
    END IF;

    SELECT COALESCE(jsonb_agg(jsonb_build_object(
        'id', a.id,
        'kind', COALESCE(a.kind, 'image'),
        'filename', a.filename,
        'mime_type', a.mime_type,
        'width', a.width,
        'height', a.height,
        'original_size', a.original_size,
        'thumb_size', a.thumb_size,
        'total_chunks', a.total_chunks,
        'storage_bucket', a.storage_bucket,
        'storage_path', a.storage_path
    ) ORDER BY a.sort_order ASC), '[]'::jsonb)
    INTO v_attachments
    FROM public.chat_attachments a
    WHERE a.social_post_id = v_post.id;

    RETURN jsonb_build_object(
        'id', v_post.id,
        'author_id', v_post.author_id,
        'author_username', v_username,
        'content', v_post.content,
        'created_at', v_post.created_at,
        'updated_at', v_post.updated_at,
        'upvotes', 0,
        'downvotes', 0,
        'score', 0,
        'my_vote', 0,
        'comment_count', 0,
        'attachments', v_attachments
    );
END;
$$;

-- 4.41 Delete Social Post (author only; cascades comments, votes & attachments)
CREATE OR REPLACE FUNCTION public.echat_social_delete_post(
    p_token TEXT,
    p_post_id BIGINT
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid       UUID;
    v_author_id UUID;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    SELECT author_id INTO v_author_id
    FROM public.social_posts
    WHERE id = p_post_id
    FOR UPDATE;

    IF NOT FOUND THEN
        RAISE EXCEPTION 'Không tìm thấy bài viết';
    END IF;

    IF v_author_id <> v_uid THEN
        RAISE EXCEPTION 'Bạn chỉ có thể xóa bài viết của chính mình';
    END IF;

    DELETE FROM public.social_posts WHERE id = p_post_id;

    RETURN jsonb_build_object('ok', true, 'post_id', p_post_id);
END;
$$;

-- 4.42 Vote on a Social Post (p_vote: 1 = UpVote, -1 = DownVote, 0 = Clear; clicking same vote toggles off)
CREATE OR REPLACE FUNCTION public.echat_social_vote_post(
    p_token TEXT,
    p_post_id BIGINT,
    p_vote SMALLINT
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid       UUID;
    v_existing  SMALLINT;
    v_my_vote   SMALLINT := 0;
    v_up        INT;
    v_down      INT;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    IF p_vote NOT IN (-1, 0, 1) THEN
        RAISE EXCEPTION 'Giá trị vote không hợp lệ (chỉ nhận 1, -1 hoặc 0)';
    END IF;

    IF NOT EXISTS (SELECT 1 FROM public.social_posts WHERE id = p_post_id) THEN
        RAISE EXCEPTION 'Không tìm thấy bài viết';
    END IF;

    SELECT vote INTO v_existing
    FROM public.social_votes
    WHERE user_id = v_uid AND post_id = p_post_id
    FOR UPDATE;

    IF p_vote = 0 OR (FOUND AND v_existing = p_vote) THEN
        DELETE FROM public.social_votes
        WHERE user_id = v_uid AND post_id = p_post_id;
        v_my_vote := 0;
    ELSIF FOUND THEN
        UPDATE public.social_votes
        SET vote = p_vote, updated_at = now()
        WHERE user_id = v_uid AND post_id = p_post_id;
        v_my_vote := p_vote;
    ELSE
        INSERT INTO public.social_votes (user_id, post_id, vote)
        VALUES (v_uid, p_post_id, p_vote);
        v_my_vote := p_vote;
    END IF;

    SELECT
        COALESCE(count(*) FILTER (WHERE vote = 1), 0)::int,
        COALESCE(count(*) FILTER (WHERE vote = -1), 0)::int
    INTO v_up, v_down
    FROM public.social_votes
    WHERE post_id = p_post_id;

    RETURN jsonb_build_object(
        'post_id', p_post_id,
        'upvotes', v_up,
        'downvotes', v_down,
        'score', v_up - v_down,
        'my_vote', v_my_vote
    );
END;
$$;

-- 4.43 Get All Comments for a Post (3-level hierarchy metadata included)
CREATE OR REPLACE FUNCTION public.echat_social_get_comments(
    p_token TEXT,
    p_post_id BIGINT
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid      UUID;
    v_comments JSONB;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    IF NOT EXISTS (SELECT 1 FROM public.social_posts WHERE id = p_post_id) THEN
        RAISE EXCEPTION 'Không tìm thấy bài viết';
    END IF;

    SELECT COALESCE(jsonb_agg(comment_obj ORDER BY cid ASC), '[]'::jsonb)
    INTO v_comments
    FROM (
        SELECT
            c.id AS cid,
            jsonb_build_object(
                'id', c.id,
                'post_id', c.post_id,
                'author_id', c.author_id,
                'author_username', u.username,
                'parent_id', c.parent_id,
                'root_id', c.root_id,
                'depth', c.depth,
                'content', c.content,
                'created_at', c.created_at,
                'updated_at', c.updated_at,
                'upvotes', COALESCE((SELECT count(*)::int FROM public.social_votes v WHERE v.comment_id = c.id AND v.vote = 1), 0),
                'downvotes', COALESCE((SELECT count(*)::int FROM public.social_votes v WHERE v.comment_id = c.id AND v.vote = -1), 0),
                'score', COALESCE((SELECT SUM(v.vote)::int FROM public.social_votes v WHERE v.comment_id = c.id), 0),
                'my_vote', COALESCE((SELECT v.vote::int FROM public.social_votes v WHERE v.comment_id = c.id AND v.user_id = v_uid), 0)
            ) AS comment_obj
        FROM public.social_comments c
        JOIN public.app_users u ON u.id = c.author_id
        WHERE c.post_id = p_post_id
        ORDER BY c.id ASC
        LIMIT 500
    ) sub;

    RETURN v_comments;
END;
$$;

-- 4.44 Create Comment (Supports 3 Levels: depth 1, 2, 3)
CREATE OR REPLACE FUNCTION public.echat_social_create_comment(
    p_token TEXT,
    p_post_id BIGINT,
    p_content TEXT,
    p_parent_id BIGINT DEFAULT NULL
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid        UUID;
    v_username   TEXT;
    v_content    TEXT := trim(COALESCE(p_content, ''));
    v_depth      SMALLINT := 1;
    v_root_id    BIGINT := NULL;
    v_parent     RECORD;
    v_comment    RECORD;
    v_post_count INT;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    PERFORM public._echat_consume_rate_limit(
        'social_comment:' || v_uid::text,
        20,
        60,
        'Bạn bình luận quá nhanh, hãy chờ một lát'
    );

    IF char_length(v_content) = 0 OR char_length(v_content) > 4000 THEN
        RAISE EXCEPTION 'Bình luận phải dài từ 1 đến 4000 ký tự';
    END IF;

    IF NOT EXISTS (SELECT 1 FROM public.social_posts WHERE id = p_post_id) THEN
        RAISE EXCEPTION 'Không tìm thấy bài viết';
    END IF;

    IF p_parent_id IS NOT NULL THEN
        SELECT id, post_id, root_id, depth INTO v_parent
        FROM public.social_comments
        WHERE id = p_parent_id;

        IF NOT FOUND OR v_parent.post_id <> p_post_id THEN
            RAISE EXCEPTION 'Không tìm thấy bình luận cha hợp lệ';
        END IF;

        IF v_parent.depth >= 3 THEN
            RAISE EXCEPTION 'Bình luận chỉ hỗ trợ tối đa 3 cấp';
        END IF;

        v_depth := v_parent.depth + 1;
        v_root_id := COALESCE(v_parent.root_id, v_parent.id);
    END IF;

    SELECT username INTO v_username
    FROM public.app_users
    WHERE id = v_uid;

    INSERT INTO public.social_comments (post_id, author_id, parent_id, root_id, depth, content)
    VALUES (p_post_id, v_uid, p_parent_id, v_root_id, v_depth, v_content)
    RETURNING * INTO v_comment;

    SELECT count(*)::int INTO v_post_count
    FROM public.social_comments
    WHERE post_id = p_post_id;

    RETURN jsonb_build_object(
        'comment', jsonb_build_object(
            'id', v_comment.id,
            'post_id', v_comment.post_id,
            'author_id', v_comment.author_id,
            'author_username', v_username,
            'parent_id', v_comment.parent_id,
            'root_id', v_comment.root_id,
            'depth', v_comment.depth,
            'content', v_comment.content,
            'created_at', v_comment.created_at,
            'updated_at', v_comment.updated_at,
            'upvotes', 0,
            'downvotes', 0,
            'score', 0,
            'my_vote', 0
        ),
        'post_comment_count', v_post_count
    );
END;
$$;

-- 4.45 Delete Comment (comment author or post author; cascades child replies & votes)
CREATE OR REPLACE FUNCTION public.echat_social_delete_comment(
    p_token TEXT,
    p_comment_id BIGINT
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid         UUID;
    v_comment     RECORD;
    v_post_author UUID;
    v_post_count  INT;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    SELECT id, post_id, author_id INTO v_comment
    FROM public.social_comments
    WHERE id = p_comment_id
    FOR UPDATE;

    IF NOT FOUND THEN
        RAISE EXCEPTION 'Không tìm thấy bình luận';
    END IF;

    SELECT author_id INTO v_post_author
    FROM public.social_posts
    WHERE id = v_comment.post_id;

    IF v_comment.author_id <> v_uid AND v_post_author <> v_uid THEN
        RAISE EXCEPTION 'Bạn chỉ có thể xóa bình luận của chính mình hoặc trên bài viết của bạn';
    END IF;

    DELETE FROM public.social_comments WHERE id = p_comment_id;

    SELECT count(*)::int INTO v_post_count
    FROM public.social_comments
    WHERE post_id = v_comment.post_id;

    RETURN jsonb_build_object(
        'ok', true,
        'post_id', v_comment.post_id,
        'comment_id', p_comment_id,
        'post_comment_count', v_post_count
    );
END;
$$;

-- 4.46 Vote on a Comment (p_vote: 1 = UpVote, -1 = DownVote, 0 = Clear; clicking same vote toggles off)
CREATE OR REPLACE FUNCTION public.echat_social_vote_comment(
    p_token TEXT,
    p_comment_id BIGINT,
    p_vote SMALLINT
)
RETURNS JSONB
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public, extensions
AS $$
DECLARE
    v_uid       UUID;
    v_post_id   BIGINT;
    v_existing  SMALLINT;
    v_my_vote   SMALLINT := 0;
    v_up        INT;
    v_down      INT;
BEGIN
    v_uid := public._echat_resolve_session(p_token);

    IF p_vote NOT IN (-1, 0, 1) THEN
        RAISE EXCEPTION 'Giá trị vote không hợp lệ (chỉ nhận 1, -1 hoặc 0)';
    END IF;

    SELECT post_id INTO v_post_id
    FROM public.social_comments
    WHERE id = p_comment_id;

    IF NOT FOUND THEN
        RAISE EXCEPTION 'Không tìm thấy bình luận';
    END IF;

    SELECT vote INTO v_existing
    FROM public.social_votes
    WHERE user_id = v_uid AND comment_id = p_comment_id
    FOR UPDATE;

    IF p_vote = 0 OR (FOUND AND v_existing = p_vote) THEN
        DELETE FROM public.social_votes
        WHERE user_id = v_uid AND comment_id = p_comment_id;
        v_my_vote := 0;
    ELSIF FOUND THEN
        UPDATE public.social_votes
        SET vote = p_vote, updated_at = now()
        WHERE user_id = v_uid AND comment_id = p_comment_id;
        v_my_vote := p_vote;
    ELSE
        INSERT INTO public.social_votes (user_id, comment_id, vote)
        VALUES (v_uid, p_comment_id, p_vote);
        v_my_vote := p_vote;
    END IF;

    SELECT
        COALESCE(count(*) FILTER (WHERE vote = 1), 0)::int,
        COALESCE(count(*) FILTER (WHERE vote = -1), 0)::int
    INTO v_up, v_down
    FROM public.social_votes
    WHERE comment_id = p_comment_id;

    RETURN jsonb_build_object(
        'post_id', v_post_id,
        'comment_id', p_comment_id,
        'upvotes', v_up,
        'downvotes', v_down,
        'score', v_up - v_down,
        'my_vote', v_my_vote
    );
END;
$$;

-- ----------------------------------------------------------------------------
-- 5. Grant RPC Execute Permissions to Supabase API Roles
-- ----------------------------------------------------------------------------

GRANT EXECUTE ON FUNCTION public._echat_storage_can_insert(TEXT)                   TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public._echat_storage_can_select(TEXT)                   TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public._echat_storage_can_delete(TEXT)                   TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_ping()                                      TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_register(TEXT, TEXT)                        TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_login(TEXT, TEXT)                           TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_logout(TEXT)                                TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_me(TEXT)                                    TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_set_e2ee_keys(TEXT, TEXT, TEXT, TEXT)       TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_search_users(TEXT, TEXT)                    TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_send_friend_request(TEXT, UUID)             TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_respond_friend_request(TEXT, UUID, BOOLEAN) TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_remove_friend(TEXT, UUID)                   TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_get_overview(TEXT)                          TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_get_messages(TEXT, UUID, BIGINT, INT, BIGINT) TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_send_message(TEXT, UUID, TEXT, UUID[], BIGINT) TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_join_room(TEXT, INT)                        TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_leave_room(TEXT, INT)                       TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_get_room_messages(TEXT, INT, BIGINT, INT, BIGINT) TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_send_room_message(TEXT, INT, TEXT, UUID[], BIGINT) TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_get_room_members(TEXT, INT)                 TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_create_private_room(TEXT, TEXT, TEXT)       TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_join_private_room(TEXT, TEXT)               TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_room_kick_member(TEXT, INT, UUID)           TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_room_toggle_mute(TEXT, INT, UUID)           TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_room_ban_member(TEXT, INT, UUID)            TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_room_unban_member(TEXT, INT, UUID)          TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_get_room_bans(TEXT, INT)                    TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_room_set_announcement(TEXT, INT, TEXT)      TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_create_attachment(TEXT, TEXT, TEXT, INT, INT, INT, INT, TEXT) TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_upload_attachment_chunk(TEXT, UUID, INT, TEXT) TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_get_attachment_thumb(TEXT, UUID)            TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_get_attachment_chunk(TEXT, UUID, INT)       TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_reserve_storage_file(TEXT, TEXT, TEXT, INT) TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_finalize_storage_file(TEXT, UUID)           TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_get_file_download(TEXT, UUID)               TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_list_my_files(TEXT)                         TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_delete_my_file(TEXT, UUID)                  TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_set_typing(TEXT, UUID, INT, BOOLEAN)        TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_recall_message(TEXT, BOOLEAN, BIGINT)       TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_delete_message(TEXT, BOOLEAN, BIGINT, BOOLEAN) TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_edit_message(TEXT, BOOLEAN, BIGINT, TEXT)      TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_social_get_posts(TEXT, BIGINT, INT, TEXT, BOOLEAN, INT) TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_social_create_post(TEXT, TEXT, UUID[])         TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_social_delete_post(TEXT, BIGINT)               TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_social_vote_post(TEXT, BIGINT, SMALLINT)       TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_social_get_comments(TEXT, BIGINT)              TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_social_create_comment(TEXT, BIGINT, TEXT, BIGINT) TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_social_delete_comment(TEXT, BIGINT)            TO anon, authenticated;
GRANT EXECUTE ON FUNCTION public.echat_social_vote_comment(TEXT, BIGINT, SMALLINT)    TO anon, authenticated;
