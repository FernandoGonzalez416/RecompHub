mod covers;
mod gamepad;
mod launcher;
mod lnk_parser;
mod models;
mod scanner;
mod storage;
mod synopsis;

use gamepad::GamepadConfigState;
use models::{
    AppConfig, CoverBatchProgress, CoverCandidate, GameEntry, GameStatus, LibraryData, ScanSummary,
    StorageInfo, UpdateGamePayload,
};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State};

#[derive(Clone)]
struct RunningProcess {
    pid: u32,
    folder_path: String,
}

struct AppState {
    library: Mutex<LibraryData>,
    running: Arc<Mutex<HashMap<String, RunningProcess>>>,
    gamepad_config: Arc<Mutex<GamepadConfigState>>,
    _gamepad_shutdown: Arc<AtomicBool>,
}

fn emit_running_games(app: &AppHandle, running: &Arc<Mutex<HashMap<String, RunningProcess>>>) {
    let ids: Vec<String> = running.lock().unwrap().keys().cloned().collect();
    let _ = app.emit("running-games-changed", ids);
}

#[tauri::command]
fn get_running_games(state: State<AppState>) -> Vec<String> {
    state.running.lock().unwrap().keys().cloned().collect()
}

#[tauri::command]
fn play_nav_sound() {
    gamepad::play_nav_tick();
}

#[tauri::command]
fn get_library(state: State<AppState>) -> LibraryData {
    state.library.lock().unwrap().clone()
}

#[tauri::command]
fn get_covers_dir() -> String {
    storage::covers_dir().to_string_lossy().to_string()
}

#[tauri::command]
fn get_storage_info() -> StorageInfo {
    storage::storage_info()
}

#[tauri::command]
async fn scan_library(state: State<'_, AppState>) -> Result<(LibraryData, ScanSummary), String> {
    let (folders, existing) = {
        let guard = state.library.lock().unwrap();
        (guard.config.scan_folders.clone(), guard.games.clone())
    };

    // Run filesystem scan on a dedicated blocking thread so the UI & asset:// cover server NEVER stall
    let (games, summary) =
        tokio::task::spawn_blocking(move || scanner::scan_all_folders(&folders, &existing))
            .await
            .map_err(|e| format!("Scan thread error: {}", e))?;

    let updated = {
        let mut guard = state.library.lock().unwrap();
        guard.games = games;
        guard.last_scan = Some(chrono::Utc::now().to_rfc3339());
        storage::save_library(&guard)?;
        guard.clone()
    };

    Ok((updated, summary))
}

#[tauri::command]
fn launch_game(id: String, app: AppHandle, state: State<AppState>) -> Result<GameEntry, String> {
    let (exe, wd, args, folder_path) = {
        let guard = state.library.lock().unwrap();
        let game = guard
            .games
            .iter()
            .find(|g| g.id == id)
            .ok_or_else(|| "Game not found.".to_string())?;
        let exe = game
            .executable_path
            .clone()
            .ok_or_else(|| "This port does not have an executable assigned.".to_string())?;
        (
            exe,
            game.working_dir.clone(),
            game.launch_args.clone(),
            game.folder_path.clone(),
        )
    };

    let mut child = launcher::launch_game_process(&exe, wd.as_deref(), &args)?;
    let pid = child.id();

    // Register game as running immediately and notify the UI
    let running_map = Arc::clone(&state.running);
    {
        running_map.lock().unwrap().insert(
            id.clone(),
            RunningProcess {
                pid,
                folder_path: folder_path.clone(),
            },
        );
    }
    emit_running_games(&app, &running_map);

    // Watch the spawned process in the background (0% CPU while waiting on OS handle).
    // If a launcher exits after spawning a separate game exe inside the same folder,
    // keep tracking until all processes from that folder exit (or the user clicks Stop).
    let watch_id = id.clone();
    let watch_app = app.clone();
    let is_shortcut = {
        let lower = exe.to_lowercase();
        lower.ends_with(".lnk") || lower.ends_with(".url")
    };
    std::thread::spawn(move || {
        let _ = child.wait();

        // Give shortcuts / launchers a brief grace period to spawn the real game binary
        if is_shortcut {
            std::thread::sleep(std::time::Duration::from_millis(1600));
        }

        loop {
            // Stop polling immediately if user already clicked "Detener"
            let still_tracked = running_map
                .lock()
                .unwrap()
                .get(&watch_id)
                .map(|rp| rp.pid == pid)
                .unwrap_or(false);
            if !still_tracked {
                return;
            }

            let alive = launcher::find_pids_in_folder(&folder_path);
            if alive.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2500));
        }

        let removed = {
            let mut guard = running_map.lock().unwrap();
            if guard.get(&watch_id).map(|rp| rp.pid == pid).unwrap_or(false) {
                guard.remove(&watch_id);
                true
            } else {
                false
            }
        };
        if removed {
            emit_running_games(&watch_app, &running_map);
        }
    });

    let mut guard = state.library.lock().unwrap();
    let updated_entry = if let Some(game) = guard.games.iter_mut().find(|g| g.id == id) {
        game.play_count = game.play_count.saturating_add(1);
        game.last_played = Some(chrono::Utc::now().to_rfc3339());
        game.clone()
    } else {
        return Err("Game not found after launch.".to_string());
    };
    storage::save_library(&guard)?;
    Ok(updated_entry)
}

