use crate::lnk_parser::{parse_lnk_file, parse_url_file};
use crate::models::{ExecutableCandidate, GameEntry, GameStatus, ScanSummary};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

const IGNORED_TOP_FOLDERS: &[&str] = &[
    "_usb_g_backup",
    "pkg",
    "backups",
    "backup",
    "saves",
    "tools",
    "redist",
    "__macosx",
];

const SKIP_SUBDIRS: &[&str] = &[
    "backup",
    "backups",
    "_backup",
    "saves",
    "saves-backup",
    "logs",
    "dump",
    "game",
    "juego",
    "update",
    "keys",
    "zig",
    "python",
    "toolchain",
    "tools",
    "cmake",
    "src",
    "tests",
    "extern",
    "docs",
    "licenses",
    "assets",
    "res",
    "mods",
    "sdk",
    "data",
    "locales",
    "resources",
    "build-cache",
    "obj",
    "intermediates",
    "node_modules",
    ".git",
    "userdata",
    "cache",
    "replays",
    "shaders",
    "shader-cache",
    "upscalers",
    "romfs",
    "exefs",
    "movies",
    "movie",
    "video",
    "videos",
    "audio",
    "sound",
    "textures",
    "texture",
    "llvm",
    "redist",
    "_commonredist",
    "directx",
    "installers",
    "temp",
    "tmp",
    "odysseygen",
    "miirendering",
    "ocarina",
    "raiders",
    "mkw 1.8.0 update",
];

const PRIORITY_SUBDIRS: &[&str] = &[
    "port",
    "recomp",
    "launcher",
    "release",
    "dist",
    "windows",
    "win64",
    "win32",
    "x64",
    "play",
];

const NOISE_EXE_PATTERNS: &[&str] = &[
    "crashpad",
    "crashreporter",
    "unitycrashhandler",
    "ueprereqsetup",
    "qtwebengineprocess",
    "chrome_elf",
    "cefsimple",
    "squirrel",
    "unins",
    "vc_redist",
    "vcredist",
    "dxsetup",
    "dxwebsetup",
    "elevate",
    "extract-xiso",
    "-probe",
    "_probe",
    "capabilities",
    "xlate",
    "shadergen",
    "glslang",
    "spirv-",
    "ninja.exe",
    "zig.exe",
    "python.exe",
    "pythonw.exe",
    "bsdtar",
    "pkg_extractor",
    "hlbuild",
    "7z.exe",
    "cmake.exe",
    "clang",
    "ffmpeg.exe",
    "createdump",
    "dotnet.exe",
    "updater",
    "patcher",
    "report-tool",
    "xdelta",
    "hactool",
];

pub fn scan_all_folders(
    root_folders: &[String],
    existing_games: &[GameEntry],
) -> (Vec<GameEntry>, ScanSummary) {
    let start = Instant::now();
    let mut existing_by_path: HashMap<String, GameEntry> = HashMap::new();
    for g in existing_games {
        existing_by_path.insert(g.folder_path.to_lowercase(), g.clone());
    }

    let mut result: Vec<GameEntry> = Vec::new();
    let mut seen_paths: HashSet<String> = HashSet::new();
    let mut new_games = 0usize;

    for root in root_folders {
        let root_path = Path::new(root);
        if !root_path.exists() || !root_path.is_dir() {
            continue;
        }

        // If the user pointed directly at a single port folder (e.g. `D:\Games\MyPort`),
        // add it as a single game entry instead of scanning its internal subfolders as games.
        if looks_like_single_game_folder(root_path) {
            let folder_name = root_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| root.clone());
            process_game_folder(
                root_path,
                &folder_name,
                root,
                &mut existing_by_path,
                &mut seen_paths,
                &mut result,
                &mut new_games,
            );
            continue;
        }

        let entries = match fs::read_dir(root_path) {
            Ok(e) => e,
            Err(_) => continue,
        };

        for entry in entries.flatten() {
            let path = entry.path();
            let file_name = entry.file_name().to_string_lossy().to_string();
            let lower_name = file_name.to_lowercase();

            if file_name.starts_with('.') {
                continue;
            }

            if path.is_dir() {
                if should_ignore_top_folder(&lower_name) {
                    continue;
                }
                process_game_folder(
                    &path,
                    &file_name,
                    root,
                    &mut existing_by_path,
                    &mut seen_paths,
                    &mut result,
                    &mut new_games,
                );
            } else if path.is_file() {
                // Support loose .lnk / .url files inside a root folder (e.g. a Shortcuts folder)
                let ext = path
                    .extension()
                    .map(|e| e.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                if ext != "lnk" && ext != "url" {
                    continue;
                }

                let key = path.to_string_lossy().to_lowercase();
                if !seen_paths.insert(key.clone()) {
                    continue;
                }

                let stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| file_name.clone());

                let info = if ext == "lnk" {
                    parse_lnk_file(&path)
                } else {
                    parse_url_file(&path)
                };

                let candidate = match info {
                    Some(i) if Path::new(&i.target_path).exists() || ext == "url" => {
                        ExecutableCandidate {
                            path: i.target_path,
                            label: file_name.clone(),
                            kind: "shortcut".to_string(),
                            score: 200,
                            args: i.args,
                            working_dir: i.working_dir,
                        }
                    }
                    _ => ExecutableCandidate {
                        path: path.to_string_lossy().to_string(),
                        label: file_name.clone(),
                        kind: "shortcut".to_string(),
                        score: 180,
                        args: None,
                        working_dir: path.parent().map(|p| p.to_string_lossy().to_string()),
                    },
                };

                if let Some(mut prev) = existing_by_path.remove(&key) {
                    prev.candidates = vec![candidate];
                    prev.status = GameStatus::Ready;
                    result.push(prev);
                } else {
                    new_games += 1;
                    let (clean_title, search_query, platform) = clean_game_metadata(&stem);
                    result.push(GameEntry {
                        id: stable_id(&path),
                        folder_name: stem,
                        folder_path: path.to_string_lossy().to_string(),
                        root_folder: root.clone(),
                        title: clean_title,
                        is_custom_title: false,
                        search_query,
                        platform,
                        status: GameStatus::Ready,
                        executable_path: Some(candidate.path.clone()),
                        working_dir: candidate.working_dir.clone(),
                        launch_args: candidate.args.clone().unwrap_or_default(),
                        is_custom_executable: false,
                        candidates: vec![candidate],
                        cover_path: None,
                        cover_source: None,
                        cover_url: None,
                        discord_cover_url: None,
                        is_favorite: false,
                        is_hidden: false,
                        play_count: 0,
                        last_played: None,
                        tags: Vec::new(),
                        notes: String::new(),
                        synopsis: None,
                        synopsis_lang: None,
                        detected_version: None,
                        folder_size_bytes: None,
                    });
                }
            }
        }
    }

    // Keep manually added entries whose folders are still present even if root was temporarily unavailable
    result.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));

    let ready_count = result.iter().filter(|g| g.status == GameStatus::Ready).count();
    let setup_count = result
        .iter()
        .filter(|g| g.status == GameStatus::SetupOnly)
        .count();
    let incomplete_count = result
        .iter()
        .filter(|g| g.status == GameStatus::Incomplete)
        .count();

    let summary = ScanSummary {
        total_found: result.len(),
        ready_count,
        setup_count,
        incomplete_count,
        new_games,
        elapsed_ms: start.elapsed().as_millis(),
    };

    (result, summary)
}

