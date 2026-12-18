mod app;
mod clipboard;
mod config;
mod effects;
mod console;
mod crypto;
mod dpapi;
mod input;
mod media;
mod models;
mod notify;
mod supabase;
mod theme;
mod ui;
mod updater;

use anyhow::Result;
use clap::Parser;
use crossterm::{
    event::{
        self, DisableBracketedPaste, DisableFocusChange, DisableMouseCapture,
        EnableBracketedPaste, EnableFocusChange, EnableMouseCapture, Event, KeyEventKind,
        MouseEventKind,
    },
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{backend::CrosstermBackend, Terminal};
use std::io::{self, Write};
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::mpsc;

use crate::app::{App, BackendEvent};
use crate::config::load_config;

/// EChat - A tuigram-inspired terminal chat app backed by Supabase
#[derive(Parser, Debug)]
#[command(name = "echat", version, about)]
struct Cli {
    /// Path to echat.toml configuration file
    #[arg(short, long)]
    config: Option<PathBuf>,

    /// Supabase Project URL (overrides config file / env)
    #[arg(long)]
    url: Option<String>,

    /// Supabase Anon Public Key (overrides config file / env)
    #[arg(long)]
    key: Option<String>,

    /// GitHub repository ("owner/repo") for auto-updates
    #[arg(long)]
    repo: Option<String>,

    /// Check GitHub Releases and self-update echat.exe immediately
    #[arg(long)]
    update: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    console::init_utf8_and_emoji_console();
    updater::cleanup_old_binary();

    let cli = Cli::parse();
    let (cfg, cfg_path, saved_session) =
        load_config(cli.config.as_deref(), cli.url, cli.key, cli.repo);

    if cli.update {
        return run_cli_update(&cfg).await;
    }

    // Ensure terminal is always restored even on panic
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = restore_terminal();
        default_hook(info);
    }));

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableBracketedPaste,
        EnableFocusChange
    )?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let (tx, mut rx) = mpsc::unbounded_channel::<BackendEvent>();
    let mut app = App::new(cfg, cfg_path, saved_session, tx);

    let run_result = run_loop(&mut terminal, &mut app, &mut rx).await;

    app.notifier.shutdown();
    let _ = restore_terminal();
    terminal.show_cursor()?;

    if let Some(old_path) = app.installed_old_path {
        updater::schedule_deferred_delete(&old_path);
    }

    if let Some(exe_path) = app.restart_after_exit {
        updater::launch_updated_binary(&exe_path);
    }

    run_result
}

async fn run_cli_update(cfg: &config::AppConfig) -> Result<()> {
    let Some(repo) = cfg.normalized_github_repo() else {
        anyhow::bail!(
            "Chưa cấu hình github_repo. Hãy đặt github_repo = \"owner/repo\" trong Cargo.toml hoặc dùng --repo owner/repo"
        );
    };
    println!(
        "EChat v{} - Đang kiểm tra bản cập nhật từ github.com/{repo}...",
        updater::CURRENT_VERSION
    );
    match updater::check_latest_release(&repo).await? {
        None => {
            println!("Bạn đang sử dụng phiên bản mới nhất (v{}).", updater::CURRENT_VERSION);
        }
        Some(rel) => {
            println!(
                "Tìm thấy bản mới: {} ({} - {:.2} MB)",
                rel.tag_name,
                rel.asset_name,
                rel.asset_size as f64 / (1024.0 * 1024.0)
            );
            let (path, old_path) = updater::download_and_install(&rel, |dl, total| {
                if total > 0 {
                    let pct = (dl as f64 / total as f64) * 100.0;
                    print!("\rĐang tải... {pct:.1}% ({dl}/{total} bytes)");
                } else {
                    print!("\rĐang tải... {dl} bytes");
                }
                let _ = io::stdout().flush();
            })
            .await?;
            updater::schedule_deferred_delete(&old_path);
            println!("\n✓ Cập nhật thành công lên v{} tại {}!", rel.version, path.display());
        }
    }
    Ok(())
}

fn restore_terminal() -> Result<()> {
    disable_raw_mode()?;
    execute!(
        io::stdout(),
        LeaveAlternateScreen,
        DisableMouseCapture,
        DisableBracketedPaste,
        DisableFocusChange
    )?;
    Ok(())
}

async fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
    rx: &mut mpsc::UnboundedReceiver<BackendEvent>,
) -> Result<()> {
    loop {
        // Drain all completed async backend events before drawing
        while let Ok(ev) = rx.try_recv() {
            app.handle_backend_event(ev);
        }

        app.on_tick();
        terminal.draw(|frame| ui::render(frame, app))?;

        if app.should_quit {
            break;
        }

        // Poll terminal input without blocking async tasks
        if event::poll(Duration::from_millis(50))? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    app.set_window_focused(true);
                    app.handle_key(key);
                }
                Event::Mouse(mouse) => {
                    if matches!(mouse.kind, MouseEventKind::Down(_)) {
                        app.set_window_focused(true);
                    }
                    app.handle_mouse(mouse);
                }
                Event::Paste(text) => {
                    app.set_window_focused(true);
                    app.handle_paste(&text);
                }
                Event::FocusGained => {
                    app.set_window_focused(true);
                }
                Event::FocusLost => {
                    app.set_window_focused(false);
                }
                _ => {}
            }
        }
    }
    Ok(())
}
