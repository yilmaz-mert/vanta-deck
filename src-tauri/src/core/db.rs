//! The app's single SQLite database (`vanta-deck.db` in the app data dir).
//!
//! # Interface
//! - [`Db::open`] opens (or creates) the file, applies connection PRAGMAs
//!   (WAL, foreign keys, busy timeout) and brings the schema up to date.
//! - [`Db::run`] executes a closure against the connection on Tokio's blocking
//!   pool — command handlers never touch SQLite on an async worker.
//! - [`Db::run_blocking`] is the same for code already off the async runtime.
//! - [`Db::finish`] is asked last, before the app ends: it writes the log beside
//!   the file (`-wal`) into the file, so that alone it is the whole database.
//! - [`durably`] forces a change to the disk itself, for the rare one that
//!   something is deleted on the strength of.
//! - `Db` is a cheap `Clone` handle; all clones share one connection, so
//!   callers are serialised. Each closure should be short (one query or one
//!   transaction); never hold it across network I/O.
//!
//! Migrations are append-only SQL batches tracked in `PRAGMA user_version`.
//! All that are missing run in one transaction, so none may hold a statement
//! SQLite refuses or ignores inside one (`VACUUM`, `PRAGMA foreign_keys`).
//! Before an existing file is migrated, one copy of it is kept beside it
//! ([`keep_copy`]). A file from a newer version is opened as it is.
//! Never edit a shipped migration — add a new one.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use rusqlite::Connection;

use crate::core::error::AppResult;

/// File name inside the app data dir.
pub const DB_FILE: &str = "vanta-deck.db";

/// How large the log beside the file (`-wal`) may stay once its content is in
/// the file; without a limit it keeps the size of the largest write ever.
const LOG_LIMIT: i64 = 4 * 1024 * 1024;