fn process_game_folder(
    path: &Path,
    file_name: &str,
    root: &str,
    existing_by_path: &mut HashMap<String, GameEntry>,
    seen_paths: &mut HashSet<String>,
    result: &mut Vec<GameEntry>,
    new_games: &mut usize,
) {
    let key = path.to_string_lossy().to_lowercase();
    if !seen_paths.insert(key.clone()) {
        return;
    }

    let candidates = collect_candidates_in_folder(path, file_name);
    let detected_version = detect_version_in_folder(path, file_name);
    let status = determine_status(&candidates);

    let (best_exe, best_workdir, best_args) = match candidates.first() {
        Some(c) => (
            Some(c.path.clone()),
            c.working_dir.clone().or_else(|| {
                Path::new(&c.path)
                    .parent()
                    .map(|p| p.to_string_lossy().to_string())
            }),
            c.args.clone().unwrap_or_default(),
        ),
        None => (None, None, String::new()),
    };

    let (mut refined_title, mut refined_query, refined_platform) =
        refine_metadata_from_contents(path, file_name);

    // If the folder itself has a generic name (e.g. "New folder", "port", "release", "win64"),
    // infer a meaningful title from the best executable's PE metadata or filename.
    if is_generic_folder_name(file_name) {
        if let Some(best) = candidates.first() {
            let inferred = infer_title_from_candidate(best);
            if let Some(clean) = inferred {
                refined_title = clean.clone();
                refined_query = clean;
            }
        }
    }

    if let Some(mut prev) = existing_by_path.remove(&key) {
        prev.candidates = candidates;
        prev.detected_version = detected_version.or(prev.detected_version);

        // Upgrade previously misclassified default platform or generic/shortened title
        // ONLY when the user has not manually customized the title.
        let detected_plat =
            refined_platform.or_else(|| detect_platform_from_files(path, file_name));
        if let Some(dp) = detected_plat {
            if prev.platform.is_none()
                || (file_name.eq_ignore_ascii_case("ocarinaremake")
                    && prev.platform.as_deref() == Some("N64 / 3DS"))
                || (file_name.eq_ignore_ascii_case("dk")
                    && prev.platform.as_deref() == Some("Nintendo"))
            {
                prev.platform = Some(dp);
            }
        }
        if !prev.is_custom_title {
            let prev_lower = prev.title.to_lowercase();
            let prev_spaced = normalize_title_spacing(&prev.title);
            let should_upgrade_title = (file_name.eq_ignore_ascii_case("dk")
                && prev.title == "Donkey Kong"
                && refined_title != "Donkey Kong")
                || is_generic_folder_name(&prev.title)
                || (prev_lower.starts_with("zelda ")
                    && refined_title.to_lowercase().starts_with("the legend of zelda:"))
                || (prev_lower.contains(" of ") && prev.title.contains(" Of "))
                || (prev_spaced != prev.title && !prev_spaced.is_empty());
            if should_upgrade_title && !refined_title.is_empty() {
                prev.title = refined_title;
                prev.search_query = refined_query;
            }
        }

        let custom_still_exists = prev.is_custom_executable
            && prev
                .executable_path
                .as_deref()
                .map(|p| Path::new(p).exists())
                .unwrap_or(false);

        if !custom_still_exists {
            prev.executable_path = best_exe;
            prev.working_dir = best_workdir;
            if prev.launch_args.is_empty() && !best_args.is_empty() {
                prev.launch_args = best_args;
            }
            prev.is_custom_executable = false;
            prev.status = status;
        } else {
            prev.status = GameStatus::Ready;
        }

        if let Some(cp) = prev.cover_path.as_deref() {
            if !Path::new(cp).exists() {
                prev.cover_path = None;
                prev.cover_source = None;
            }
        }

        result.push(prev);
    } else {
        *new_games += 1;
        let resolved_platform =
            refined_platform.or_else(|| detect_platform_from_files(path, file_name));
        let id = stable_id(path);

        result.push(GameEntry {
            id,
            folder_name: file_name.to_string(),
            folder_path: path.to_string_lossy().to_string(),
            root_folder: root.to_string(),
            title: refined_title,
            is_custom_title: false,
            search_query: refined_query,
            platform: resolved_platform,
            status,
            executable_path: best_exe,
            working_dir: best_workdir,
            launch_args: best_args,
            is_custom_executable: false,
            candidates,
            cover_path: None,
            cover_source: None,
            cover_url: None,
            discord_cover_url: None,
            is_favorite: false,
            is_hidden: false,
            play_count: 0,
            last_played: None,
            tags: Vec::new(),
            notes: String::new(),
            synopsis: None,
            synopsis_lang: None,
            detected_version,
            folder_size_bytes: None,
        });
    }
}