#[tauri::command]
async fn stop_game(
    id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let running_arc = Arc::clone(&state.running);
    let (pid, folder_path) = {
        let tracked = running_arc.lock().unwrap().remove(&id);
        let fallback_folder = state
            .library
            .lock()
            .unwrap()
            .games
            .iter()
            .find(|g| g.id == id)
            .map(|g| g.folder_path.clone())
            .unwrap_or_default();
        match tracked {
            Some(rp) => (Some(rp.pid), rp.folder_path),
            None => (None, fallback_folder),
        }
    };

    emit_running_games(&app, &running_arc);

    tokio::task::spawn_blocking(move || launcher::stop_game_processes(pid, &folder_path))
        .await
        .map_err(|e| format!("Failed to stop process: {}", e))??;

    Ok(())
}

#[tauri::command]
fn open_game_folder(id: String, state: State<AppState>) -> Result<(), String> {
    let path = {
        let guard = state.library.lock().unwrap();
        let game = guard
            .games
            .iter()
            .find(|g| g.id == id)
            .ok_or_else(|| "Game not found.".to_string())?;
        game.folder_path.clone()
    };
    launcher::open_folder_in_explorer(&path)
}

#[tauri::command]
fn open_path(path: String) -> Result<(), String> {
    launcher::open_folder_in_explorer(&path)
}

#[tauri::command]
fn update_game(payload: UpdateGamePayload, state: State<AppState>) -> Result<GameEntry, String> {
    let mut guard = state.library.lock().unwrap();
    let game = guard
        .games
        .iter_mut()
        .find(|g| g.id == payload.id)
        .ok_or_else(|| "Game not found.".to_string())?;

    if let Some(title) = payload.title {
        let t = title.trim();
        if !t.is_empty() {
            if t != game.title {
                game.is_custom_title = true;
            }
            game.title = t.to_string();
        }
    }
    if let Some(sq) = payload.search_query {
        game.search_query = sq.trim().to_string();
    }
    if let Some(platform) = payload.platform {
        let p = platform.trim();
        game.platform = if p.is_empty() {
            None
        } else {
            Some(p.to_string())
        };
    }
    if let Some(exe) = payload.executable_path {
        let e = exe.trim();
        if e.is_empty() {
            game.executable_path = None;
            game.status = GameStatus::Incomplete;
        } else {
            game.executable_path = Some(e.to_string());
            if payload.working_dir.is_none() {
                game.working_dir = Path::new(e)
                    .parent()
                    .map(|p| p.to_string_lossy().to_string());
            }
            game.status = GameStatus::Ready;
        }
    }
    if let Some(wd) = payload.working_dir {
        let w = wd.trim();
        game.working_dir = if w.is_empty() {
            None
        } else {
            Some(w.to_string())
        };
    }
    if let Some(args) = payload.launch_args {
        game.launch_args = args;
    }
    if let Some(is_custom) = payload.is_custom_executable {
        game.is_custom_executable = is_custom;
    }
    if let Some(fav) = payload.is_favorite {
        game.is_favorite = fav;
    }
    if let Some(hidden) = payload.is_hidden {
        game.is_hidden = hidden;
    }
    if let Some(tags) = payload.tags {
        game.tags = tags;
    }
    if let Some(notes) = payload.notes {
        game.notes = notes;
    }
    if let Some(syn) = payload.synopsis {
        let trimmed = syn.trim();
        game.synopsis = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
    }
    if let Some(lang) = payload.synopsis_lang {
        game.synopsis_lang = if lang.trim().is_empty() {
            None
        } else {
            Some(lang.trim().to_string())
        };
    }

    let cloned = game.clone();
    storage::save_library(&guard)?;
    Ok(cloned)
}