/// Ordered schema migrations; index + 1 is the resulting `user_version`.
const MIGRATIONS: &[&str] = &[
    // 1 — Step 2: local library, play sessions, scan roots.
    "CREATE TABLE games (
        id                  TEXT PRIMARY KEY NOT NULL,
        title               TEXT NOT NULL,
        exe_path            TEXT NOT NULL UNIQUE COLLATE NOCASE,
        install_dir         TEXT NOT NULL,
        launch_args         TEXT NOT NULL DEFAULT '',
        cover_path          TEXT,
        hero_path           TEXT,
        logo_path           TEXT,
        accent_color        TEXT,
        steamgriddb_id      INTEGER,
        total_playtime_secs INTEGER NOT NULL DEFAULT 0,
        last_played_at      INTEGER,
        is_favorite         INTEGER NOT NULL DEFAULT 0,
        added_at            INTEGER NOT NULL,
        updated_at          INTEGER NOT NULL
    );
    CREATE TABLE play_sessions (
        id            INTEGER PRIMARY KEY AUTOINCREMENT,
        game_id       TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
        started_at    INTEGER NOT NULL,
        ended_at      INTEGER,
        duration_secs INTEGER,
        -- heartbeat while running: lets a session cut short by a crash or
        -- quit still count up to the last time the game was seen alive
        last_seen_at  INTEGER
    );
    CREATE INDEX idx_play_sessions_game ON play_sessions(game_id);
    CREATE TABLE scan_roots (
        id       INTEGER PRIMARY KEY AUTOINCREMENT,
        path     TEXT NOT NULL UNIQUE COLLATE NOCASE,
        added_at INTEGER NOT NULL
    );",
    // 2 — Step 3: cloud save. No OAuth value is ever stored here (Credential
    // Manager only); these tables hold paths, hashes and Drive file ids.
    "CREATE TABLE game_save_configs (
        game_id          TEXT PRIMARY KEY NOT NULL REFERENCES games(id) ON DELETE CASCADE,
        -- Ludusavi / PCGamingWiki entry the paths came from, if any
        manifest_name    TEXT,
        -- JSON [{ template, source }]: portable templates (%APPDATA%/…, <install_dir>/…)
        paths_json       TEXT NOT NULL DEFAULT '[]',
        auto_backup      INTEGER NOT NULL DEFAULT 1,
        drive_folder_id  TEXT,
        -- content hash of the last uploaded snapshot: unchanged saves are not re-uploaded
        last_local_hash  TEXT,
        -- cheap (count/size/mtime) digest of the saves at the last backup
        last_fingerprint TEXT,
        last_backup_at   INTEGER,
        last_error       TEXT,
        updated_at       INTEGER NOT NULL
    );
    -- Local cache of the snapshots on Drive. No FK on game_id: a snapshot made
    -- before a reinstall may belong to no local game yet (unmatched).
    CREATE TABLE cloud_snapshots (
        id           TEXT PRIMARY KEY NOT NULL,
        game_id      TEXT NOT NULL,
        game_title   TEXT NOT NULL,
        folder_id    TEXT NOT NULL,
        file_name    TEXT NOT NULL,
        created_at   INTEGER NOT NULL,
        size_bytes   INTEGER NOT NULL,
        -- SHA-256 of the .tar.zst file (verified on download)
        sha256       TEXT NOT NULL,
        -- SHA-256 over the save files themselves
        content_hash TEXT NOT NULL,
        file_count   INTEGER NOT NULL
    );
    CREATE INDEX idx_cloud_snapshots_game ON cloud_snapshots(game_id, created_at DESC);
    CREATE TABLE cloud_settings (
        key   TEXT PRIMARY KEY NOT NULL,
        value TEXT NOT NULL
    );",
    // 3 — Step 3.1: games the user excludes from cloud save, and save folders
    // of games that are not in the library (`sa-…` ids, no `.exe`). Their
    // snapshots share `cloud_snapshots`, which has no FK on `game_id`.
    "ALTER TABLE game_save_configs ADD COLUMN ignored INTEGER NOT NULL DEFAULT 0;
    CREATE TABLE standalone_saves (
        id               TEXT PRIMARY KEY NOT NULL,
        title            TEXT NOT NULL,
        paths_json       TEXT NOT NULL DEFAULT '[]',
        drive_folder_id  TEXT,
        last_local_hash  TEXT,
        last_fingerprint TEXT,
        last_backup_at   INTEGER,
        last_error       TEXT,
        updated_at       INTEGER NOT NULL
    );",
    // 4 — Step 3.2: Steam patch notes. One row per game: the resolved app id
    // (NULL = the game has no Steam feed) and the cached, plain-text items.
    "CREATE TABLE game_news_cache (
        game_id      TEXT PRIMARY KEY NOT NULL REFERENCES games(id) ON DELETE CASCADE,
        -- normalized title the app id was resolved for: a rename resolves again
        title_key    TEXT NOT NULL,
        steam_app_id INTEGER,
        items_json   TEXT NOT NULL DEFAULT '[]',
        fetched_at   INTEGER NOT NULL
    );",
    // 5 — Step 3.4: starting Steam games through Steam, and remembering that
    // the exclusion from cloud save has been decided (by the user or by the
    // online-game check), so it is never decided again.
    "ALTER TABLE games ADD COLUMN steam_app_id INTEGER;
    ALTER TABLE games ADD COLUMN launch_via_steam INTEGER NOT NULL DEFAULT 0;
    UPDATE games SET launch_via_steam = 1 WHERE replace(install_dir, '/', '\\') LIKE '%\\steamapps\\common\\_%';
    ALTER TABLE game_save_configs ADD COLUMN ignore_decided INTEGER NOT NULL DEFAULT 0;
    -- Rows that exist were touched by the user or already hold save paths.
    UPDATE game_save_configs SET ignore_decided = 1;",
    // 6 — Step 3.5: news feeds. Items follow their source; the picture path is
    // a local copy (the remote address is only remembered to fetch it).
    "CREATE TABLE feeds (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        url TEXT NOT NULL UNIQUE,
        title TEXT NOT NULL,
        etag TEXT,
        last_modified TEXT,
        last_error TEXT,
        last_fetched_at INTEGER,
        added_at INTEGER NOT NULL
    );
    CREATE TABLE feed_items (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        feed_id INTEGER NOT NULL REFERENCES feeds(id) ON DELETE CASCADE,
        guid TEXT NOT NULL,
        title TEXT NOT NULL,
        summary TEXT NOT NULL DEFAULT '',
        url TEXT,
        image_url TEXT,
        image_path TEXT,
        published_at INTEGER,
        fetched_at INTEGER NOT NULL,
        read_at INTEGER,
        UNIQUE (feed_id, guid)
    );
    CREATE INDEX idx_feed_items_feed ON feed_items (feed_id, published_at DESC);
    CREATE TABLE feed_settings (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        interval_mins INTEGER NOT NULL DEFAULT 30,
        keywords_json TEXT NOT NULL DEFAULT '[]'
    );
    INSERT INTO feed_settings (id) VALUES (1);",
    // 7: feed enrichment — key-value details, download links, hidden titles.
    // Stored validators are cleared so the next refresh re-reads every source
    // (a 304 would keep old items without the new fields).
    "ALTER TABLE feed_items ADD COLUMN meta_json TEXT NOT NULL DEFAULT '[]';
    ALTER TABLE feed_items ADD COLUMN magnet TEXT;
    ALTER TABLE feed_items ADD COLUMN enclosure_url TEXT;
    ALTER TABLE feed_items ADD COLUMN enclosure_bytes INTEGER;
    ALTER TABLE feed_settings ADD COLUMN blocked_json TEXT NOT NULL DEFAULT '[]';
    UPDATE feeds SET etag = NULL, last_modified = NULL;",
    // 8: torrent client settings. NULL download_dir = `Downloads\Vanta Deck`,
    // resolved at run time so it follows the user's Downloads folder.
    "CREATE TABLE torrent_settings (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        download_dir TEXT,
        seed_on_complete INTEGER NOT NULL DEFAULT 0
    );
    INSERT INTO torrent_settings (id) VALUES (1);",
    // 9: the user's own Torznab indexer. NULL base_url = not set up; the API
    // key lives in Credential Manager, never here. `categories` = "2000,5000".
    "CREATE TABLE indexer_settings (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        base_url TEXT,
        categories TEXT NOT NULL DEFAULT ''
    );
    INSERT INTO indexer_settings (id) VALUES (1);",
    // 10: optional per-source search address, e.g. https://site/?s={query}&feed=rss2
    // (same host as the source; validated in Rust).
    "ALTER TABLE feeds ADD COLUMN search_url_template TEXT;",
    // 11: the Torznab indexer (migration 9) was removed; the source `{query}`
    // search replaced it. Migration 9 itself stays as published.
    "DROP TABLE indexer_settings;",
    // 12: speed limits in KiB/s; NULL = unlimited. Validated in Rust (torrent module).
    "ALTER TABLE torrent_settings ADD COLUMN download_limit_kbps INTEGER;
     ALTER TABLE torrent_settings ADD COLUMN upload_limit_kbps INTEGER;",
    // 13: the automation engine. `game_id` NULL = any game; a rule for a game
    // goes with the game. `action_json` is `automation::model::Action`. Logs
    // keep no FK (they outlive their rule) and are pruned to the last 100.
    // `automation_state` holds what must be undone after a crash (the power
    // plan that was active before a game started).
    "CREATE TABLE automation_rules (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        trigger_kind TEXT NOT NULL,
        game_id TEXT REFERENCES games(id) ON DELETE CASCADE,
        action_json TEXT NOT NULL,
        enabled INTEGER NOT NULL DEFAULT 1,
        created_at INTEGER NOT NULL
    );
    CREATE TABLE automation_logs (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        rule_id TEXT,
        rule_name TEXT,
        event TEXT NOT NULL,
        outcome TEXT NOT NULL,
        message TEXT NOT NULL,
        at INTEGER NOT NULL
    );
    CREATE TABLE automation_state (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );",
    // 14: lifetime counter of the maintenance center (one row): bytes freed by
    // cache cleans, how many cleans ran and when the last one finished.
    "CREATE TABLE maintenance_stats (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        freed_bytes_total INTEGER NOT NULL DEFAULT 0,
        clean_runs INTEGER NOT NULL DEFAULT 0,
        last_cleaned_at INTEGER
    );
    INSERT INTO maintenance_stats (id) VALUES (1);",
    // 15 — Step 4.4: games whose exe must start elevated (through the UAC
    // prompt, never the app itself), where each session came from
    // ('app' = started by Vanta Deck, 'external' = found running), and the
    // library's own settings (one row): passive capture of outside launches.
    "ALTER TABLE games ADD COLUMN run_as_admin INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE play_sessions ADD COLUMN source TEXT NOT NULL DEFAULT 'app';
    CREATE TABLE library_settings (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        capture_external INTEGER NOT NULL DEFAULT 1
    );
    INSERT INTO library_settings (id) VALUES (1);",
    // 16 — Step 4.5: finished downloads taken out of the torrent engine so it
    // lets go of their files (Windows file locks). `files_json` lists what was
    // downloaded, as `[{"path":"a/b.bin","bytes":1}]` relative to
    // `output_folder` (paths checked when the torrent was added).
    "CREATE TABLE completed_torrents (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        info_hash TEXT NOT NULL UNIQUE,
        name TEXT NOT NULL,
        total_bytes INTEGER NOT NULL,
        output_folder TEXT NOT NULL,
        files_json TEXT NOT NULL DEFAULT '[]',
        completed_at INTEGER NOT NULL
    );",
    // 17 — Step 5.1: game catalogs (Hydra-style JSON) the user adds. Items
    // follow their source; `item_key` (hash of title + upload date) keeps an
    // item's id across refreshes. `cover_key` = `core::title::normalize_title`
    // of `clean_title`, the key of `catalog_covers`. The FTS5 table mirrors
    // `title`/`clean_title` through triggers (external content, so the text is
    // stored once). Covers are shared by title and outlive their sources;
    // `not_found` is retried after 7 days (Rust).
    "CREATE TABLE catalog_sources (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        url TEXT NOT NULL UNIQUE,
        name TEXT NOT NULL,
        enabled INTEGER NOT NULL DEFAULT 1,
        etag TEXT,
        last_modified TEXT,
        item_count INTEGER NOT NULL DEFAULT 0,
        last_error TEXT,
        last_fetched_at INTEGER,
        created_at INTEGER NOT NULL
    );
    CREATE TABLE catalog_items (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        source_id INTEGER NOT NULL REFERENCES catalog_sources(id) ON DELETE CASCADE,
        item_key TEXT NOT NULL,
        title TEXT NOT NULL,
        clean_title TEXT NOT NULL,
        cover_key TEXT NOT NULL,
        version_hint TEXT,
        file_size TEXT,
        file_size_bytes INTEGER,
        magnet_uri TEXT,
        direct_uris_json TEXT NOT NULL DEFAULT '[]',
        upload_date TEXT,
        upload_ts INTEGER,
        UNIQUE (source_id, item_key)
    );
    CREATE INDEX idx_catalog_items_newest ON catalog_items (upload_ts DESC);
    CREATE INDEX idx_catalog_items_source ON catalog_items (source_id, upload_ts DESC);
    CREATE INDEX idx_catalog_items_cover ON catalog_items (cover_key);
    CREATE VIRTUAL TABLE catalog_items_fts USING fts5(
        title, clean_title,
        content = 'catalog_items', content_rowid = 'id',
        tokenize = 'unicode61 remove_diacritics 2'
    );
    CREATE TRIGGER catalog_items_fts_insert AFTER INSERT ON catalog_items BEGIN
        INSERT INTO catalog_items_fts (rowid, title, clean_title) VALUES (new.id, new.title, new.clean_title);
    END;
    CREATE TRIGGER catalog_items_fts_delete AFTER DELETE ON catalog_items BEGIN
        INSERT INTO catalog_items_fts (catalog_items_fts, rowid, title, clean_title) VALUES ('delete', old.id, old.title, old.clean_title);
    END;
    CREATE TRIGGER catalog_items_fts_update AFTER UPDATE OF title, clean_title ON catalog_items BEGIN
        INSERT INTO catalog_items_fts (catalog_items_fts, rowid, title, clean_title) VALUES ('delete', old.id, old.title, old.clean_title);
        INSERT INTO catalog_items_fts (rowid, title, clean_title) VALUES (new.id, new.title, new.clean_title);
    END;
    CREATE TABLE catalog_covers (
        normalized_title TEXT PRIMARY KEY NOT NULL,
        steam_app_id INTEGER,
        image_path TEXT,
        status TEXT NOT NULL CHECK (status IN ('found', 'not_found')),
        checked_at INTEGER NOT NULL
    );",
    // 18 — Step 5.2: the last refresh error's code (`core::error::ErrorCode`
    // as JSON: `{"code":"net.status","params":{"status":403}}`), so the
    // frontend words it in the interface language. `last_error` keeps the
    // Turkish text for errors without a code. NULL with `last_error`.
    "ALTER TABLE catalog_sources ADD COLUMN last_error_code TEXT;",
    // 19 — Step 5.3: the RSS feed module (migrations 6, 7, 10) was removed;
    // the JSON catalog replaced it. Covers recorded as missing are forgotten
    // once, so the improved Steam lookup gets to try them.
    "DROP TABLE IF EXISTS feed_items;
    DROP TABLE IF EXISTS feeds;
    DROP TABLE IF EXISTS feed_settings;
    DELETE FROM catalog_covers WHERE status = 'not_found';",
    // 20 — Step 6.1: the user's own notes on a game (≤ 10 000 characters,
    // checked in Rust; `games.launch_args` exists since migration 1) and the
    // technical summary from PCGamingWiki, one row per game, reused for 7 days
    // (Rust). `not_found` = the wiki answered and has no such page; a failed
    // request is never stored.
    "ALTER TABLE games ADD COLUMN notes TEXT NOT NULL DEFAULT '';
    CREATE TABLE game_pcgw_cache (
        game_id    TEXT PRIMARY KEY NOT NULL REFERENCES games(id) ON DELETE CASCADE,
        page_title TEXT,
        page_url   TEXT,
        engine     TEXT,
        ultrawide  TEXT CHECK (ultrawide IN ('true', 'hackable', 'false', 'unknown')),
        high_fps   TEXT CHECK (high_fps IN ('true', 'hackable', 'false', 'unknown')),
        hdr        TEXT CHECK (hdr IN ('true', 'hackable', 'false', 'unknown')),
        controller TEXT CHECK (controller IN ('full', 'partial', 'false', 'unknown')),
        status     TEXT NOT NULL CHECK (status IN ('found', 'not_found')),
        checked_at INTEGER NOT NULL
    );",
    // 21 — Step 7.2: games that closed and whose saves are owed a backup. A
    // row is written before the wait that follows a game's exit and goes once
    // a backup of that game succeeded (or found nothing new), so closing the
    // app meanwhile no longer loses it. `requested` = an automation rule asked
    // for it: the automatic-backup switches do not apply.
    "CREATE TABLE cloud_owed_backups (
        game_id   TEXT PRIMARY KEY NOT NULL REFERENCES games(id) ON DELETE CASCADE,
        requested INTEGER NOT NULL DEFAULT 0,
        owed_at   INTEGER NOT NULL
    );",
    // 22 — Step 7.3: when a finished download was last installed (a run that
    // ended as `completed`) and into which folder, so its card still says so
    // after a restart. Both NULL = never, as far as Vanta Deck knows.
    "ALTER TABLE completed_torrents ADD COLUMN installed_at INTEGER;
    ALTER TABLE completed_torrents ADD COLUMN install_dir TEXT;",
    // 23 — Step 7.4: covers recorded as missing are forgotten once more: the
    // second Steam search now also understands bundles.
    "DELETE FROM catalog_covers WHERE status = 'not_found';",
    // 24 — Step 8.1: the DNS profile picked last (one row) with the user's own
    // servers, and per adapter (by GUID: its index can change) what it used
    // before Vanta Deck changed it. `previous_json` = its own static servers
    // (empty lists = automatic), `applied_json` = what Vanta Deck set,
    // `doh_before_json` = what Windows' DoH list said about those servers, so
    // going back to automatic leaves nothing of ours behind.
    "CREATE TABLE network_settings (
        id          INTEGER PRIMARY KEY CHECK (id = 1),
        profile     TEXT NOT NULL DEFAULT 'cloudflare',
        custom_json TEXT
    );
    INSERT INTO network_settings (id) VALUES (1);
    CREATE TABLE network_dns_backups (
        interface_guid  TEXT PRIMARY KEY NOT NULL COLLATE NOCASE,
        previous_json   TEXT NOT NULL,
        applied_json    TEXT NOT NULL,
        doh_before_json TEXT NOT NULL DEFAULT '[]',
        saved_at        INTEGER NOT NULL
    );",
    // 25 — Step 8.2b: the DPI engine's settings (one row) and what differs
    // from its built-in domain lists: the user's own names, and built-in ones
    // they switched off (`is_builtin = 1, enabled = 0`). `stopped_by_rule` =
    // an automation rule stopped the running service for a game; it is started
    // again when that game closes, or at the next start after a crash.
    "CREATE TABLE network_dpi_settings (
        id                INTEGER PRIMARY KEY CHECK (id = 1),
        profile           TEXT NOT NULL DEFAULT 'turkey_balanced',
        scope_mode        TEXT NOT NULL DEFAULT 'list_only' CHECK (scope_mode IN ('list_only', 'all_except_excluded')),
        auto_learn        INTEGER NOT NULL DEFAULT 1,
        quic_drop         INTEGER NOT NULL DEFAULT 0,
        discord_udp_voice INTEGER NOT NULL DEFAULT 0,
        start_on_boot     INTEGER NOT NULL DEFAULT 0,
        stopped_by_rule   INTEGER NOT NULL DEFAULT 0
    );
    INSERT INTO network_dpi_settings (id) VALUES (1);
    CREATE TABLE network_dpi_domains (
        domain     TEXT NOT NULL COLLATE NOCASE,
        tier       TEXT NOT NULL CHECK (tier IN ('exclude', 'include')),
        is_builtin INTEGER NOT NULL DEFAULT 0,
        enabled    INTEGER NOT NULL DEFAULT 1,
        PRIMARY KEY (domain, is_builtin)
    );",
    // 26 — Step 9.0: folders the user called "not a game". Scans leave them
    // and everything below them out until they are taken off this list.
    "CREATE TABLE library_ignored_paths (
        id       INTEGER PRIMARY KEY,
        path     TEXT NOT NULL UNIQUE COLLATE NOCASE,
        added_at INTEGER NOT NULL
    );",
    // 27 — Step 9.2: fan profiles. The five ready-made ones are
    // `vanta_hw_service::profiles`; `hardware_fan_configs` holds only the fans
    // the user set differently in one of them (`settings_json` = that crate's
    // `FanSettings`), `hardware_fans` the names and the empty sockets. `bios`
    // never has a row in `hardware_fan_configs`: it always means "the BIOS's".
    "CREATE TABLE hardware_fan_profiles (
        id       TEXT PRIMARY KEY,
        name     TEXT NOT NULL,
        position INTEGER NOT NULL
    );
    INSERT INTO hardware_fan_profiles (id, name, position) VALUES
        ('bios', 'BIOS', 0), ('silent', 'Sessiz', 1), ('balanced', 'Dengeli', 2), ('gaming', 'Oyun', 3), ('max', 'Maksimum', 4);
    CREATE TABLE hardware_settings (
        id             INTEGER PRIMARY KEY CHECK (id = 1),
        active_profile TEXT NOT NULL DEFAULT 'bios' REFERENCES hardware_fan_profiles(id)
    );
    INSERT INTO hardware_settings (id) VALUES (1);
    CREATE TABLE hardware_fan_configs (
        profile_id    TEXT NOT NULL CHECK (profile_id <> 'bios') REFERENCES hardware_fan_profiles(id) ON DELETE CASCADE,
        fan_id        TEXT NOT NULL,
        settings_json TEXT NOT NULL,
        PRIMARY KEY (profile_id, fan_id)
    );
    CREATE TABLE hardware_fans (
        fan_id TEXT PRIMARY KEY,
        name   TEXT,
        hidden INTEGER NOT NULL DEFAULT 0
    );",
    // 28 — Step 10.1: a fan's place in the list (NULL: after the placed ones),
    // "must not be stopped" (`repo::config_of` turns it into settings the
    // service already knows), and the curve a fan on a fixed speed goes back
    // to (`Vec<CurvePoint>`).
    "ALTER TABLE hardware_fans ADD COLUMN position INTEGER;
    ALTER TABLE hardware_fans ADD COLUMN protected INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE hardware_fan_configs ADD COLUMN curve_json TEXT;",
    // 29 — Step 11.2: which title cleaning a source's entries went through
    // (`title_clean::CLEANER_VERSION`; older ones are cleaned again once), and
    // covers recorded as missing are forgotten for the new Steam searches.
    "ALTER TABLE catalog_sources ADD COLUMN cleaner_version INTEGER NOT NULL DEFAULT 0;
    DELETE FROM catalog_covers WHERE status = 'not_found';",
    // 30 — Step 11.3: the install engine (by its SHA-256) that could not unpack
    // this download; the same engine stops at the same byte every time, so the
    // dialog starts with the wizard until another engine version ships.
    "ALTER TABLE completed_torrents ADD COLUMN engine_failed TEXT;",
    // 31 — Step 15.9.1: when a game was found to be gone from this PC (removed
    // in Steam). Its record is kept with its playtime and notes but belongs to
    // no list until the game is back: whoever lists games asks for NULL.
    "ALTER TABLE games ADD COLUMN gone_at INTEGER;",
    // 32 — Step 16.1: the updater's setting (one row): look for a new version
    // on its own (30 s after start, then every 6 hours).
    "CREATE TABLE update_settings (
        id         INTEGER PRIMARY KEY CHECK (id = 1),
        auto_check INTEGER NOT NULL DEFAULT 1
    );
    INSERT INTO update_settings (id) VALUES (1);",
    // 33 — Step 16.4: playtime totals of the game folders on Drive, from their
    // `playtime.json` (`cloud_save::playtime`), so an unmatched backup shows
    // how much it was played without a download. A cache like
    // `cloud_snapshots`: rebuilt by a Drive scan, cleared on disconnect.
    "CREATE TABLE cloud_playtime (
        folder_id  TEXT PRIMARY KEY,
        total_secs INTEGER NOT NULL,
        sessions   INTEGER NOT NULL
    );",
    // 34 — Step D5: which version of the tone finder (`library::artwork::
    // TONE_VERSION`) worked out `accent_color`, the game's own tone. Older
    // ones are worked out again once, from the pictures already cached.
    "ALTER TABLE games ADD COLUMN tone_version INTEGER NOT NULL DEFAULT 0;",
    // 35 — Step 16 F1: games of other stores (`library::stores`), found from
    // the stores' own records. `store` is 'epic' | 'gog' | 'ubisoft' | 'xbox'
    // (Steam keeps `steam_app_id` / `launch_via_steam`); `store_id` is that
    // store's id ('namespace:item:app', a number, 'PFN!AppId'). One record
    // per store game; a scanned game takes its store when it is found later.
    "ALTER TABLE games ADD COLUMN store TEXT;
     ALTER TABLE games ADD COLUMN store_id TEXT;
     ALTER TABLE games ADD COLUMN launch_via_store INTEGER NOT NULL DEFAULT 0;
     CREATE UNIQUE INDEX games_store_key ON games(store, store_id) WHERE store IS NOT NULL;",
    // 36 — Step 16.17 "Kur ve unut": a download the user marked to install
    // by itself once it finishes (`torrent::autopilot`), by its torrent.
    // `state` is 'pending' (downloading) | 'queued' | 'running' |
    // 'needsWizard' | 'stopped' (with `stop`); a plan whose chain ended
    // cleanly is deleted. `setup_wiped_at`: the downloaded files were
    // deleted after a verified install, the record (and its install) stays.
    "CREATE TABLE install_plans (
        info_hash    TEXT PRIMARY KEY,
        install_root TEXT NOT NULL,
        wipe_setup   INTEGER NOT NULL,
        sleep_after  INTEGER NOT NULL,
        created_at   INTEGER NOT NULL,
        state        TEXT NOT NULL DEFAULT 'pending',
        stop         TEXT
    );
    ALTER TABLE completed_torrents ADD COLUMN setup_wiped_at INTEGER;",
    // 37 — Step 16.19 "Oyun durumu": what the user says about a game,
    // 'playing' | 'finished' | 'dropped' (`library::PlayState`), and since
    // when. Only the user sets it; NULL = nothing said.
    "ALTER TABLE games ADD COLUMN play_state TEXT;
     ALTER TABLE games ADD COLUMN play_state_at INTEGER;",
    // 38 — one game in several copies (`library::copies`), and Steam's own
    // playtime. Only adds: no row that is there changes.
    // `play_sessions.steam_app`: the Steam app that counted the session too,
    // 0 = Steam did not, NULL = as its copy is now (`store_roots::steam_mark`).
    // `games.origin`: who packed a game without a store ('fitgirl', 'dodi'…).
    // `kept_copies` / `kept_sessions`: the hours of a game whose record was
    // deleted, under the id it had; `source` is its store or origin.
    // `copy_answers`: are these two the same game? `a` and `b` are nodes
    // ('steam:<app id>' or a copy's id), `a` the smaller one.
    // `steam_playtime`: what Steam counted (`secs`) and how much of our own
    // recorded time is in it already (`own_secs`).
    // `steam_accounts_json`: the accounts the user picked for that.
    "ALTER TABLE play_sessions ADD COLUMN steam_app INTEGER;
    ALTER TABLE games ADD COLUMN origin TEXT;
    CREATE TABLE kept_copies (
        id           TEXT PRIMARY KEY NOT NULL,
        title        TEXT NOT NULL,
        source       TEXT,
        steam_app_id INTEGER,
        removed_at   INTEGER NOT NULL
    );
    CREATE TABLE kept_sessions (
        copy_id       TEXT NOT NULL REFERENCES kept_copies(id) ON DELETE CASCADE,
        started_at    INTEGER NOT NULL,
        ended_at      INTEGER NOT NULL,
        duration_secs INTEGER NOT NULL,
        source        TEXT NOT NULL,
        steam_app     INTEGER
    );
    CREATE INDEX idx_kept_sessions_copy ON kept_sessions(copy_id);
    CREATE TABLE copy_answers (
        a           TEXT NOT NULL,
        b           TEXT NOT NULL,
        same        INTEGER NOT NULL,
        answered_at INTEGER NOT NULL,
        PRIMARY KEY (a, b),
        CHECK (a < b)
    );
    CREATE TABLE steam_playtime (
        app_id   INTEGER PRIMARY KEY,
        secs     INTEGER NOT NULL,
        own_secs INTEGER NOT NULL
    );
    ALTER TABLE library_settings ADD COLUMN steam_accounts_json TEXT NOT NULL DEFAULT '[]';",
    // 39 — When the automatic picture lookup last got every source's answer
    // for a game (`library::store_art`). NULL: it never did — added before
    // pictures came without a key, or while offline — so a game without any
    // picture is looked up once at the next start. A picture the user removed
    // does not come back by itself: setting or removing one counts as an
    // answer (`repo::set_artwork`), and so does what a game already had.
    "ALTER TABLE games ADD COLUMN art_looked_at INTEGER;
     UPDATE games SET art_looked_at = updated_at
      WHERE steamgriddb_id IS NOT NULL OR cover_path IS NOT NULL OR hero_path IS NOT NULL OR logo_path IS NOT NULL;",
    // 40 — The desktop shortcut Vanta made for a game (`library::shortcut`):
    // where the file is, so that it goes with the game and its picture follows
    // a move. And the same wish in a "Bitince kur" plan.
    "CREATE TABLE game_shortcuts (
        game_id TEXT PRIMARY KEY REFERENCES games(id) ON DELETE CASCADE,
        path    TEXT NOT NULL
    );
    ALTER TABLE install_plans ADD COLUMN shortcut INTEGER NOT NULL DEFAULT 0;",
    // 41 — A game taken out of the library keeps more than its hours: its
    // notes and what else the user said about it (`library::repo::remove_game`),
    // and which copy it was (`exe_path`, a store's `store_id`), so that the
    // same one added again is that record again. NULL: kept before this.
    "ALTER TABLE kept_copies ADD COLUMN exe_path TEXT COLLATE NOCASE;
    ALTER TABLE kept_copies ADD COLUMN store_id TEXT;
    ALTER TABLE kept_copies ADD COLUMN notes TEXT NOT NULL DEFAULT '';
    ALTER TABLE kept_copies ADD COLUMN launch_args TEXT NOT NULL DEFAULT '';
    ALTER TABLE kept_copies ADD COLUMN play_state TEXT;
    ALTER TABLE kept_copies ADD COLUMN play_state_at INTEGER;
    ALTER TABLE kept_copies ADD COLUMN is_favorite INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE kept_copies ADD COLUMN run_as_admin INTEGER NOT NULL DEFAULT 0;",
    // 42 — The optional ClawdStage module (`modules::clawdstage`): switched on
    // or off, the user's consent to its hooks and whether it was told, the
    // pause while a game runs, and whether it ended properly the last time.
    // The card's settings and the names of projects are never stored here.
    "CREATE TABLE clawdstage_settings (
        id             INTEGER PRIMARY KEY CHECK (id = 1),
        enabled        INTEGER NOT NULL DEFAULT 0,
        agreed         INTEGER NOT NULL DEFAULT 0,
        told           INTEGER NOT NULL DEFAULT 0,
        pause_in_games INTEGER NOT NULL DEFAULT 1,
        unclean        INTEGER NOT NULL DEFAULT 0
    );
    INSERT INTO clawdstage_settings (id) VALUES (1);",
    // 43 — The newest ClawdStage the user was told of: one notice per version.
    "ALTER TABLE clawdstage_settings ADD COLUMN update_told TEXT NOT NULL DEFAULT '';",
    // 44 — The catalog's own source, read by a tool (`modules::catalog::tool`,
    // which adds its row itself), beside the JSON catalogs. `cover_url`: the
    // site's own picture, for games Steam does not have. `switched_off`: how
    // many JSON catalogs the first reading switched off, until the user has
    // seen it.
    "ALTER TABLE catalog_sources ADD COLUMN kind TEXT NOT NULL DEFAULT 'json' CHECK (kind IN ('json', 'fitgirl'));
    ALTER TABLE catalog_items ADD COLUMN cover_url TEXT;
    CREATE TABLE catalog_tool (
        id            INTEGER PRIMARY KEY CHECK (id = 1),
        first_read_at INTEGER,
        next_run_at   INTEGER NOT NULL DEFAULT 0,
        switched_off  INTEGER NOT NULL DEFAULT 0
    );
    INSERT INTO catalog_tool (id) VALUES (1);",
    // 45 — The room a game takes once installed, at most (the catalog's own source).
    "ALTER TABLE catalog_items ADD COLUMN installed_bytes INTEGER;",
    // 46 — The folder films and series are downloaded into; NULL = the one
    // every download goes into.
    "ALTER TABLE torrent_settings ADD COLUMN media_dir TEXT;",
    // 47 — The player (`modules::media::player`): the place in every film, the
    // languages picked while watching something of a download, and the settings.
    // `film` is a hash of the torrent and the file's name in it: no title and no
    // path is stored. `finished`: played to its credits the last time;
    // `watched`: at least once. `ready`: both programs were here the last time.
    "CREATE TABLE player_positions (
        film     TEXT PRIMARY KEY,
        position REAL NOT NULL,
        duration REAL,
        finished INTEGER NOT NULL DEFAULT 0,
        watched  INTEGER NOT NULL DEFAULT 0,
        at       INTEGER NOT NULL
    ) WITHOUT ROWID;
    CREATE TABLE player_choices (
        series   TEXT PRIMARY KEY,
        audio    TEXT,
        subtitle TEXT
    ) WITHOUT ROWID;
    CREATE TABLE player_settings (
        id                INTEGER PRIMARY KEY CHECK (id = 1),
        audio             TEXT NOT NULL DEFAULT '',
        subtitles         TEXT NOT NULL DEFAULT 'app',
        hdr_off           INTEGER NOT NULL DEFAULT 0,
        media_controls    INTEGER NOT NULL DEFAULT 1,
        subtitle_scale    REAL NOT NULL DEFAULT 1,
        subtitle_position REAL NOT NULL DEFAULT 100,
        ready             INTEGER NOT NULL DEFAULT 0
    );
    INSERT INTO player_settings (id) VALUES (1);",
    // 48 — "Tell me when it is ready": films that still arrive and whose user
    // wants to hear once they can be watched without a break. A row goes when
    // that was said. `listed`: the file's name in its torrent.
    "CREATE TABLE player_calls (
        film      TEXT PRIMARY KEY,
        info_hash TEXT NOT NULL,
        listed    TEXT NOT NULL,
        at        INTEGER NOT NULL
    ) WITHOUT ROWID;",
    // 49 — The library of films and series (`modules::media::library`): what
    // there is, and what somebody decided about it. What a file's name says is
    // read again every time and not kept. `by_user`: nothing writes over it.
    // `media_names`: files called this belong to that title. `media_packs`: a
    // download (its info hash), also after it left the list (`disk`). A file's
    // id is the player's. `whole`: it was there whole once; `gone_at`: it is
    // not there any more, and what was watched and corrected stays. The
    // numbers of a file are only filled when somebody said them. `seconds`: how
    // long it says it is; 0: it was read and says nothing.
    "CREATE TABLE media_titles (
        id       TEXT PRIMARY KEY,
        kind     TEXT NOT NULL CHECK (kind IN ('film', 'series')),
        anime    INTEGER NOT NULL DEFAULT 0,
        name     TEXT NOT NULL,
        year     INTEGER,
        by_user  INTEGER NOT NULL DEFAULT 0,
        added_at INTEGER NOT NULL
    ) WITHOUT ROWID;
    CREATE TABLE media_names (
        name_key TEXT NOT NULL,
        kind     TEXT NOT NULL CHECK (kind IN ('film', 'series')),
        year     INTEGER NOT NULL DEFAULT 0,
        title    TEXT NOT NULL REFERENCES media_titles(id) ON DELETE CASCADE,
        by_user  INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (name_key, kind, year)
    ) WITHOUT ROWID;
    CREATE INDEX media_names_title ON media_names(title);
    CREATE TABLE media_packs (
        id     TEXT PRIMARY KEY,
        origin TEXT NOT NULL CHECK (origin IN ('download', 'disk')),
        name   TEXT NOT NULL
    ) WITHOUT ROWID;
    CREATE TABLE media_files (
        id         TEXT PRIMARY KEY,
        pack       TEXT NOT NULL REFERENCES media_packs(id) ON DELETE CASCADE,
        listed     TEXT NOT NULL,
        path       TEXT NOT NULL,
        bytes      INTEGER NOT NULL,
        role       TEXT NOT NULL CHECK (role IN ('video', 'subtitle')),
        whole      INTEGER NOT NULL DEFAULT 0,
        title      TEXT REFERENCES media_titles(id) ON DELETE SET NULL,
        by_user    INTEGER NOT NULL DEFAULT 0,
        season     INTEGER,
        episode    INTEGER,
        extra      INTEGER NOT NULL DEFAULT 0,
        added_at   INTEGER NOT NULL,
        gone_at    INTEGER,
        seconds    INTEGER
    ) WITHOUT ROWID;
    CREATE INDEX media_files_pack ON media_files(pack);
    CREATE INDEX media_files_title ON media_files(title);
    -- `finished` only because somebody said so: the place is still one to go on from.
    ALTER TABLE player_positions ADD COLUMN by_user INTEGER NOT NULL DEFAULT 0;",
    // 50 — Folders with films that were in no download. The film folder of the
    // downloads is none of these: it is read by itself. `root`: the folder a
    // pack was found in. `shares_folder`: other films lie beside it.
    // `left_out`: not in the list though it is there, because its folder was
    // taken off the list or because somebody did not want it; what was watched
    // and corrected stays for the day it comes back.
    "CREATE TABLE media_roots (
        id       INTEGER PRIMARY KEY,
        path     TEXT NOT NULL UNIQUE COLLATE NOCASE,
        added_at INTEGER NOT NULL
    );
    ALTER TABLE media_packs ADD COLUMN root INTEGER REFERENCES media_roots(id) ON DELETE SET NULL;
    ALTER TABLE media_packs ADD COLUMN shares_folder INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE media_files ADD COLUMN left_out TEXT CHECK (left_out IN ('folder', 'user'));",
    // 51 — Who said that a title is an anime, and folders whose films all are.
    // Until now only somebody could have said it of a title. A folder is named
    // by its path: it may lie inside one that is read, and have no row there.
    "ALTER TABLE media_titles ADD COLUMN anime_by_user INTEGER NOT NULL DEFAULT 0;
    UPDATE media_titles SET anime_by_user = 1 WHERE anime = 1;
    CREATE TABLE media_anime_folders (
        path  TEXT NOT NULL PRIMARY KEY COLLATE NOCASE,
        anime INTEGER NOT NULL
    );",
    // 52 — The watch catalog (`modules::watch_catalog`): what the user's own
    // program lists, and how its last run went. `id` is the program's.
    // `genres`, `seasons`: JSON; a season and an episode may have a magnet of
    // their own. `cover_missing_at`: there was no picture at `cover_url` then.
    "CREATE TABLE watch_entries (
        id               TEXT PRIMARY KEY,
        kind             TEXT NOT NULL CHECK (kind IN ('film', 'series')),
        anime            INTEGER NOT NULL DEFAULT 0,
        name             TEXT NOT NULL,
        original_name    TEXT,
        year             INTEGER,
        genres           TEXT NOT NULL DEFAULT '[]',
        seconds          INTEGER,
        summary          TEXT,
        cover_url        TEXT,
        cover_path       TEXT,
        cover_missing_at INTEGER,
        added_at         INTEGER NOT NULL,
        magnet           TEXT,
        seasons          TEXT NOT NULL DEFAULT '[]'
    ) WITHOUT ROWID;
    CREATE TABLE watch_source (
        id              INTEGER PRIMARY KEY CHECK (id = 1),
        first_read_at   INTEGER,
        next_run_at     INTEGER NOT NULL DEFAULT 0,
        cursor          TEXT,
        last_error      TEXT,
        last_error_code TEXT
    );
    INSERT INTO watch_source (id) VALUES (1);",
];

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
}