/// Detects whether a root folder chosen by the user is a single game port (e.g. `D:\Games\MyPort`)
/// rather than a collection folder containing many games (e.g. `D:\Games\Ports`).
pub fn looks_like_single_game_folder(root: &Path) -> bool {
    let Ok(entries) = fs::read_dir(root) else {
        return false;
    };

    let mut non_ignored_subdirs: Vec<String> = Vec::new();
    let mut has_root_game_exe = false;
    let mut has_port_marker = false;
    let mut has_launcher_or_rom_subdir = false;

    for entry in entries.flatten().take(80) {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_lowercase();

        if ft.is_file() {
            if lower.ends_with(".exe") && !is_noise_exe(&lower) && !is_setup_exe(&lower) {
                has_root_game_exe = true;
            }
            if matches!(
                lower.as_str(),
                "pipeline-cache.bin"
                    | "romfs-index.bin"
                    | "totk-install.json"
                    | "totk.ini"
                    | "portable.txt"
                    | "shader-programs.bin"
            ) {
                has_port_marker = true;
            }
        } else if ft.is_dir() {
            if lower.starts_with('.') || should_ignore_top_folder(&lower) || lower.contains("backup") {
                continue;
            }
            if matches!(
                lower.as_str(),
                "romfs" | "exefs" | "shader-cache" | "build-kit" | "build-cache" | "romfs-patches"
            ) {
                has_port_marker = true;
            }
            if lower.contains("launcher") {
                has_launcher_or_rom_subdir = true;
            } else {
                let p = entry.path();
                if p.join("romfs").is_dir() || p.join("exefs").is_dir() {
                    has_launcher_or_rom_subdir = true;
                }
            }
            non_ignored_subdirs.push(lower);
        }
    }

    if has_root_game_exe || has_port_marker {
        return true;
    }
    non_ignored_subdirs.len() <= 3 && has_launcher_or_rom_subdir
}

fn refine_metadata_from_contents(path: &Path, folder_name: &str) -> (String, String, Option<String>) {
    let lower = folder_name.to_lowercase();
    if lower == "dk" {
        // Distinguish a Donkey Kong Bananza port folder from an empty placeholder folder
        if path.join("DKB-Launcher").is_dir() || path.join("DKB-Launcher.exe").is_file() {
            return (
                "Donkey Kong Bananza".to_string(),
                "Donkey Kong Bananza".to_string(),
                Some("Switch 2".to_string()),
            );
        }
    }
    if lower == "totk" || path.join("totk.exe").is_file() {
        return (
            "The Legend of Zelda: Tears of the Kingdom".to_string(),
            "The Legend of Zelda: Tears of the Kingdom".to_string(),
            Some("Switch".to_string()),
        );
    }
    clean_game_metadata(folder_name)
}

fn should_ignore_top_folder(lower_name: &str) -> bool {
    if IGNORED_TOP_FOLDERS.contains(&lower_name) {
        return true;
    }
    if lower_name.ends_with("-old") || lower_name.starts_with("_backup") {
        return true;
    }
    false
}

fn should_skip_subdir(lower_name: &str) -> bool {
    if SKIP_SUBDIRS.contains(&lower_name) {
        return true;
    }
    if lower_name.starts_with("_backup")
        || lower_name.starts_with("backup-")
        || lower_name.starts_with("pre-update")
        || lower_name.starts_with("saves")
        || lower_name.contains("backup")
    {
        return true;
    }
    false
}

fn is_noise_exe(lower_file: &str) -> bool {
    if NOISE_EXE_PATTERNS.iter().any(|p| lower_file.contains(p)) {
        return true;
    }
    // Skip generator/extractor CLI tools (e.g. lasgen.exe, skywardgen.exe, skywardextract.exe, rando-gen.exe)
    let stem = lower_file.trim_end_matches(".exe");
    if stem.ends_with("gen") && stem.len() > 3 {
        return true;
    }
    if stem.ends_with("extract") || stem.ends_with("extractor") {
        return true;
    }
    if stem == "qilin" {
        return true;
    }
    false
}

fn is_setup_exe(lower_file: &str) -> bool {
    lower_file.contains("setup") || lower_file.contains("install")
}