#[tauri::command]
fn update_config(config: AppConfig, state: State<AppState>) -> Result<AppConfig, String> {
    {
        let mut gp = state.gamepad_config.lock().unwrap();
        gp.enabled = config.gamepad_enabled;
        gp.combo = config.gamepad_combo.clone();
    }
    let mut guard = state.library.lock().unwrap();
    guard.config = config.clone();
    storage::save_library(&guard)?;
    Ok(config)
}

#[tauri::command]
async fn search_game_covers(
    query: String,
    platform: Option<String>,
    folder_name: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<CoverCandidate>, String> {
    let api_key = {
        let guard = state.library.lock().unwrap();
        guard.config.steamgriddb_api_key.clone()
    };
    covers::search_covers(
        &query,
        &api_key,
        platform.as_deref(),
        folder_name.as_deref().unwrap_or(""),
    )
    .await
}

#[tauri::command]
async fn set_cover_from_url(
    id: String,
    url: String,
    source: String,
    state: State<'_, AppState>,
) -> Result<GameEntry, String> {
    let saved_path = covers::download_cover_to_disk(&id, &url).await?;
    let mut guard = state.library.lock().unwrap();
    let game = guard
        .games
        .iter_mut()
        .find(|g| g.id == id)
        .ok_or_else(|| "Game not found.".to_string())?;
    game.cover_path = Some(saved_path);
    game.cover_source = Some(source);
    let cloned = game.clone();
    storage::save_library(&guard)?;
    Ok(cloned)
}

#[tauri::command]
fn set_cover_from_local_file(
    id: String,
    file_path: String,
    state: State<AppState>,
) -> Result<GameEntry, String> {
    let saved_path = storage::copy_local_cover(&id, Path::new(&file_path))?;
    let mut guard = state.library.lock().unwrap();
    let game = guard
        .games
        .iter_mut()
        .find(|g| g.id == id)
        .ok_or_else(|| "Game not found.".to_string())?;
    game.cover_path = Some(saved_path);
    game.cover_source = Some("Local".to_string());
    let cloned = game.clone();
    storage::save_library(&guard)?;
    Ok(cloned)
}

#[tauri::command]
fn remove_cover(id: String, state: State<AppState>) -> Result<GameEntry, String> {
    storage::remove_existing_covers_for_id(&id);
    let mut guard = state.library.lock().unwrap();
    let game = guard
        .games
        .iter_mut()
        .find(|g| g.id == id)
        .ok_or_else(|| "Game not found.".to_string())?;
    game.cover_path = None;
    game.cover_source = None;
    let cloned = game.clone();
    storage::save_library(&guard)?;
    Ok(cloned)
}

#[tauri::command]
async fn fetch_single_cover(id: String, state: State<'_, AppState>) -> Result<GameEntry, String> {
    let (query, api_key, platform, folder_name) = {
        let guard = state.library.lock().unwrap();
        let game = guard
            .games
            .iter()
            .find(|g| g.id == id)
            .ok_or_else(|| "Game not found.".to_string())?;
        let q = if game.search_query.trim().is_empty() {
            game.title.clone()
        } else {
            game.search_query.clone()
        };
        (
            q,
            guard.config.steamgriddb_api_key.clone(),
            game.platform.clone(),
            game.folder_name.clone(),
        )
    };

    let (saved_path, source, official_title) = covers::auto_download_best_cover(
        &id,
        &query,
        &api_key,
        platform.as_deref(),
        &folder_name,
    )
    .await?;

    let mut guard = state.library.lock().unwrap();
    let game = guard
        .games
        .iter_mut()
        .find(|g| g.id == id)
        .ok_or_else(|| "Game not found.".to_string())?;
    game.cover_path = Some(saved_path);
    game.cover_source = Some(source);
    if !game.is_custom_title {
        if let Some(official) = official_title {
            game.title = official.clone();
            game.search_query = official;
        }
    }
    let cloned = game.clone();
    storage::save_library(&guard)?;
    Ok(cloned)
}

#[tauri::command]
async fn fetch_missing_covers(
    app: AppHandle,
    only_ready: bool,
    state: State<'_, AppState>,
) -> Result<usize, String> {
    let (targets, api_key): (Vec<(String, String, String, Option<String>, String)>, String) = {
        let guard = state.library.lock().unwrap();
        let list = guard
            .games
            .iter()
            .filter(|g| {
                !g.is_hidden
                    && (!only_ready || g.status == GameStatus::Ready)
                    && g.cover_path
                        .as_deref()
                        .map(|p| !Path::new(p).exists())
                        .unwrap_or(true)
            })
            .map(|g| {
                let q = if g.search_query.trim().is_empty() {
                    g.title.clone()
                } else {
                    g.search_query.clone()
                };
                (
                    g.id.clone(),
                    g.title.clone(),
                    scanner::expand_franchise_prefix(&scanner::normalize_title_spacing(&q)),
                    g.platform.clone(),
                    g.folder_name.clone(),
                )
            })
            .collect();
        (list, guard.config.steamgriddb_api_key.clone())
    };

    let total = targets.len();
    if total == 0 {
        return Ok(0);
    }

    // Batch-resolve Wikipedia official covers for ALL missing games in just 1-3 requests (fallback only)
    let batch_queries: Vec<(String, String)> = targets
        .iter()
        .map(|(id, _, q, _, _)| (id.clone(), q.clone()))
        .collect();
    let wiki_map = covers::batch_lookup_wikipedia_covers(&batch_queries).await;

    let mut downloaded = 0usize;

    for (idx, (id, title, query, platform, folder_name)) in targets.into_iter().enumerate() {
        // Priority:
        // 1. SteamGridDB (if user added free API key — 600x900 HD grids)
        // 2. IMDb video game poster ranked by console era / remake hints (Switch 2 -> 2025+, Switch -> 2017-2025, etc.)
        // 3. Steam vertical 600x900 (strict exact title match only)
        // 4. Wikipedia batched official box art (fallback)
        let mut chosen = if !api_key.trim().is_empty() {
            match covers::try_steamgriddb_best(&query, &api_key).await {
                Some(c) => Some(c),
                None => match covers::try_imdb_best_poster(&query, platform.as_deref(), &folder_name).await {
                    Some(c) => Some(c),
                    None => match covers::try_steam_vertical_best(&query).await {
                        Some(c) => Some(c),
                        None => wiki_map.get(&id).cloned(),
                    },
                },
            }
        } else {
            match covers::try_imdb_best_poster(&query, platform.as_deref(), &folder_name).await {
                Some(c) => Some(c),
                None => match covers::try_steam_vertical_best(&query).await {
                    Some(c) => Some(c),
                    None => wiki_map.get(&id).cloned(),
                },
            }
        };

        // Fuzzy canonical-title rescue pass for messy folder names (typos, glued digits, missing accents/colons)
        if chosen.is_none() {
            if let Some(canon) = covers::resolve_canonical_wiki_title(&query).await {
                if canon.to_lowercase() != query.to_lowercase() {
                    chosen = match covers::try_imdb_best_poster(&canon, platform.as_deref(), &folder_name).await {
                        Some(c) => Some(c),
                        None => match covers::try_steam_vertical_best(&canon).await {
                            Some(c) => Some(c),
                            None => {
                                let single = vec![(id.clone(), canon.clone())];
                                let wiki_fb = covers::batch_lookup_wikipedia_covers(&single).await;
                                wiki_fb.get(&id).cloned()
                            }
                        },
                    };
                }
            }
        }

        let outcome = match chosen {
            Some(cand) => covers::download_cover_to_disk(&id, &cand.url)
                .await
                .map(|p| {
                    let official = if matches!(cand.source.as_str(), "IMDb" | "Wikipedia") {
                        let c = covers::canonical_title(&cand.title);
                        if c.len() >= 2 { Some(c) } else { None }
                    } else {
                        None
                    };
                    (p, cand.source, official)
                }),
            None => Err("No exact match".to_string()),
        };

        match outcome {
            Ok((saved_path, source, official_title)) => {
                downloaded += 1;
                let mut resolved_display_title = title.clone();
                {
                    let mut guard = state.library.lock().unwrap();
                    if let Some(game) = guard.games.iter_mut().find(|g| g.id == id) {
                        game.cover_path = Some(saved_path.clone());
                        game.cover_source = Some(source.clone());
                        if !game.is_custom_title {
                            if let Some(official) = official_title {
                                game.title = official.clone();
                                game.search_query = official.clone();
                                resolved_display_title = official;
                            }
                        }
                    }
                    let _ = storage::save_library(&guard);
                }
                let _ = app.emit(
                    "cover-progress",
                    CoverBatchProgress {
                        current: idx + 1,
                        total,
                        game_id: id,
                        game_title: resolved_display_title,
                        success: true,
                        cover_path: Some(saved_path),
                        source: Some(source),
                    },
                );
            }
            Err(_) => {
                let _ = app.emit(
                    "cover-progress",
                    CoverBatchProgress {
                        current: idx + 1,
                        total,
                        game_id: id,
                        game_title: title,
                        success: false,
                        cover_path: None,
                        source: None,
                    },
                );
            }
        }
        // Polite delay between image downloads so Wikimedia never rate-limits
        tokio::time::sleep(std::time::Duration::from_millis(220)).await;
    }

    Ok(downloaded)
}

#[tauri::command]
async fn fetch_single_synopsis(id: String, state: State<'_, AppState>) -> Result<GameEntry, String> {
    let query = {
        let guard = state.library.lock().unwrap();
        let game = guard
            .games
            .iter()
            .find(|g| g.id == id)
            .ok_or_else(|| "Game not found.".to_string())?;
        if game.search_query.trim().is_empty() {
            game.title.clone()
        } else {
            game.search_query.clone()
        }
    };

    let (text, lang) = synopsis::fetch_single_synopsis(&scanner::expand_franchise_prefix(
        &scanner::normalize_title_spacing(&query),
    ))
    .await?;

    let mut guard = state.library.lock().unwrap();
    let game = guard
        .games
        .iter_mut()
        .find(|g| g.id == id)
        .ok_or_else(|| "Game not found.".to_string())?;
    game.synopsis = Some(text);
    game.synopsis_lang = Some(lang);
    let cloned = game.clone();
    storage::save_library(&guard)?;
    Ok(cloned)
}

#[tauri::command]
async fn fetch_missing_synopses(
    app: AppHandle,
    only_ready: bool,
    state: State<'_, AppState>,
) -> Result<usize, String> {
    let targets: Vec<(String, String)> = {
        let guard = state.library.lock().unwrap();
        guard
            .games
            .iter()
            .filter(|g| {
                !g.is_hidden
                    && (!only_ready || g.status == GameStatus::Ready)
                    && g.synopsis
                        .as_deref()
                        .map(|s| s.trim().is_empty())
                        .unwrap_or(true)
            })
            .map(|g| {
                let q = if g.search_query.trim().is_empty() {
                    g.title.clone()
                } else {
                    g.search_query.clone()
                };
                (
                    g.id.clone(),
                    scanner::expand_franchise_prefix(&scanner::normalize_title_spacing(&q)),
                )
            })
            .collect()
    };

    if targets.is_empty() {
        return Ok(0);
    }

    let found_map = synopsis::batch_lookup_synopses(&targets).await;
    let count = found_map.len();

    if count > 0 {
        let updated_games = {
            let mut guard = state.library.lock().unwrap();
            for g in guard.games.iter_mut() {
                if let Some((text, lang)) = found_map.get(&g.id) {
                    g.synopsis = Some(text.clone());
                    g.synopsis_lang = Some(lang.clone());
                }
            }
            let _ = storage::save_library(&guard);
            guard.games.clone()
        };
        let _ = app.emit("synopses-updated", updated_games);
    }

    Ok(count)
}

#[tauri::command]
fn clear_cover_cache(state: State<AppState>) -> Result<usize, String> {
    let removed = storage::clear_all_covers()?;
    let mut guard = state.library.lock().unwrap();
    for g in guard.games.iter_mut() {
        g.cover_path = None;
        g.cover_source = None;
    }
    storage::save_library(&guard)?;
    Ok(removed)
}

#[tauri::command]
fn get_folder_size(id: String, state: State<AppState>) -> Result<u64, String> {
    let path = {
        let guard = state.library.lock().unwrap();
        let game = guard
            .games
            .iter()
            .find(|g| g.id == id)
            .ok_or_else(|| "Game not found.".to_string())?;
        game.folder_path.clone()
    };
    let size = calc_dir_size(Path::new(&path));
    let mut guard = state.library.lock().unwrap();
    if let Some(game) = guard.games.iter_mut().find(|g| g.id == id) {
        game.folder_size_bytes = Some(size);
    }
    let _ = storage::save_library(&guard);
    Ok(size)
}

fn calc_dir_size(root: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    let mut visited = 0usize;
    while let Some(dir) = stack.pop() {
        visited += 1;
        if visited > 4000 {
            break;
        }
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if let Ok(meta) = entry.metadata() {
                    if meta.is_file() {
                        total = total.saturating_add(meta.len());
                    } else if meta.is_dir() {
                        stack.push(path);
                    }
                }
            }
        }
    }
    total
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let initial = storage::load_library();
    let gamepad_config = Arc::new(Mutex::new(GamepadConfigState {
        enabled: initial.config.gamepad_enabled,
        combo: initial.config.gamepad_combo.clone(),
    }));
    let gamepad_shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_on_exit = Arc::clone(&gamepad_shutdown);
    let gp_setup = Arc::clone(&gamepad_config);
    let sd_setup = Arc::clone(&gamepad_shutdown);

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState {
            library: Mutex::new(initial),
            running: Arc::new(Mutex::new(HashMap::new())),
            gamepad_config,
            _gamepad_shutdown: gamepad_shutdown,
        })
        .setup(move |app| {
            gamepad::spawn_global_hotkey_listener(
                app.handle().clone(),
                Arc::clone(&gp_setup),
                Arc::clone(&sd_setup),
            );
            Ok(())
        })
        .on_window_event(move |_win, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                shutdown_on_exit.store(true, Ordering::Relaxed);
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_library,
            get_running_games,
            play_nav_sound,
            get_covers_dir,
            get_storage_info,
            scan_library,
            launch_game,
            stop_game,
            open_game_folder,
            open_path,
            update_game,
            update_config,
            search_game_covers,
            set_cover_from_url,
            set_cover_from_local_file,
            remove_cover,
            fetch_single_cover,
            fetch_missing_covers,
            fetch_single_synopsis,
            fetch_missing_synopses,
            clear_cover_cache,
            get_folder_size,
        ])
        .run(tauri::generate_context!())
        .expect("Failed to run RecompHub");
}