impl Db {
    /// Opens the database file at `path`, configures it and migrates it.
    pub fn open(path: &Path) -> AppResult<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "journal_size_limit", LOG_LIMIT)?;
        keep_copy(&conn, path);
        let db = Self::configure(conn)?;
        // SQLite's advice for a connection that lives as long as the app: look
        // at every table once at open, then again before it closes (`finish`).
        db.optimize("PRAGMA optimize=0x10002;");
        Ok(db)
    }

    /// SQLite's own upkeep of the query planner's statistics. It limits its
    /// own work (since 3.46) and does nothing when nothing changed; a failure
    /// only costs speed, so it is logged and forgotten.
    fn optimize(&self, sql: &'static str) {
        let done = self.run_blocking(|conn| {
            conn.execute_batch(sql)?;
            Ok(())
        });
        if let Err(err) = done {
            tracing::warn!(error = %err, "database upkeep failed");
        }
    }

    /// The last work on the database, once everything else has written: upkeep,
    /// then the log beside the file is written into the file and emptied. The
    /// process ends without closing the connection, so SQLite would leave it.
    /// Waits at most `limit` and says whether it is done; cut off half-way,
    /// nothing is lost: the next start goes on from the log.
    pub fn finish(&self, limit: Duration) -> bool {
        let started = Instant::now();
        let (done, finished) = mpsc::channel();
        let db = self.clone();
        let spawned = std::thread::Builder::new().name("db-finish".into()).spawn(move || {
            db.optimize("PRAGMA optimize;");
            let emptied = db.run_blocking(|conn| {
                let busy: i64 = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
                Ok(busy == 0)
            });
            drop(db);
            // Nobody listens any more after `limit`.
            let _late = done.send(emptied);
        });
        if let Err(err) = spawned {
            tracing::warn!(error = %err, "no thread to write out the database");
            return false;
        }
        let ms = || u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        match finished.recv_timeout(limit) {
            Ok(Ok(true)) => {
                tracing::info!(ms = ms(), "the database is written out");
                return true;
            }
            Ok(Ok(false)) => tracing::warn!("the database is in use elsewhere; its log stays"),
            Ok(Err(err)) => tracing::warn!(error = %err, "could not write out the database; its log stays"),
            Err(_) => tracing::warn!(ms = ms(), "writing out the database took too long; its log stays"),
        }
        false
    }

    /// A private in-memory database with the full schema, for tests.
    #[cfg(test)]
    pub fn open_in_memory() -> AppResult<Self> {
        Self::configure(Connection::open_in_memory()?)
    }

    fn configure(mut conn: Connection) -> AppResult<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(Duration::from_secs(5))?;
        migrate(&mut conn)?;
        Ok(Self { conn: Arc::new(Mutex::new(conn)) })
    }

    /// Runs `f` on the blocking pool with exclusive access to the connection.
    pub async fn run<T, F>(&self, f: F) -> AppResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> AppResult<T> + Send + 'static,
    {
        let db = self.clone();
        tauri::async_runtime::spawn_blocking(move || db.run_blocking(f)).await?
    }

    /// Runs `f` on the calling thread. Only for code that is already off the
    /// async runtime (blocking tasks, tests).
    pub fn run_blocking<T>(&self, f: impl FnOnce(&mut Connection) -> AppResult<T>) -> AppResult<T> {
        // A panic inside a previous closure cannot leave SQLite half-written
        // (statements are atomic, transactions roll back on drop), so a
        // poisoned lock is safe to reuse.
        let mut conn = self.conn.lock().unwrap_or_else(PoisonError::into_inner);
        f(&mut conn)
    }
}