fn collect_candidates_in_folder(folder: &Path, folder_name: &str) -> Vec<ExecutableCandidate> {
    let mut candidates: Vec<ExecutableCandidate> = Vec::new();
    let mut seen_exe_paths: HashSet<String> = HashSet::new();

    // Tokenize folder name for matching score
    let folder_tokens = extract_tokens(folder_name);

    // Prioritized breadth-first search with depth limit 4 so nested zip extractions
    // (`Game\Game-v1.0-win64\Game-v1.0-win64\port\game.exe`) are still discovered instantly.
    let mut queue: std::collections::VecDeque<(PathBuf, usize)> = std::collections::VecDeque::new();
    queue.push_back((folder.to_path_buf(), 0));
    let mut visited_dirs = 0usize;

    while let Some((dir, depth)) = queue.pop_front() {
        visited_dirs += 1;
        if visited_dirs > 85 {
            break;
        }

        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => continue,
        };

        for entry in entries.flatten() {
            let file_type = match entry.file_type() {
                Ok(ft) => ft,
                Err(_) => continue,
            };
            // Never follow symlinks/junctions to avoid loops
            if file_type.is_symlink() {
                continue;
            }
            let path = entry.path();
            let file_name = entry.file_name().to_string_lossy().to_string();
            let lower_file = file_name.to_lowercase();

            if file_type.is_dir() {
                if depth < 4 && !should_skip_subdir(&lower_file) {
                    if is_priority_subdir(&lower_file) {
                        queue.push_front((path, depth + 1));
                    } else {
                        queue.push_back((path, depth + 1));
                    }
                }
                continue;
            }

            if !file_type.is_file() {
                continue;
            }

            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();

            let rel_path = path
                .strip_prefix(folder)
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|_| file_name.clone());
            let rel_lower = rel_path.to_lowercase();

            if ext == "lnk" || ext == "url" {
                let (target, args, work_dir, resolved) = if ext == "lnk" {
                    match parse_lnk_file(&path) {
                        Some(info) if Path::new(&info.target_path).exists() => (
                            info.target_path,
                            info.args,
                            info.working_dir,
                            true,
                        ),
                        _ => (
                            path.to_string_lossy().to_string(),
                            None,
                            path.parent().map(|p| p.to_string_lossy().to_string()),
                            false,
                        ),
                    }
                } else {
                    match parse_url_file(&path) {
                        Some(info) => (info.target_path, info.args, info.working_dir, true),
                        None => continue,
                    }
                };

                let key = target.to_lowercase();
                if seen_exe_paths.insert(key) {
                    let score = 190 - (depth as i32 * 10) + if resolved { 15 } else { 0 };
                    candidates.push(ExecutableCandidate {
                        path: target,
                        label: format!("Shortcut: {}", rel_path),
                        kind: "shortcut".to_string(),
                        score,
                        args,
                        working_dir: work_dir,
                    });
                }
            } else if ext == "exe" {
                if is_noise_exe(&lower_file) {
                    continue;
                }

                let full_path = path.to_string_lossy().to_string();
                let key = full_path.to_lowercase();
                if !seen_exe_paths.insert(key) {
                    continue;
                }

                let stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| file_name.clone());
                let stem_lower = stem.to_lowercase();

                let is_setup = is_setup_exe(&lower_file);
                let is_launcher = stem_lower.contains("launcher")
                    || stem_lower.starts_with("play ")
                    || stem_lower.starts_with("play_")
                    || stem_lower.starts_with("play-");
                let is_config = stem_lower.contains("configuration") || stem_lower.contains("config");

                let mut score: i32 = 100;

                // Kind scoring
                let kind = if is_setup {
                    score -= 90;
                    "setup"
                } else if is_launcher {
                    score += 48;
                    "launcher"
                } else if is_config {
                    score -= 25;
                    "game"
                } else {
                    "game"
                };

                // Depth scoring (prefer shallower entrypoints)
                score -= (depth as i32) * 8;

                // Subfolder location scoring
                if rel_lower.contains("\\port\\")
                    || rel_lower.contains("\\recomp\\")
                    || rel_lower.contains("\\launcher\\")
                {
                    score += 22;
                }
                if rel_lower.contains("\\prebuilt\\")
                    || rel_lower.contains("\\runtime\\")
                    || rel_lower.contains("\\engine\\")
                    || rel_lower.contains("\\kit\\")
                    || rel_lower.contains("\\bin\\")
                    || rel_lower.contains("\\build\\")
                {
                    score -= 32;
                }

                // Prefer executable name matching folder name tokens
                let exe_tokens = extract_tokens(&stem);
                let overlap = exe_tokens
                    .iter()
                    .filter(|t| {
                        folder_tokens
                            .iter()
                            .any(|ft| ft == *t || (t.len() >= 4 && ft.starts_with(t.as_str())) || (ft.len() >= 4 && t.starts_with(ft.as_str())))
                    })
                    .count();
                score += (overlap as i32) * 18;

                // Penalize multiplayer-only when launcher/singleplayer exists
                if stem_lower.ends_with("-mp") || stem_lower.ends_with("_mp") {
                    score -= 6;
                }

                // Version bonus so newer version wins when two folders coexist (e.g. 0.24.0 vs 0.2.0)
                if let Some(ver_score) = extract_version_rank(&rel_path) {
                    score += ver_score;
                }

                // Slight bonus for larger binaries only as a tie-breaker between game vs tiny CLI
                if let Ok(meta) = entry.metadata() {
                    if meta.len() > 2_000_000 {
                        score += 6;
                    }
                }

                candidates.push(ExecutableCandidate {
                    path: full_path,
                    label: rel_path,
                    kind: kind.to_string(),
                    score,
                    args: None,
                    working_dir: path.parent().map(|p| p.to_string_lossy().to_string()),
                });
            } else if ext == "bat" || ext == "cmd" {
                let lower_stem = lower_file.trim_end_matches(".bat").trim_end_matches(".cmd");
                if lower_stem == "play"
                    || lower_stem.ends_with("-launcher")
                    || lower_stem.ends_with("_launcher")
                {
                    let full_path = path.to_string_lossy().to_string();
                    let key = full_path.to_lowercase();
                    if seen_exe_paths.insert(key) {
                        candidates.push(ExecutableCandidate {
                            path: full_path,
                            label: format!("Script: {}", rel_path),
                            kind: "script".to_string(),
                            score: 60 - (depth as i32 * 8),
                            args: None,
                            working_dir: path.parent().map(|p| p.to_string_lossy().to_string()),
                        });
                    }
                }
            }
        }
    }

    // Fallback pass: some PC-native / definitive-edition ports install executables inside
    // `game\`, `juego\`, `app\`, `program\`, `install\`, or `client\`.
    // Only inspect them if the main scan found nothing.
    if candidates.is_empty() {
        for sub in ["game", "Juego", "app", "program", "install", "client"] {
            let sub_path = folder.join(sub);
            if !sub_path.is_dir() {
                continue;
            }
            if let Ok(entries) = fs::read_dir(&sub_path) {
                for entry in entries.flatten() {
                    let Ok(ft) = entry.file_type() else {
                        continue;
                    };
                    if !ft.is_file() {
                        continue;
                    }
                    let path = entry.path();
                    let file_name = entry.file_name().to_string_lossy().to_string();
                    let lower_file = file_name.to_lowercase();
                    let ext = path
                        .extension()
                        .map(|e| e.to_string_lossy().to_lowercase())
                        .unwrap_or_default();
                    if ext != "exe" || is_noise_exe(&lower_file) {
                        continue;
                    }
                    let full_path = path.to_string_lossy().to_string();
                    let key = full_path.to_lowercase();
                    if !seen_exe_paths.insert(key) {
                        continue;
                    }
                    let stem = path
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| file_name.clone());
                    let stem_lower = stem.to_lowercase();
                    let is_launcher = stem_lower.contains("launcher")
                        || stem_lower.starts_with("play ")
                        || stem_lower.starts_with("play_")
                        || stem_lower.starts_with("play-");
                    let is_config =
                        stem_lower.contains("configuration") || stem_lower.contains("config");
                    let is_setup = is_setup_exe(&lower_file);
                    let mut score = 92;
                    let kind = if is_setup {
                        score -= 90;
                        "setup"
                    } else if is_launcher {
                        score += 50;
                        "launcher"
                    } else if is_config {
                        score -= 25;
                        "game"
                    } else {
                        "game"
                    };
                    if stem_lower.ends_with("_orig") || stem_lower.ends_with("-orig") {
                        score -= 30;
                    }
                    if stem_lower.contains("definitive") || stem_lower.contains("remaster") {
                        score += 18;
                    }
                    if let Ok(meta) = entry.metadata() {
                        if meta.len() > 2_000_000 {
                            score += 6;
                        }
                    }
                    let rel_path = format!("{}\\{}", sub, file_name);
                    candidates.push(ExecutableCandidate {
                        path: full_path,
                        label: rel_path,
                        kind: kind.to_string(),
                        score,
                        args: None,
                        working_dir: path.parent().map(|p| p.to_string_lossy().to_string()),
                    });
                }
            }
        }
    }

    candidates.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.label.cmp(&b.label)));
    candidates.truncate(12);
    candidates
}

fn determine_status(candidates: &[ExecutableCandidate]) -> GameStatus {
    if candidates.is_empty() {
        return GameStatus::Incomplete;
    }
    if candidates.iter().any(|c| c.kind != "setup") {
        GameStatus::Ready
    } else {
        GameStatus::SetupOnly
    }
}

fn extract_tokens(s: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in s.chars() {
        if ch.is_alphanumeric() {
            current.push(ch.to_ascii_lowercase());
        } else if !current.is_empty() {
            if current.len() >= 2 && !is_stopword(&current) {
                tokens.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        }
    }
    if !current.is_empty() && current.len() >= 2 && !is_stopword(&current) {
        tokens.push(current);
    }
    tokens
}

fn is_stopword(word: &str) -> bool {
    matches!(
        word,
        "pc" | "port" | "recomp" | "windows" | "win32" | "win64" | "x64" | "x86" | "the" | "of" | "and"
    )
}

fn extract_version_rank(path_str: &str) -> Option<i32> {
    static VER_RE: OnceLock<Regex> = OnceLock::new();
    let re = VER_RE.get_or_init(|| Regex::new(r"v?(\d+)\.(\d+)(?:\.(\d+))?").unwrap());
    let caps = re.captures(path_str)?;
    let major: i32 = caps.get(1)?.as_str().parse().ok()?;
    let minor: i32 = caps.get(2)?.as_str().parse().ok()?;
    let patch: i32 = caps
        .get(3)
        .and_then(|m| m.as_str().parse().ok())
        .unwrap_or(0);
    // Bounded small rank so version breaks ties without overriding launcher bonuses
    let raw = (major * 20 + minor).min(40);
    Some(raw + (patch.min(9) / 3))
}

fn detect_version_in_folder(folder: &Path, folder_name: &str) -> Option<String> {
    static VER_RE: OnceLock<Regex> = OnceLock::new();
    let re = VER_RE.get_or_init(|| Regex::new(r"(?i)v?(\d+\.\d+(?:\.\d+)?)").unwrap());

    if let Some(m) = re.find(folder_name) {
        return Some(m.as_str().trim_start_matches(['v', 'V']).to_string());
    }
    if let Ok(entries) = fs::read_dir(folder) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                let name = entry.file_name().to_string_lossy().to_string();
                let lower = name.to_lowercase();
                if lower.contains("backup") || lower.contains("update") || lower.contains("game") || lower.contains("juego") {
                    continue;
                }
                if let Some(m) = re.find(&name) {
                    let v = m.as_str().trim_start_matches(['v', 'V']).to_string();
                    if v != "64" && v != "32" {
                        return Some(v);
                    }
                }
            }
        }
    }
    None
}

fn stable_id(path: &Path) -> String {
    let normalized = path.to_string_lossy().to_lowercase();
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in normalized.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("g-{:016x}", hash)
}

/// Cleans messy recomp/port folder names into accurate official titles,
/// search queries for cover fetching, and inferred original platforms.
pub fn clean_game_metadata(raw_name: &str) -> (String, String, Option<String>) {
    let lower = raw_name.trim().to_lowercase();

    // Curated mapping for common abbreviations & typos in port collections
    let known: &[(&str, &str, Option<&str>)] = &[
        ("astralchain", "Astral Chain", Some("Switch")),
        ("astral chain", "Astral Chain", Some("Switch")),
        ("asuraswrath", "Asura's Wrath", Some("PS3 / X360")),
        ("bayonetta3", "Bayonetta 3", Some("Switch")),
        ("blodborne", "Bloodborne", Some("PS4")),
        ("bloodborne", "Bloodborne", Some("PS4")),
        ("codeveronica", "Resident Evil - Code: Veronica", Some("Dreamcast / PS2")),
        ("conker reloaded", "Conker: Live & Reloaded", Some("Xbox")),
        ("dantes inferno", "Dante's Inferno", Some("PS3 / X360")),
        ("dk", "Donkey Kong", Some("Nintendo")),
        ("god of war 3 remastered", "God of War III Remastered", Some("PS4")),
        ("gow ascension", "God of War: Ascension", Some("PS3")),
        ("gravity rush 2", "Gravity Rush 2", Some("PS4")),
        ("gravityrush remastered", "Gravity Rush Remastered", Some("PS4")),
        ("jetsetradio", "Jet Set Radio Future", Some("Xbox")),
        ("links awakening", "The Legend of Zelda: Link's Awakening", Some("Switch")),
        ("lollipop chainsaw", "Lollipop Chainsaw", Some("PS3 / X360")),
        ("luiguis mansion 3", "Luigi's Mansion 3", Some("Switch")),
        ("mario 3d word", "Super Mario 3D World", Some("Wii U / Switch")),
        ("mario kart 8", "Mario Kart 8 Deluxe", Some("Switch")),
        ("mario kart wii", "Mario Kart Wii", Some("Wii")),
        ("mario kart world", "Mario Kart World", Some("Switch 2")),
        ("mario odyssey", "Super Mario Odyssey", Some("Switch")),
        ("mario wonder", "Super Mario Bros. Wonder", Some("Switch")),
        ("mariomaker2", "Super Mario Maker 2", Some("Switch")),
        ("mariostrikerswii", "Mario Strikers Charged", Some("Wii")),
        ("mscharged", "Mario Strikers Charged", Some("Wii")),
        ("marvelvscapcom2", "Marvel vs. Capcom 2", Some("Dreamcast")),
        ("metal gear rising", "Metal Gear Rising: Revengeance", Some("PS3 / PC")),
        ("metroid dread", "Metroid Dread", Some("Switch")),
        ("modern warfare 2", "Call of Duty: Modern Warfare 2", Some("PC / PS3")),
        ("ocarinaremake", "The Legend of Zelda: Ocarina of Time", Some("Switch 2")),
        ("orbitals", "Orbitals", Some("Switch 2")),
        ("pokemon za", "Pokémon Legends: Z-A", Some("Switch")),
        ("pokopia", "Pokémon Pokopia", Some("Switch 2")),
        ("silent hill 3", "Silent Hill 3", Some("PS2 / PC")),
        ("simphony of the night", "Castlevania: Symphony of the Night", Some("PS1")),
        ("simpsons road rage", "The Simpsons: Road Rage", Some("PS2 / GC")),
        ("skywar sword", "The Legend of Zelda: Skyward Sword", Some("Wii / Switch")),
        ("skywardrecomp", "The Legend of Zelda: Skyward Sword", Some("Wii / Switch")),
        ("sms-pc-port", "Super Mario Sunshine", Some("GameCube")),
        ("splatonraiders", "Splatoon Raiders", Some("Switch 2")),
        ("the last guardian", "The Last Guardian", Some("PS4")),
        ("twiligth princess", "The Legend of Zelda: Twilight Princess", Some("GC / Wii")),
        ("totk", "The Legend of Zelda: Tears of the Kingdom", Some("Switch")),
        ("yoshi", "Yoshi", Some("Nintendo")),
        ("zelda majoras mask 3d", "The Legend of Zelda: Majora's Mask 3D", Some("3DS")),
        ("zeldawwhdrecomp", "The Legend of Zelda: The Wind Waker HD", Some("Wii U")),
    ];

    for (key, title, platform) in known {
        if lower == *key || lower.starts_with(key) {
            return (
                (*title).to_string(),
                (*title).to_string(),
                platform.map(|s| s.to_string()),
            );
        }
    }

    // Generic smart cleanup for any other user folder:
    // 1. Strip bracketed/parenthesized release metadata ([010093801237C800], (USA), (NSP), (Update 1.4.0), etc.)
    static BRACKET_RE: OnceLock<Regex> = OnceLock::new();
    let bracket_re = BRACKET_RE.get_or_init(|| {
        Regex::new(r"(?i)\s*(\[[^\]]*\]|\((?:usa|eur|europe|jpn|japan|world|en|es|eng|esp|spa|lat|multi\d*|nsp|xci|nsz|iso|pkg|base game|update[^)]*|dlc[^)]*|rev\s*\d+|v?\d+\.\d+[^)]*|beta|alpha|pc|windows|win\d+|x64|x86[^)]*|repack|portable|clean|fix|hotfix|full|gog|steam|fitgirl|dodi|no-?dvd|crack)\))").unwrap()
    });
    // 2. Strip trailing port/build/version suffixes
    static CLEAN_RE: OnceLock<Regex> = OnceLock::new();
    let re = CLEAN_RE.get_or_init(|| {
        Regex::new(r"(?i)[-_\s]*(recomp(?:iled)?|decomp(?:iled)?|pc[-_\s]?port|port|portable|repack|windows|win32|win64|x64|x86_64|x86|v?\d+\.\d+(?:\.\d+)?|beta|alpha|hotfix|nightly.*|old|release|fitgirl|dodi)$").unwrap()
    });

    let mut cleaned = bracket_re.replace_all(raw_name.trim(), " ").to_string();
    for _ in 0..6 {
        let next = re
            .replace_all(&cleaned, "")
            .trim()
            .trim_end_matches(['-', '_', ' '])
            .to_string();
        if next == cleaned {
            break;
        }
        cleaned = next;
    }
    cleaned = cleaned.replace(['_', '.'], " ");

    // Split camelCase, acronyms, and glued sequel numbers (e.g. "MetalSlug3" -> "Metal Slug 3")
    let spaced = normalize_title_spacing(&cleaned);

    let title = format_title_case(&spaced);

    let final_title = if title.is_empty() {
        raw_name.to_string()
    } else {
        expand_franchise_prefix(&title)
    };

    (final_title.clone(), final_title, None)
}