/// Runs `f` with every commit waiting until it is on the disk. Otherwise a
/// commit may sit in Windows' cache for a moment (`synchronous = NORMAL`): a
/// power cut then brings back the state before it, which is harmless unless
/// something was deleted because of it.
pub fn durably<T>(conn: &mut Connection, f: impl FnOnce(&mut Connection) -> AppResult<T>) -> AppResult<T> {
    let usual: i64 = conn.pragma_query_value(None, "synchronous", |r| r.get(0))?;
    conn.pragma_update(None, "synchronous", "FULL")?;
    let result = f(conn);
    if let Err(err) = conn.pragma_update(None, "synchronous", usual) {
        tracing::warn!(error = %err, "could not switch the database back to its usual sync mode");
    }
    result
}

/// Keeps the database as it is before migrations change it, in one file beside
/// it (`vanta-deck.before-update.db`) that replaces the copy of the update
/// before. Only when there is something to migrate and to lose. A copy that
/// cannot be made (a full drive) is logged and does not keep the app from starting.
fn keep_copy(conn: &Connection, path: &Path) {
    let copy = path.with_extension("before-update.db");
    let making = path.with_extension("before-update.tmp");
    let kept = (|| -> AppResult<Option<usize>> {
        let applied = applied(conn)?;
        if applied == 0 || applied >= MIGRATIONS.len() {
            return Ok(None);
        }
        // `VACUUM INTO` refuses a file that is there: one left by a start that was cut off.
        if making.exists() {
            std::fs::remove_file(&making)?;
        }
        conn.execute("VACUUM INTO ?1", [making.to_string_lossy()])?;
        // SQLite does not wait for the disk here; the older copy goes only for a whole one.
        std::fs::File::options().write(true).open(&making)?.sync_all()?;
        std::fs::rename(&making, &copy)?;
        Ok(Some(applied))
    })();
    match kept {
        Ok(None) => {}
        Ok(Some(version)) => tracing::info!(version, "database copied before it is migrated"),
        Err(err) => {
            tracing::warn!(error = %err, "could not copy the database before migrating it");
            // Best effort: half a copy is no use, and the next one starts by removing it.
            let _ = std::fs::remove_file(&making);
        }
    }
}