/// Inserts missing spaces in camelCase, acronym-word boundaries, and glued sequel digits
/// (e.g. `MetalSlug3` -> `Metal Slug 3`, `Metal Slug3` -> `Metal Slug 3`, `3DWorld` -> `3D World`,
/// `HDCollection` -> `HD Collection`) while preserving console/tech tokens like `PS4`, `X360`,
/// `N64`, `3DS`, `2D`, `3D`, `4K`, `MGS3`, `GTA5`, `DX12`, `win64`, and `v2`.
pub fn normalize_title_spacing(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len() + 8);
    let mut alpha_run_len = 0usize;
    let mut alpha_run = String::new();

    for i in 0..chars.len() {
        let c = chars[i];
        let prev = if i > 0 { Some(chars[i - 1]) } else { None };
        let next = chars.get(i + 1).copied();

        if let Some(p) = prev {
            let split_lower_to_upper = p.is_lowercase() && c.is_uppercase();
            let split_acronym_to_word =
                p.is_uppercase() && c.is_uppercase() && next.map(|n| n.is_lowercase()).unwrap_or(false);
            let split_digit_to_word =
                p.is_ascii_digit() && c.is_uppercase() && next.map(|n| n.is_lowercase()).unwrap_or(false);
            let split_alpha_to_digit = p.is_lowercase()
                && c.is_ascii_digit()
                && alpha_run_len >= 3
                && !matches!(
                    alpha_run.to_lowercase().as_str(),
                    "win" | "ver" | "rev" | "fps" | "bit" | "sha" | "utf" | "x" | "ps" | "ns" | "sw" | "dx" | "mp" | "v"
                );

            if p != ' '
                && (split_lower_to_upper
                    || split_acronym_to_word
                    || split_digit_to_word
                    || split_alpha_to_digit)
            {
                out.push(' ');
            }
        }

        out.push(c);

        if c.is_alphabetic() {
            alpha_run_len += 1;
            alpha_run.push(c);
        } else {
            alpha_run_len = 0;
            alpha_run.clear();
        }
    }

    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_priority_subdir(lower_name: &str) -> bool {
    PRIORITY_SUBDIRS
        .iter()
        .any(|p| lower_name == *p || lower_name.starts_with(&format!("{}-", p)) || lower_name.starts_with(&format!("{}_", p)))
}

fn is_generic_folder_name(name: &str) -> bool {
    let lower = name.trim().to_lowercase();
    matches!(
        lower.as_str(),
        "" | "port"
            | "ports"
            | "game"
            | "games"
            | "recomp"
            | "release"
            | "build"
            | "dist"
            | "bin"
            | "win64"
            | "win32"
            | "windows"
            | "x64"
            | "launcher"
            | "app"
            | "new folder"
            | "nueva carpeta"
    )
}

/// Applies clean English title casing, keeping minor words lowercase unless
/// they start the title or immediately follow `:` or `-`.
fn format_title_case(input: &str) -> String {
    let words: Vec<&str> = input.split_whitespace().collect();
    let mut out = Vec::with_capacity(words.len());
    let mut cap_next = true;

    for w in words {
        let lower = w.to_lowercase();
        let is_minor = matches!(
            lower.as_str(),
            "of" | "the" | "and" | "in" | "for" | "to" | "a" | "an" | "at" | "on" | "by" | "vs" | "vs."
        );

        let formatted = if !cap_next && is_minor {
            lower
        } else {
            let mut cs = w.chars();
            match cs.next() {
                None => String::new(),
                Some(first) => first.to_uppercase().collect::<String>() + cs.as_str(),
            }
        };

        cap_next = w.ends_with(':') || w.ends_with('-');
        out.push(formatted);
    }

    out.join(" ")
}

/// Attempts to infer a clean game title from a winning executable/shortcut
/// when its enclosing folder has a generic name (e.g. `New folder`).
fn infer_title_from_candidate(cand: &ExecutableCandidate) -> Option<String> {
    let path = Path::new(&cand.path);
    if let Some(pe_name) = read_pe_product_name(path) {
        let (clean, _, _) = clean_game_metadata(&pe_name);
        if !clean.is_empty() && !is_generic_folder_name(&clean) {
            return Some(clean);
        }
    }

    let stem = path.file_stem()?.to_string_lossy().to_string();
    let trimmed = stem
        .trim_start_matches("Play ")
        .trim_start_matches("play_")
        .trim_start_matches("play-");
    let (clean, _, _) = clean_game_metadata(trimmed);
    if !clean.is_empty() && !is_generic_folder_name(&clean) && clean.len() >= 3 {
        Some(clean)
    } else {
        None
    }
}

/// Reads Windows PE `ProductName` / `FileDescription` from an executable using `version.dll`.
#[cfg(target_os = "windows")]
fn read_pe_product_name(exe_path: &Path) -> Option<String> {
    use core::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    if !exe_path.is_file() {
        return None;
    }
    let ext = exe_path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if ext != "exe" {
        return None;
    }

    #[link(name = "version")]
    extern "system" {
        fn GetFileVersionInfoSizeW(lptstr_filename: *const u16, lpdw_handle: *mut u32) -> u32;
        fn GetFileVersionInfoW(
            lptstr_filename: *const u16,
            dw_handle: u32,
            dw_len: u32,
            lp_data: *mut c_void,
        ) -> i32;
        fn VerQueryValueW(
            p_block: *const c_void,
            lp_sub_block: *const u16,
            lplp_buffer: *mut *mut c_void,
            pu_len: *mut u32,
        ) -> i32;
    }

    let wide_path: Vec<u16> = exe_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let mut handle: u32 = 0;
        let size = GetFileVersionInfoSizeW(wide_path.as_ptr(), &mut handle);
        if size == 0 || size > 512 * 1024 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(
            wide_path.as_ptr(),
            0,
            size,
            buf.as_mut_ptr() as *mut c_void,
        ) == 0
        {
            return None;
        }

        // Read first translation pair (lang + codepage)
        let trans_query: Vec<u16> = "\\VarFileInfo\\Translation\0".encode_utf16().collect();
        let mut trans_ptr: *mut c_void = std::ptr::null_mut();
        let mut trans_len: u32 = 0;
        let (lang, codepage) = if VerQueryValueW(
            buf.as_ptr() as *const c_void,
            trans_query.as_ptr(),
            &mut trans_ptr,
            &mut trans_len,
        ) != 0
            && !trans_ptr.is_null()
            && trans_len >= 4
        {
            let slice = std::slice::from_raw_parts(trans_ptr as *const u16, 2);
            (slice[0], slice[1])
        } else {
            (0x0409, 0x04B0)
        };

        for field in ["ProductName", "FileDescription"] {
            let sub = format!("\\StringFileInfo\\{:04x}{:04x}\\{}\0", lang, codepage, field);
            let sub_w: Vec<u16> = sub.encode_utf16().collect();
            let mut val_ptr: *mut c_void = std::ptr::null_mut();
            let mut val_len: u32 = 0;
            if VerQueryValueW(
                buf.as_ptr() as *const c_void,
                sub_w.as_ptr(),
                &mut val_ptr,
                &mut val_len,
            ) != 0
                && !val_ptr.is_null()
                && val_len > 1
            {
                let u16s = std::slice::from_raw_parts(val_ptr as *const u16, val_len as usize);
                let end = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
                let text = String::from_utf16_lossy(&u16s[..end]).trim().to_string();
                let lower = text.to_lowercase();
                if text.len() >= 3
                    && !matches!(
                        lower.as_str(),
                        "electron"
                            | "python"
                            | "application"
                            | "launcher"
                            | "godot engine"
                            | "unity"
                            | "unrealengine"
                            | "microsoft® windows® operating system"
                    )
                    && !lower.contains("crash")
                    && !lower.contains("installer")
                {
                    return Some(text);
                }
            }
        }
    }

    None
}

#[cfg(not(target_os = "windows"))]
fn read_pe_product_name(_exe_path: &Path) -> Option<String> {
    None
}

/// Expands common shortened franchise prefixes in folder names so display titles,
/// cover lookups, and Wikipedia synopses match official game names automatically.
pub fn expand_franchise_prefix(title: &str) -> String {
    let lower = title.to_lowercase();
    let prefixes: &[(&str, &str)] = &[
        ("zelda ", "The Legend of Zelda: "),
        ("gow ", "God of War: "),
        ("cod ", "Call of Duty: "),
        ("gta ", "Grand Theft Auto: "),
        ("mgs ", "Metal Gear Solid: "),
        ("dmc ", "Devil May Cry "),
        ("ff ", "Final Fantasy "),
    ];
    for (short, full) in prefixes {
        if let Some(rest) = lower.strip_prefix(short) {
            if !rest.trim().is_empty() {
                let original_rest = &title[short.len()..];
                return format!("{}{}", full, original_rest.trim());
            }
        }
    }
    title.to_string()
}