/// How many migrations the database has had.
fn applied(conn: &Connection) -> AppResult<usize> {
    let current: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    Ok(usize::try_from(current).unwrap_or(0))
}

/// Applies every migration newer than the stored `user_version` in one
/// transaction together with the new version: when one of them fails, the
/// database stays as it was, and so does the copy the next start makes of it
/// ([`keep_copy`]).
fn migrate(conn: &mut Connection) -> AppResult<()> {
    let applied = applied(conn)?;
    if applied > MIGRATIONS.len() {
        tracing::warn!(version = applied, known = MIGRATIONS.len(), "the database was changed by a newer version; using it as it is");
    }
    let pending = MIGRATIONS.get(applied..).unwrap_or_default();
    if pending.is_empty() {
        return Ok(());
    }
    let version = i64::try_from(MIGRATIONS.len()).unwrap_or(i64::MAX);
    let tx = conn.transaction()?;
    for sql in pending {
        tx.execute_batch(sql)?;
    }
    tx.pragma_update(None, "user_version", version)?;
    tx.commit()?;
    tracing::info!(from = applied, version, "database migrated");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    fn user_version(db: &Db) -> AppResult<i64> {
        db.run_blocking(|c| Ok(c.pragma_query_value(None, "user_version", |r| r.get(0))?))
    }

    fn latest() -> i64 {
        i64::try_from(MIGRATIONS.len()).unwrap_or(0)
    }

    fn insert_game(c: &Connection, id: &str, exe: &str) -> rusqlite::Result<usize> {
        c.execute(
            "INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at)
             VALUES (?1, 'T', ?2, 'C:\\G', 0, 0)",
            params![id, exe],
        )
    }

    #[test]
    fn fresh_database_reaches_latest_version() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        assert_eq!(user_version(&db)?, latest());
        Ok(())
    }

    #[test]
    fn migrating_twice_is_a_no_op() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            insert_game(c, "a", "C:\\G\\a.exe")?;
            migrate(c)
        })?;
        assert_eq!(user_version(&db)?, latest());
        let count: i64 = db.run_blocking(|c| Ok(c.query_row("SELECT COUNT(*) FROM games", [], |r| r.get(0))?))?;
        assert_eq!(count, 1);
        Ok(())
    }

    #[test]
    fn an_existing_step_3_database_gains_the_ignored_flag() -> AppResult<()> {
        let mut conn = Connection::open_in_memory()?;
        conn.execute_batch(MIGRATIONS[0])?;
        conn.execute_batch(MIGRATIONS[1])?;
        conn.pragma_update(None, "user_version", 2)?;
        insert_game(&conn, "a", "C:\\G\\a.exe")?;
        conn.execute("INSERT INTO game_save_configs (game_id, updated_at) VALUES ('a', 0)", [])?;
        migrate(&mut conn)?;
        let ignored: i64 = conn.query_row("SELECT ignored FROM game_save_configs WHERE game_id = 'a'", [], |r| r.get(0))?;
        assert_eq!(ignored, 0);
        Ok(())
    }

    #[test]
    fn a_library_from_before_the_kept_hours_stays_as_it_was() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let before = MIGRATIONS.iter().position(|sql| sql.contains("CREATE TABLE kept_copies")).unwrap_or_default();
        for sql in &MIGRATIONS[..before] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", i64::try_from(before).unwrap_or(0))?;
        insert_game(&conn, "g", "D:\\S\\steamapps\\common\\Hades\\h.exe")?;
        conn.execute("UPDATE games SET steam_app_id = 1145360, total_playtime_secs = 60, updated_at = 7", [])?;
        conn.execute("INSERT INTO play_sessions (game_id, started_at, ended_at, duration_secs) VALUES ('g', 1, 61, 60)", [])?;
        conn.execute("UPDATE library_settings SET capture_external = 0", [])?;
        let db = Db::configure(conn)?;
        assert_eq!(user_version(&db)?, latest());
        db.run_blocking(|c| {
            let game: (i64, i64, i64, Option<String>) =
                c.query_row("SELECT steam_app_id, total_playtime_secs, updated_at, origin FROM games", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            assert_eq!(game, (1_145_360, 60, 7, None));
            let session: (i64, i64, Option<i64>) =
                c.query_row("SELECT started_at, duration_secs, steam_app FROM play_sessions", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            assert_eq!(session, (1, 60, None), "nothing is guessed about it");
            let settings: (bool, String) =
                c.query_row("SELECT capture_external, steam_accounts_json FROM library_settings", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
            assert_eq!(settings, (false, "[]".into()), "no Steam account counts until one is picked");
            let answer = "INSERT INTO copy_answers (a, b, same, answered_at) VALUES (?1, ?2, 1, 0)";
            c.execute(answer, ["a", "b"])?;
            assert!(c.execute(answer, ["b", "a"]).is_err(), "one answer for two copies, whichever is named first");
            Ok(())
        })
    }

    /// A step 5.2 database whose feed tables are in use: they go with their
    /// rows, "no cover" answers are forgotten, everything else stays.
    #[test]
    fn migration_19_drops_the_feed_tables_and_forgets_missing_covers() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        for sql in &MIGRATIONS[..18] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 18)?;
        insert_game(&conn, "g", "C:\\G\\g.exe")?;
        conn.execute_batch(
            "INSERT INTO feeds (id, url, title, search_url_template, added_at) VALUES (1, 'https://a.test/f', 'A', 'https://a.test/?s={query}', 0);
             INSERT INTO feed_items (feed_id, guid, title, fetched_at, magnet) VALUES (1, 'g', 'T', 0, 'magnet:?xt=urn:btih:x');
             UPDATE feed_settings SET interval_mins = 60;
             INSERT INTO catalog_sources (id, url, name, created_at) VALUES (1, 'https://a.test/c.json', 'A', 0);
             INSERT INTO catalog_items (source_id, item_key, title, clean_title, cover_key) VALUES (1, 'k', 'Hades II', 'Hades II', 'hades 2');
             INSERT INTO catalog_covers (normalized_title, steam_app_id, image_path, status, checked_at) VALUES
                 ('hades 2', 1145350, 'C:\\c.jpg', 'found', 5), ('gone', NULL, NULL, 'not_found', 5), ('no poster', 7, NULL, 'not_found', 5);",
        )?;
        let db = Db::configure(conn)?;
        assert_eq!(user_version(&db)?, latest());
        db.run_blocking(|c| {
            let left: i64 = c.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name LIKE '%feed%'", [], |r| r.get(0))?;
            assert_eq!(left, 0, "the feed tables and their index are gone");
            let covers: String = c.query_row("SELECT group_concat(normalized_title) FROM catalog_covers", [], |r| r.get(0))?;
            assert_eq!(covers, "hades 2", "found covers stay, missing ones are looked up again");
            let kept: (i64, i64, i64) = c.query_row(
                "SELECT (SELECT COUNT(*) FROM games), (SELECT COUNT(*) FROM catalog_sources), (SELECT COUNT(*) FROM catalog_items)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            assert_eq!(kept, (1, 1, 1), "library and catalog untouched");
            Ok(())
        })
    }

    #[test]
    fn migration_23_forgets_only_missing_covers() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        for sql in &MIGRATIONS[..22] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 22)?;
        conn.execute_batch(
            "INSERT INTO catalog_covers (normalized_title, steam_app_id, image_path, status, checked_at) VALUES
                 ('hades 2', 1145350, 'C:\\c.jpg', 'found', 5), ('le mans ultimate wec full access bundle', NULL, NULL, 'not_found', 5);",
        )?;
        let db = Db::configure(conn)?;
        assert_eq!(user_version(&db)?, latest());
        let covers: String = db.run_blocking(|c| Ok(c.query_row("SELECT group_concat(normalized_title) FROM catalog_covers", [], |r| r.get(0))?))?;
        assert_eq!(covers, "hades 2");
        Ok(())
    }

    #[test]
    fn migration_24_adds_network_settings_next_to_existing_data() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        for sql in &MIGRATIONS[..23] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 23)?;
        insert_game(&conn, "g", "C:\\G\\g.exe")?;
        let db = Db::configure(conn)?;
        assert_eq!(user_version(&db)?, latest());
        db.run_blocking(|c| {
            let games: i64 = c.query_row("SELECT COUNT(*) FROM games", [], |r| r.get(0))?;
            assert_eq!(games, 1, "earlier data kept");
            let start: (String, Option<String>) = c.query_row("SELECT profile, custom_json FROM network_settings", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
            assert_eq!(start, ("cloudflare".to_owned(), None));
            assert!(c.execute("INSERT INTO network_settings (id) VALUES (2)", []).is_err(), "one row only");
            let backup = "INSERT INTO network_dns_backups (interface_guid, previous_json, applied_json, saved_at) VALUES (?1, '{}', '{}', 1)";
            c.execute(backup, ["{ABC}"])?;
            assert!(c.execute(backup, ["{abc}"]).is_err(), "one row per adapter, whatever the GUID's case");
            Ok(())
        })
    }

    #[test]
    fn migration_25_adds_the_dpi_settings_next_to_existing_data() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        for sql in &MIGRATIONS[..24] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 24)?;
        conn.execute("UPDATE network_settings SET profile = 'quad9'", [])?;
        let db = Db::configure(conn)?;
        assert_eq!(user_version(&db)?, latest());
        db.run_blocking(|c| {
            let dns: String = c.query_row("SELECT profile FROM network_settings", [], |r| r.get(0))?;
            assert_eq!(dns, "quad9", "earlier settings kept");
            let start: (String, String, bool, bool, bool, bool, bool) = c.query_row(
                "SELECT profile, scope_mode, auto_learn, quic_drop, discord_udp_voice, start_on_boot, stopped_by_rule FROM network_dpi_settings",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
            )?;
            assert_eq!(start, ("turkey_balanced".to_owned(), "list_only".to_owned(), true, false, false, false, false));
            assert!(c.execute("INSERT INTO network_dpi_settings (id) VALUES (2)", []).is_err(), "one row only");
            assert!(c.execute("UPDATE network_dpi_settings SET scope_mode = 'everything'", []).is_err());
            c.execute("INSERT INTO network_dpi_domains (domain, tier) VALUES ('a.example', 'include')", [])?;
            assert!(c.execute("INSERT INTO network_dpi_domains (domain, tier) VALUES ('A.example', 'exclude')", []).is_err(), "an own name is on one list");
            assert!(c.execute("INSERT INTO network_dpi_domains (domain, tier) VALUES ('b.example', 'maybe')", []).is_err());
            Ok(())
        })
    }

    #[test]
    fn migration_27_brings_the_five_fan_profiles_and_leaves_the_fans_to_the_bios() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        for sql in &MIGRATIONS[..26] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 26)?;
        conn.execute("UPDATE network_dpi_settings SET profile = 'turkey_minimal'", [])?;
        let db = Db::configure(conn)?;
        assert_eq!(user_version(&db)?, latest());
        db.run_blocking(|c| {
            let dpi: String = c.query_row("SELECT profile FROM network_dpi_settings", [], |r| r.get(0))?;
            assert_eq!(dpi, "turkey_minimal", "earlier settings kept");
            let mut query = c.prepare("SELECT id, name FROM hardware_fan_profiles ORDER BY position")?;
            let profiles = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<(String, String)>, _>>()?;
            let names: Vec<(&str, &str)> = profiles.iter().map(|(id, name)| (id.as_str(), name.as_str())).collect();
            assert_eq!(names, [("bios", "BIOS"), ("silent", "Sessiz"), ("balanced", "Dengeli"), ("gaming", "Oyun"), ("max", "Maksimum")]);
            let active: String = c.query_row("SELECT active_profile FROM hardware_settings", [], |r| r.get(0))?;
            assert_eq!(active, "bios");
            assert!(c.execute("INSERT INTO hardware_settings (id) VALUES (2)", []).is_err(), "one row only");
            assert!(c.execute("UPDATE hardware_settings SET active_profile = 'turbo'", []).is_err());
            let fan = "INSERT INTO hardware_fan_configs (profile_id, fan_id, settings_json) VALUES (?1, 'a/1', '{}')";
            assert!(c.execute(fan, ["bios"]).is_err() && c.execute(fan, ["turbo"]).is_err());
            c.execute(fan, ["silent"])?;
            Ok(())
        })
    }

    /// A step 5.3 library with launch arguments in use keeps them.
    #[test]
    fn migration_20_adds_notes_and_the_pcgw_cache_and_keeps_launch_arguments() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        for sql in &MIGRATIONS[..19] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 19)?;
        insert_game(&conn, "g", "C:\\G\\g.exe")?;
        conn.execute("UPDATE games SET launch_args = '-dx11 -windowed' WHERE id = 'g'", [])?;
        let db = Db::configure(conn)?;
        assert_eq!(user_version(&db)?, latest());
        db.run_blocking(|c| {
            let kept: (String, String) = c.query_row("SELECT launch_args, notes FROM games", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
            assert_eq!(kept, ("-dx11 -windowed".to_owned(), String::new()), "arguments kept, notes start empty");
            c.execute("INSERT INTO game_pcgw_cache (game_id, hdr, controller, status, checked_at) VALUES ('g', 'hackable', 'full', 'found', 1)", [])?;
            for bad in [
                "INSERT INTO game_pcgw_cache (game_id, status, checked_at) VALUES ('nope', 'found', 1)",
                "UPDATE game_pcgw_cache SET status = 'maybe'",
                "UPDATE game_pcgw_cache SET hdr = 'full'",
                "UPDATE game_pcgw_cache SET controller = 'true'",
            ] {
                assert!(c.execute(bad, []).is_err(), "{bad}");
            }
            c.execute("DELETE FROM games WHERE id = 'g'", [])?;
            let left: i64 = c.query_row("SELECT COUNT(*) FROM game_pcgw_cache", [], |r| r.get(0))?;
            assert_eq!(left, 0, "the summary goes with its game");
            Ok(())
        })
    }

    #[test]
    fn migration_21_adds_owed_backups_that_go_with_their_game() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        for sql in &MIGRATIONS[..20] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 20)?;
        insert_game(&conn, "g", "C:\\G\\g.exe")?;
        conn.execute("INSERT INTO game_save_configs (game_id, last_local_hash, updated_at) VALUES ('g', 'h', 0)", [])?;
        let db = Db::configure(conn)?;
        assert_eq!(user_version(&db)?, latest());
        db.run_blocking(|c| {
            let hash: String = c.query_row("SELECT last_local_hash FROM game_save_configs", [], |r| r.get(0))?;
            assert_eq!(hash, "h", "earlier data kept");
            c.execute("INSERT INTO cloud_owed_backups (game_id, owed_at) VALUES ('g', 5)", [])?;
            assert!(c.execute("INSERT INTO cloud_owed_backups (game_id, owed_at) VALUES ('nope', 5)", []).is_err());
            c.execute("DELETE FROM games WHERE id = 'g'", [])?;
            let left: i64 = c.query_row("SELECT COUNT(*) FROM cloud_owed_backups", [], |r| r.get(0))?;
            assert_eq!(left, 0);
            Ok(())
        })
    }

    #[test]
    fn a_durable_change_waits_for_the_disk_and_then_back_to_normal() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            c.pragma_update(None, "synchronous", "NORMAL")?;
            let mode = |c: &Connection| -> AppResult<i64> { Ok(c.pragma_query_value(None, "synchronous", |r| r.get(0))?) };
            assert_eq!(durably(c, |c| mode(c))?, 2, "FULL while it runs");
            assert_eq!(mode(c)?, 1);
            assert!(durably(c, |c| Ok(insert_game(c, "a", "C:\\A.exe").and_then(|_| insert_game(c, "a", "C:\\A.exe"))?)).is_err());
            assert_eq!(mode(c)?, 1, "also after a failure");
            Ok(())
        })
    }

    #[test]
    fn migration_47_starts_the_player_with_the_files_sound_and_the_apps_subtitles() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        for sql in &MIGRATIONS[..46] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 46)?;
        let db = Db::configure(conn)?;
        db.run_blocking(|c| {
            let row: (String, String, i64, i64, i64) =
                c.query_row("SELECT audio, subtitles, hdr_off, media_controls, ready FROM player_settings", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?;
            assert_eq!(row, (String::new(), "app".to_owned(), 0, 1, 0));
            assert!(c.execute("INSERT INTO player_settings (id) VALUES (2)", []).is_err(), "one row");
            c.execute("INSERT INTO player_positions (film, position, at) VALUES ('f', 12.5, 1)", [])?;
            let begun: (i64, i64) = c.query_row("SELECT finished, watched FROM player_positions", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
            assert_eq!(begun, (0, 0));
            Ok(())
        })
    }

    #[test]
    fn migration_48_adds_the_films_somebody_waits_for() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        for sql in &MIGRATIONS[..47] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 47)?;
        conn.execute("INSERT INTO player_positions (film, position, at) VALUES ('f', 12.5, 1)", [])?;
        let db = Db::configure(conn)?;
        db.run_blocking(|c| {
            let counts: (i64, i64) = c.query_row("SELECT (SELECT COUNT(*) FROM player_positions), (SELECT COUNT(*) FROM player_calls)", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
            assert_eq!(counts, (1, 0));
            Ok(())
        })
    }

    #[test]
    fn migration_49_adds_the_films_beside_their_places() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        for sql in &MIGRATIONS[..48] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 48)?;
        conn.execute("INSERT INTO player_positions (film, position, at) VALUES ('f', 12.5, 1)", [])?;
        conn.execute("INSERT INTO player_calls (film, info_hash, listed, at) VALUES ('f', 'ab', 'a.mkv', 1)", [])?;
        let db = Db::configure(conn)?;
        db.run_blocking(|c| {
            let counts: (i64, i64, i64) =
                c.query_row("SELECT (SELECT COUNT(*) FROM player_positions), (SELECT COUNT(*) FROM player_calls), (SELECT COUNT(*) FROM media_files)", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            assert_eq!(counts, (1, 1, 0));
            c.execute("INSERT INTO media_titles (id, kind, name, added_at) VALUES ('t', 'film', 'A', 1)", [])?;
            c.execute("INSERT INTO media_packs (id, origin, name) VALUES ('ab', 'download', 'A')", [])?;
            c.execute("INSERT INTO media_files (id, pack, listed, path, bytes, role, title, added_at) VALUES ('f', 'ab', 'a.mkv', 'Q:\\a.mkv', 1, 'video', 't', 1)", [])?;
            c.execute("DELETE FROM media_titles", [])?;
            assert_eq!(c.query_row("SELECT title FROM media_files", [], |r| r.get::<_, Option<String>>(0))?, None, "its files are still there");
            Ok(())
        })
    }

    #[test]
    fn migration_50_keeps_the_films_there_are() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        for sql in &MIGRATIONS[..49] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 49)?;
        conn.execute("INSERT INTO media_packs (id, origin, name) VALUES ('ab', 'disk', 'A')", [])?;
        conn.execute("INSERT INTO media_files (id, pack, listed, path, bytes, role, added_at) VALUES ('f', 'ab', 'a.mkv', 'Q:\\a.mkv', 1, 'video', 1)", [])?;
        let db = Db::configure(conn)?;
        db.run_blocking(|c| {
            let film: (Option<i64>, bool, Option<String>) =
                c.query_row("SELECT p.root, p.shares_folder, f.left_out FROM media_packs p JOIN media_files f ON f.pack = p.id", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            assert_eq!(film, (None, false, None));
            c.execute("INSERT INTO media_roots (id, path, added_at) VALUES (1, 'Q:\\Films', 1)", [])?;
            c.execute("UPDATE media_packs SET root = 1", [])?;
            c.execute("DELETE FROM media_roots", [])?;
            assert_eq!(c.query_row("SELECT root FROM media_packs", [], |r| r.get::<_, Option<i64>>(0))?, None, "the pack is still there");
            Ok(())
        })
    }

    #[test]
    fn migration_51_keeps_what_somebody_called_an_anime() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        for sql in &MIGRATIONS[..50] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 50)?;
        conn.execute("INSERT INTO media_titles (id, kind, anime, name, by_user, added_at) VALUES ('a', 'series', 1, 'A', 1, 1), ('b', 'film', 0, 'B', 1, 1), ('c', 'film', 0, 'C', 0, 1)", [])?;
        let db = Db::configure(conn)?;
        db.run_blocking(|c| {
            let titles: Vec<(String, bool, bool)> = c.prepare("SELECT id, anime, anime_by_user FROM media_titles ORDER BY id")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
            assert_eq!(titles, [("a".to_owned(), true, true), ("b".to_owned(), false, false), ("c".to_owned(), false, false)]);
            assert_eq!(c.query_row("SELECT COUNT(*) FROM media_anime_folders", [], |r| r.get::<_, i64>(0))?, 0);
            Ok(())
        })
    }

    #[test]
    fn migration_12_adds_unlimited_speed_limits_next_to_existing_settings() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        for sql in &MIGRATIONS[..11] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 11)?;
        conn.execute("UPDATE torrent_settings SET download_dir = 'D:\\T', seed_on_complete = 1", [])?;
        let db = Db::configure(conn)?;
        db.run_blocking(|c| {
            let row: (String, i64, Option<i64>, Option<i64>) = c.query_row(
                "SELECT download_dir, seed_on_complete, download_limit_kbps, upload_limit_kbps FROM torrent_settings WHERE id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
            assert_eq!(row, ("D:\\T".to_owned(), 1, None, None), "settings kept, no limit");
            Ok(())
        })
    }

    #[test]
    fn migration_46_adds_a_film_folder_that_is_not_chosen_yet() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        for sql in &MIGRATIONS[..45] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 45)?;
        conn.execute("UPDATE torrent_settings SET download_dir = 'D:\\T', download_limit_kbps = 9", [])?;
        let db = Db::configure(conn)?;
        db.run_blocking(|c| {
            let row: (String, i64, Option<String>) =
                c.query_row("SELECT download_dir, download_limit_kbps, media_dir FROM torrent_settings WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            assert_eq!(row, ("D:\\T".to_owned(), 9, None), "the settings are kept; films go where the downloads go");
            Ok(())
        })
    }

    #[test]
    fn migration_16_adds_completed_torrents_next_to_existing_data() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        for sql in &MIGRATIONS[..15] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 15)?;
        conn.execute("UPDATE torrent_settings SET seed_on_complete = 1", [])?;
        let db = Db::configure(conn)?;
        assert_eq!(user_version(&db)?, latest());
        db.run_blocking(|c| {
            let seed: bool = c.query_row("SELECT seed_on_complete FROM torrent_settings", [], |r| r.get(0))?;
            assert!(seed, "earlier settings kept");
            c.execute(
                "INSERT INTO completed_torrents (info_hash, name, total_bytes, output_folder, completed_at)
                 VALUES ('aa', 'Game', 10, 'D:\\T\\Game', 1)",
                [],
            )?;
            let files: String = c.query_row("SELECT files_json FROM completed_torrents", [], |r| r.get(0))?;
            assert_eq!(files, "[]");
            assert!(
                c.execute(
                    "INSERT INTO completed_torrents (info_hash, name, total_bytes, output_folder, completed_at) VALUES ('aa', 'X', 1, 'D:', 1)",
                    []
                )
                .is_err(),
                "one record per torrent"
            );
            Ok(())
        })
    }

    #[test]
    fn migration_22_keeps_finished_downloads_and_knows_none_as_installed() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        for sql in &MIGRATIONS[..21] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 21)?;
        conn.execute("INSERT INTO completed_torrents (info_hash, name, total_bytes, output_folder, completed_at) VALUES ('aa', 'G', 1, 'D:', 1)", [])?;
        let db = Db::configure(conn)?;
        assert_eq!(user_version(&db)?, latest());
        db.run_blocking(|c| {
            let read = |c: &Connection| -> AppResult<(String, Option<i64>, Option<String>)> {
                Ok(c.query_row("SELECT name, installed_at, install_dir FROM completed_torrents", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?)
            };
            assert_eq!(read(c)?, ("G".into(), None, None));
            c.execute("UPDATE completed_torrents SET installed_at = 7, install_dir = 'D:\\Games\\G'", [])?;
            assert_eq!(read(c)?, ("G".into(), Some(7), Some("D:\\Games\\G".into())));
            Ok(())
        })
    }

    #[test]
    fn migration_17_adds_the_catalog_with_a_synced_search_index() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        for sql in &MIGRATIONS[..16] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 16)?;
        conn.execute("INSERT INTO completed_torrents (info_hash, name, total_bytes, output_folder, completed_at) VALUES ('aa', 'G', 1, 'D:', 1)", [])?;
        let db = Db::configure(conn)?;
        assert_eq!(user_version(&db)?, latest());
        db.run_blocking(|c| {
            let kept: i64 = c.query_row("SELECT COUNT(*) FROM completed_torrents", [], |r| r.get(0))?;
            assert_eq!(kept, 1, "earlier data kept");
            c.execute("INSERT INTO catalog_sources (id, url, name, created_at) VALUES (1, 'https://a.test/c.json', 'A', 0)", [])?;
            let enabled: i64 = c.query_row("SELECT enabled FROM catalog_sources", [], |r| r.get(0))?;
            assert_eq!(enabled, 1, "a new source is on");
            c.execute(
                "INSERT INTO catalog_items (source_id, item_key, title, clean_title, cover_key)
                 VALUES (1, 'k1', 'Hollow Knight Silksong (v1.0, MULTi10) [FitGirl Repack]', 'Hollow Knight Silksong', 'hollow knight silksong'),
                        (1, 'k2', 'Pokémon Legends', 'Pokémon Legends', 'pokemon legends')",
                [],
            )?;
            let hits = |q: &str| -> AppResult<i64> {
                Ok(c.query_row("SELECT COUNT(*) FROM catalog_items_fts WHERE catalog_items_fts MATCH ?1", [q], |r| r.get(0))?)
            };
            assert_eq!(hits("\"silk\"*")?, 1, "prefix search");
            assert_eq!(hits("\"pokemon\"")?, 1, "diacritics folded");
            c.execute("UPDATE catalog_items SET clean_title = 'Silksong' WHERE item_key = 'k1'", [])?;
            assert_eq!(hits("clean_title:\"hollow\"")?, 0, "the index follows updates");
            assert_eq!(hits("clean_title:\"silksong\"")?, 1);
            c.execute("DELETE FROM catalog_sources WHERE id = 1", [])?;
            let items: i64 = c.query_row("SELECT COUNT(*) FROM catalog_items", [], |r| r.get(0))?;
            assert_eq!((items, hits("\"silksong\"")?), (0, 0), "removing a source empties its items and their index rows");
            assert!(
                c.execute("INSERT INTO catalog_covers (normalized_title, status, checked_at) VALUES ('x', 'maybe', 0)", []).is_err(),
                "a cover is found or not found"
            );
            Ok(())
        })
    }

    #[test]
    fn migration_34_has_every_tone_worked_out_again_and_keeps_the_old_one_meanwhile() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        for sql in &MIGRATIONS[..33] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 33)?;
        insert_game(&conn, "g", "C:\\G\\g.exe")?;
        conn.execute("UPDATE games SET accent_color = '#c4647a' WHERE id = 'g'", [])?;
        let db = Db::configure(conn)?;
        assert!(user_version(&db)? >= 34);
        db.run_blocking(|c| {
            let (tone, version): (String, i64) =
                c.query_row("SELECT accent_color, tone_version FROM games WHERE id = 'g'", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
            assert_eq!((tone.as_str(), version), ("#c4647a", 0));
            Ok(())
        })
    }

    /// Pictures removed before the update stay away: only a game nobody ever
    /// found or gave anything for is looked up.
    #[test]
    fn migration_39_looks_up_only_games_that_never_had_a_picture_or_a_match() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        for sql in &MIGRATIONS[..38] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 38)?;
        for id in ["bare", "matched", "own"] {
            insert_game(&conn, id, &format!("C:\\G\\{id}.exe"))?;
        }
        conn.execute("UPDATE games SET steamgriddb_id = 5 WHERE id = 'matched'", [])?;
        conn.execute("UPDATE games SET logo_path = 'l.png' WHERE id = 'own'", [])?;
        Db::configure(conn)?.run_blocking(|c| {
            let waiting: String = c.query_row("SELECT group_concat(id) FROM games WHERE art_looked_at IS NULL", [], |r| r.get(0))?;
            assert_eq!(waiting, "bare");
            Ok(())
        })
    }

    #[test]
    fn migration_35_keeps_one_record_per_store_game() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            insert_game(c, "a", "C:\\A\\a.exe")?;
            insert_game(c, "b", "C:\\B\\b.exe")?;
            insert_game(c, "c", "C:\\C\\c.exe")?;
            let (store, via): (Option<String>, bool) = c.query_row("SELECT store, launch_via_store FROM games WHERE id = 'a'", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
            assert_eq!((store, via), (None, false), "a scanned game has no store");
            c.execute("UPDATE games SET store = 'epic', store_id = 'n:i:a' WHERE id = 'a'", [])?;
            assert!(c.execute("UPDATE games SET store = 'epic', store_id = 'n:i:a' WHERE id = 'b'", []).is_err(), "the same store game twice");
            c.execute("UPDATE games SET store = 'gog', store_id = 'n:i:a' WHERE id = 'b'", [])?;
            c.execute("UPDATE games SET store_id = 'loose' WHERE id = 'c'", [])?;
            Ok(())
        })
    }

    #[test]
    fn migration_15_adds_elevation_session_source_and_library_settings() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        for sql in &MIGRATIONS[..14] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 14)?;
        insert_game(&conn, "g", "C:\\G\\g.exe")?;
        conn.execute("INSERT INTO play_sessions (game_id, started_at, ended_at, duration_secs) VALUES ('g', 1, 61, 60)", [])?;
        let db = Db::configure(conn)?;
        assert_eq!(user_version(&db)?, latest());
        db.run_blocking(|c| {
            let admin: i64 = c.query_row("SELECT run_as_admin FROM games WHERE id = 'g'", [], |r| r.get(0))?;
            assert_eq!(admin, 0, "existing games start without elevation");
            let source: String = c.query_row("SELECT source FROM play_sessions", [], |r| r.get(0))?;
            assert_eq!(source, "app", "earlier sessions were all started by the app");
            let capture: i64 = c.query_row("SELECT capture_external FROM library_settings", [], |r| r.get(0))?;
            assert_eq!(capture, 1, "passive capture is on by default");
            assert!(c.execute("INSERT INTO library_settings (id) VALUES (2)", []).is_err(), "one settings row");
            Ok(())
        })
    }

    #[test]
    fn migration_13_adds_automation_next_to_existing_data() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        for sql in &MIGRATIONS[..12] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 12)?;
        insert_game(&conn, "g", "C:\\G\\g.exe")?;
        conn.execute("UPDATE torrent_settings SET download_limit_kbps = 512", [])?;
        let db = Db::configure(conn)?;
        assert_eq!(user_version(&db)?, latest());
        db.run_blocking(|c| {
            let limit: i64 = c.query_row("SELECT download_limit_kbps FROM torrent_settings", [], |r| r.get(0))?;
            assert_eq!(limit, 512, "earlier settings kept");
            c.execute(
                "INSERT INTO automation_rules (id, name, trigger_kind, game_id, action_json, created_at)
                 VALUES ('any', 'A', 'gameLaunched', NULL, '{}', 0), ('one', 'B', 'gameLaunched', 'g', '{}', 0)",
                [],
            )?;
            let enabled: i64 = c.query_row("SELECT enabled FROM automation_rules WHERE id = 'any'", [], |r| r.get(0))?;
            assert_eq!(enabled, 1, "a new rule is on");
            assert!(
                c.execute("INSERT INTO automation_rules (id, name, trigger_kind, game_id, action_json, created_at) VALUES ('x', 'X', 't', 'nope', '{}', 0)", []).is_err(),
                "a rule names a real game"
            );
            c.execute("INSERT INTO automation_logs (rule_id, event, outcome, message, at) VALUES ('one', 'e', 'ok', 'm', 1)", [])?;
            c.execute("DELETE FROM games WHERE id = 'g'", [])?;
            let rules: i64 = c.query_row("SELECT COUNT(*) FROM automation_rules", [], |r| r.get(0))?;
            let logs: i64 = c.query_row("SELECT COUNT(*) FROM automation_logs", [], |r| r.get(0))?;
            assert_eq!((rules, logs), (1, 1), "the game's rule went with it, its log stays");
            c.execute("INSERT INTO automation_state (key, value) VALUES ('k', 'v')", [])?;
            Ok(())
        })
    }

    #[test]
    fn migration_14_adds_the_maintenance_counter_next_to_existing_data() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        for sql in &MIGRATIONS[..13] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 13)?;
        insert_game(&conn, "g", "C:\\G\\g.exe")?;
        conn.execute(
            "INSERT INTO automation_rules (id, name, trigger_kind, game_id, action_json, created_at) VALUES ('r', 'R', 'gameLaunched', NULL, '{}', 0)",
            [],
        )?;
        let db = Db::configure(conn)?;
        assert_eq!(user_version(&db)?, latest());
        db.run_blocking(|c| {
            let row: (i64, i64, Option<i64>) =
                c.query_row("SELECT freed_bytes_total, clean_runs, last_cleaned_at FROM maintenance_stats WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            assert_eq!(row, (0, 0, None), "the counter starts empty");
            assert!(c.execute("INSERT INTO maintenance_stats (id) VALUES (2)", []).is_err(), "there is only one counter row");
            let rules: i64 = c.query_row("SELECT COUNT(*) FROM automation_rules", [], |r| r.get(0))?;
            assert_eq!(rules, 1, "earlier data kept");
            Ok(())
        })
    }

    #[test]
    fn migration_11_drops_the_unused_indexer_table_and_keeps_the_rest() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        for sql in &MIGRATIONS[..10] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 10)?;
        conn.execute("UPDATE torrent_settings SET download_dir = 'D:\\T', seed_on_complete = 1", [])?;
        conn.execute("UPDATE indexer_settings SET base_url = 'http://x.test/api'", [])?;
        let db = Db::configure(conn)?;
        db.run_blocking(|c| {
            let kept: (String, i64) = c.query_row("SELECT download_dir, seed_on_complete FROM torrent_settings", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
            assert_eq!(kept, ("D:\\T".to_owned(), 1));
            let tables: i64 = c.query_row("SELECT count(*) FROM sqlite_master WHERE name = 'indexer_settings'", [], |r| r.get(0))?;
            assert_eq!(tables, 0, "the indexer table is gone");
            Ok(())
        })
    }

    #[test]
    fn migration_8_adds_torrent_settings_next_to_existing_data() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        for sql in &MIGRATIONS[..7] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 7)?;
        insert_game(&conn, "g", "C:\\G\\g.exe")?;
        let db = Db::configure(conn)?;
        db.run_blocking(|c| {
            let games: i64 = c.query_row("SELECT COUNT(*) FROM games", [], |r| r.get(0))?;
            assert_eq!(games, 1, "earlier data kept");
            let (dir, seed): (Option<String>, i64) =
                c.query_row("SELECT download_dir, seed_on_complete FROM torrent_settings WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
            assert_eq!((dir, seed), (None, 0), "default folder, seeding off");
            Ok(())
        })
    }

    #[test]
    fn migration_5_marks_steam_games_and_keeps_existing_cloud_choices() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        for sql in &MIGRATIONS[..4] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", 4)?;
        conn.execute_batch(
            "INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at) VALUES
                ('s', 'S', 'a.exe', 'D:\\L\\SteamApps\\common\\Hades', 0, 0),
                ('o', 'O', 'b.exe', 'C:\\Games\\Hades', 0, 0);
             INSERT INTO game_save_configs (game_id, updated_at) VALUES ('o', 0);",
        )?;
        let db = Db::configure(conn)?;
        db.run_blocking(|c| {
            let via: String = c.query_row(
                "SELECT group_concat(id) FROM games WHERE launch_via_steam = 1",
                [],
                |r| r.get(0),
            )?;
            let decided: i64 = c.query_row("SELECT ignore_decided FROM game_save_configs", [], |r| r.get(0))?;
            assert_eq!((via.as_str(), decided), ("s", 1));
            Ok(())
        })
    }

    #[test]
    fn file_database_uses_wal_and_survives_reopen() -> AppResult<()> {
        let dir = std::env::temp_dir().join(format!("vanta-db-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(DB_FILE);
        {
            let db = Db::open(&path)?;
            let mode: String = db.run_blocking(|c| Ok(c.pragma_query_value(None, "journal_mode", |r| r.get(0))?))?;
            assert_eq!(mode.to_lowercase(), "wal");
            let limit: i64 = db.run_blocking(|c| Ok(c.pragma_query_value(None, "journal_size_limit", |r| r.get(0))?))?;
            assert_eq!(limit, LOG_LIMIT);
            db.run_blocking(|c| Ok(insert_game(c, "a", "C:\\G\\a.exe")?))?;
        }
        let db = Db::open(&path)?;
        assert_eq!(user_version(&db)?, latest());
        let count: i64 = db.run_blocking(|c| Ok(c.query_row("SELECT COUNT(*) FROM games", [], |r| r.get(0))?))?;
        assert_eq!(count, 1);
        drop(db);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    /// The process ends with the connection still open, so the file is looked at while it is.
    #[test]
    fn after_the_last_work_the_file_alone_is_the_whole_database() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("db-finish")?;
        let path = dir.join(DB_FILE);
        let log = dir.join("vanta-deck.db-wal");
        let db = Db::open(&path)?;
        db.run_blocking(|c| Ok(insert_game(c, "a", "C:\\G\\a.exe")?))?;
        assert!(std::fs::metadata(&log)?.len() > 0, "what was written last is only in the log");
        assert!(db.finish(Duration::from_secs(60)));
        assert_eq!(std::fs::metadata(&log)?.len(), 0);

        let alone = dir.join("alone.db");
        std::fs::copy(&path, &alone)?;
        let copy = Connection::open(&alone)?;
        let games: i64 = copy.query_row("SELECT COUNT(*) FROM games", [], |r| r.get(0))?;
        assert_eq!(games, 1);
        drop(copy);
        // Something may still write after it: the log simply starts again.
        db.run_blocking(|c| Ok(insert_game(c, "b", "C:\\G\\b.exe")?))?;
        drop(db);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn the_last_work_does_not_wait_for_a_query_that_goes_on() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        let other = db.clone();
        let done = db.run_blocking(|_| Ok(other.finish(Duration::from_millis(20))))?;
        assert!(!done);
        Ok(())
    }

    #[test]
    fn a_copy_of_the_database_is_kept_before_it_is_migrated() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("db-copy")?;
        let path = dir.join(DB_FILE);
        let copy = dir.join("vanta-deck.before-update.db");
        drop(Db::open(&path)?);
        assert!(!copy.exists(), "a new database has nothing to keep");
        drop(Db::open(&path)?);
        assert!(!copy.exists(), "nothing to migrate, nothing to keep");

        // A file as an earlier version left it.
        std::fs::remove_file(&path)?;
        {
            let old = Connection::open(&path)?;
            for sql in &MIGRATIONS[..36] {
                old.execute_batch(sql)?;
            }
            insert_game(&old, "a", "C:\\G\\a.exe")?;
            old.pragma_update(None, "user_version", 36)?;
        }
        std::fs::write(&copy, b"the copy of an update before")?;
        let db = Db::open(&path)?;
        assert_eq!(user_version(&db)?, latest());
        drop(db);
        let kept = Connection::open(&copy)?;
        let version: i64 = kept.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let games: i64 = kept.query_row("SELECT COUNT(*) FROM games", [], |r| r.get(0))?;
        assert_eq!((version, games), (36, 1), "as it was, instead of the older copy");
        drop(kept);
        let names = std::fs::read_dir(&dir)?.map(|e| Ok(e?.file_name().to_string_lossy().into_owned())).collect::<AppResult<Vec<_>>>()?;
        assert_eq!(names.len(), 2, "one copy, no leftovers: {names:?}");
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    /// An update of several migrations whose last one fails on this file: the
    /// next start must not put a half-changed copy over the good one.
    #[test]
    fn a_failed_update_leaves_the_database_and_its_copy_as_they_were() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("db-failed-update")?;
        let path = dir.join(DB_FILE);
        drop(Db::open(&path)?);
        // As version 35 left it, but with the columns 37 is about to add.
        {
            let old = Connection::open(&path)?;
            old.execute_batch("DROP TABLE install_plans; ALTER TABLE completed_torrents DROP COLUMN setup_wiped_at;")?;
            old.pragma_update(None, "user_version", 35)?;
        }
        for start in ["first", "second"] {
            assert!(Db::open(&path).is_err(), "{start} start");
            for file in [path.as_path(), &dir.join("vanta-deck.before-update.db")] {
                let conn = Connection::open(file)?;
                let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
                let plans: i64 = conn.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name = 'install_plans'", [], |r| r.get(0))?;
                assert_eq!((version, plans), (35, 0), "{start} start, {}", file.display());
            }
        }
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    /// Development builds and a step back share the file: it opens, as it is.
    #[test]
    fn a_database_from_a_newer_version_still_opens() -> AppResult<()> {
        let conn = Connection::open_in_memory()?;
        for sql in MIGRATIONS {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", latest() + 3)?;
        let db = Db::configure(conn)?;
        assert_eq!(user_version(&db)?, latest() + 3);
        Ok(())
    }

    #[test]
    fn a_file_that_is_no_database_is_an_error() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("db-broken")?;
        let path = dir.join(DB_FILE);
        std::fs::write(&path, vec![0x5a; 4096])?;
        assert!(matches!(Db::open(&path), Err(crate::core::error::AppError::Db(_))));
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn exe_path_is_unique_ignoring_case() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            insert_game(c, "a", "C:\\Games\\Hades\\Hades.exe")?;
            assert!(insert_game(c, "b", "c:\\games\\hades\\HADES.EXE").is_err());
            Ok(())
        })
    }

    #[test]
    fn deleting_a_game_cascades_to_its_sessions() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            insert_game(c, "a", "C:\\G\\a.exe")?;
            c.execute("INSERT INTO play_sessions (game_id, started_at) VALUES ('a', 1)", [])?;
            c.execute("DELETE FROM games WHERE id = 'a'", [])?;
            let left: i64 = c.query_row("SELECT COUNT(*) FROM play_sessions", [], |r| r.get(0))?;
            assert_eq!(left, 0);
            Ok(())
        })
    }

    #[test]
    fn sessions_require_an_existing_game() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let orphan = c.execute("INSERT INTO play_sessions (game_id, started_at) VALUES ('nope', 1)", []);
            assert!(orphan.is_err());
            Ok(())
        })
    }

    #[test]
    fn save_configs_follow_their_game_but_snapshots_outlive_it() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            insert_game(c, "a", "C:\\G\\a.exe")?;
            c.execute("INSERT INTO game_save_configs (game_id, updated_at) VALUES ('a', 0)", [])?;
            c.execute(
                "INSERT INTO cloud_snapshots (id, game_id, game_title, folder_id, file_name, created_at,
                 size_bytes, sha256, content_hash, file_count) VALUES ('f', 'a', 'T', 'd', 'n', 0, 1, 's', 'c', 1)",
                [],
            )?;
            c.execute("DELETE FROM games WHERE id = 'a'", [])?;
            let configs: i64 = c.query_row("SELECT COUNT(*) FROM game_save_configs", [], |r| r.get(0))?;
            let snapshots: i64 = c.query_row("SELECT COUNT(*) FROM cloud_snapshots", [], |r| r.get(0))?;
            assert_eq!((configs, snapshots), (0, 1));
            Ok(())
        })
    }

    #[test]
    fn a_save_config_needs_an_existing_game() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            assert!(c.execute("INSERT INTO game_save_configs (game_id, updated_at) VALUES ('nope', 0)", []).is_err());
            Ok(())
        })
    }

    #[tokio::test]
    async fn run_executes_on_the_blocking_pool() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        let n: i64 = db.run(|c| Ok(c.query_row("SELECT 41 + 1", [], |r| r.get(0))?)).await?;
        assert_eq!(n, 42);
        Ok(())
    }
}