/// Infers the original console/platform of ANY newly added port folder by inspecting
/// folder name hints and ROM/dump file extensions or identifiers inside (up to depth 2).
fn detect_platform_from_files(folder: &Path, folder_name: &str) -> Option<String> {
    let lower_name = folder_name.to_lowercase();
    if lower_name.contains("switch 2") || lower_name.contains("switch2") || lower_name.contains("sw2") || lower_name.contains("ns2") {
        return Some("Switch 2".to_string());
    }
    if lower_name.contains("switch") || lower_name.contains("nsp") || lower_name.contains("xci") {
        return Some("Switch".to_string());
    }
    if lower_name.contains("ps4") || lower_name.contains("shadps4") {
        return Some("PS4".to_string());
    }
    if lower_name.contains("ps3") {
        return Some("PS3".to_string());
    }
    if lower_name.contains("ps2") {
        return Some("PS2".to_string());
    }
    if lower_name.contains("ps1") || lower_name.contains("psx") {
        return Some("PS1".to_string());
    }
    if lower_name.contains("wiiu") || lower_name.contains("wii u") || lower_name.contains("wwhd") {
        return Some("Wii U".to_string());
    }
    if lower_name.contains("wii") {
        return Some("Wii".to_string());
    }
    if lower_name.contains("gamecube") || lower_name.contains("gcn") {
        return Some("GameCube".to_string());
    }
    if lower_name.contains("3ds") {
        return Some("3DS".to_string());
    }
    if lower_name.contains("n64") {
        return Some("N64".to_string());
    }
    if lower_name.contains("x360") || lower_name.contains("xbox 360") {
        return Some("X360".to_string());
    }
    if lower_name.contains("xbox") {
        return Some("Xbox".to_string());
    }
    if lower_name.contains("dreamcast") {
        return Some("Dreamcast".to_string());
    }

    // Light inspection of immediate children + game/Juego/dump subfolders
    let mut inspect_dirs = vec![folder.to_path_buf()];
    for sub in ["game", "Juego", "dump", "rom", "roms"] {
        let p = folder.join(sub);
        if p.is_dir() {
            inspect_dirs.push(p);
        }
    }

    for dir in inspect_dirs {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten().take(40) {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if name.ends_with(".nsp") || name.ends_with(".xci") || name.ends_with(".nsz") || name.contains("(nsp)") {
                return Some("Switch".to_string());
            }
            if name.ends_with(".pkg") || name.contains("cusa") {
                return Some("PS4".to_string());
            }
            if name.contains("blus") || name.contains("bles") || name.contains("ps3_game") {
                return Some("PS3".to_string());
            }
            if name.ends_with(".wup") || name.ends_with(".wux") || name.ends_with(".wua") || name.ends_with(".rpx") {
                return Some("Wii U".to_string());
            }
            if name.ends_with(".3ds") || name.ends_with(".cia") {
                return Some("3DS".to_string());
            }
            if name.ends_with(".wbfs") {
                return Some("Wii".to_string());
            }
            if name.ends_with(".xiso") {
                return Some("Xbox".to_string());
            }
            if name.ends_with(".z64") || name.ends_with(".n64") || name.ends_with(".v64") {
                return Some("N64".to_string());
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_metadata_handles_common_port_names() {
        let (title, _, plat) = clean_game_metadata("Blodborne");
        assert_eq!(title, "Bloodborne");
        assert_eq!(plat.as_deref(), Some("PS4"));

        let (title2, _, plat2) = clean_game_metadata("MyCoolGame-v1.2.3-windows-x64");
        assert_eq!(title2, "My Cool Game");
        assert!(plat2.is_none());

        let (title3, query3, _) = clean_game_metadata("Zelda echoes of wisdom");
        assert_eq!(title3, "The Legend of Zelda: Echoes of Wisdom");
        assert_eq!(query3, "The Legend of Zelda: Echoes of Wisdom");

        let (title4, _, _) = clean_game_metadata("Hollow.Knight.[0100633007D48000].(USA).(Update 1.4.3)-win64");
        assert_eq!(title4, "Hollow Knight");

        let (title5, query5, _) = clean_game_metadata("MetalSlug3");
        assert_eq!(title5, "Metal Slug 3");
        assert_eq!(query5, "Metal Slug 3");

        let (title6, _, _) = clean_game_metadata("Metal Slug3");
        assert_eq!(title6, "Metal Slug 3");

        let (title7, _, _) = clean_game_metadata("SuperMario3DWorld");
        assert_eq!(title7, "Super Mario 3D World");

        let (title8, _, _) = clean_game_metadata("ResidentEvil4-win64");
        assert_eq!(title8, "Resident Evil 4");

        // Preserve console/acronym/tech codes intact
        assert_eq!(normalize_title_spacing("PS4 X360 N64 3DS 2D 3D 4K MGS3 GTA5 DX12"), "PS4 X360 N64 3DS 2D 3D 4K MGS3 GTA5 DX12");
        assert_eq!(normalize_title_spacing("HDCollection"), "HD Collection");
    }

    #[test]
    fn finds_deeply_nested_zip_in_zip_port() {
        let tmp = std::env::temp_dir().join(format!("recomphub_nested_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let deep = tmp
            .join("ExamplePort")
            .join("extracted")
            .join("ExamplePort-v1.0-win64")
            .join("port");
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("ExamplePort.exe"), b"fake").unwrap();

        let (games, summary) = scan_all_folders(&[tmp.to_string_lossy().to_string()], &[]);
        assert_eq!(summary.ready_count, 1);
        assert!(games[0]
            .executable_path
            .as_deref()
            .unwrap_or("")
            .ends_with("ExamplePort.exe"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn infers_title_from_exe_for_generic_folder() {
        let tmp = std::env::temp_dir().join(format!("recomphub_generic_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let generic = tmp.join("New folder");
        fs::create_dir_all(&generic).unwrap();
        fs::write(generic.join("ChronoTrigger.exe"), b"fake").unwrap();

        let (games, summary) = scan_all_folders(&[tmp.to_string_lossy().to_string()], &[]);
        assert_eq!(summary.ready_count, 1);
        assert_eq!(games[0].title, "Chrono Trigger");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detects_single_game_folder_with_executable() {
        let tmp = std::env::temp_dir().join(format!("recomphub_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("port")).unwrap();
        fs::write(tmp.join("my_game.exe"), b"fake").unwrap();

        assert!(looks_like_single_game_folder(&tmp));

        let (games, summary) = scan_all_folders(&[tmp.to_string_lossy().to_string()], &[]);
        assert_eq!(summary.total_found, 1);
        assert_eq!(summary.ready_count, 1);
        assert_eq!(games[0].status, GameStatus::Ready);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn finds_fallback_executable_inside_game_subdir() {
        let tmp = std::env::temp_dir().join(format!("recomphub_fallback_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let game_dir = tmp.join("SampleDefinitive");
        fs::create_dir_all(game_dir.join("game")).unwrap();
        fs::write(game_dir.join("game").join("SampleLauncher.exe"), b"fake").unwrap();
        fs::write(game_dir.join("game").join("Sample_Uninstall.exe"), b"fake").unwrap();

        let (games, summary) = scan_all_folders(&[tmp.to_string_lossy().to_string()], &[]);
        assert_eq!(summary.ready_count, 1);
        assert!(games[0]
            .executable_path
            .as_deref()
            .unwrap_or("")
            .ends_with("SampleLauncher.exe"));

        let _ = fs::remove_dir_all(&tmp);
    }
}
