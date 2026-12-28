use crate::models::{LibraryData, StorageInfo};
use std::fs;
use std::path::{Path, PathBuf};

/// Returns true if RecompHub is running in portable mode:
/// - `portable.txt` exists next to the executable, OR
/// - a `data` directory already exists next to the executable.
/// Falls back to `%APPDATA%\RecompHub\` if the executable folder is not writable.
pub fn is_portable_mode() -> bool {
    let Some(exe_dir) = exe_directory() else {
        return false;
    };
    let marker = exe_dir.join("portable.txt");
    let local_data = exe_dir.join("data");
    if marker.exists() || local_data.exists() {
        return ensure_writable_dir(&local_data);
    }
    false
}

fn exe_directory() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
}

fn ensure_writable_dir(dir: &Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".write_test");
    match fs::write(&probe, b"ok") {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

pub fn app_data_dir() -> PathBuf {
    if is_portable_mode() {
        if let Some(exe_dir) = exe_directory() {
            let dir = exe_dir.join("data");
            let _ = fs::create_dir_all(&dir);
            return dir;
        }
    }

    let base = dirs::data_dir()
        .or_else(|| dirs::config_dir())
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("RecompHub");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn covers_dir() -> PathBuf {
    let dir = app_data_dir().join("covers");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn storage_info() -> StorageInfo {
    StorageInfo {
        is_portable: is_portable_mode(),
        data_dir: app_data_dir().to_string_lossy().to_string(),
        covers_dir: covers_dir().to_string_lossy().to_string(),
    }
}

pub fn library_file_path() -> PathBuf {
    app_data_dir().join("library.json")
}

/// Resolves a cover path even if the portable folder was moved to another drive or PC.
pub fn resolve_cover_path(stored: &str) -> Option<String> {
    let p = Path::new(stored);
    if p.exists() {
        return Some(stored.to_string());
    }
    // Try resolving just the filename inside the current covers_dir()
    if let Some(file_name) = p.file_name() {
        let local = covers_dir().join(file_name);
        if local.exists() {
            return Some(local.to_string_lossy().to_string());
        }
    }
    None
}

pub fn load_library() -> LibraryData {
    let path = library_file_path();
    if !path.exists() {
        return LibraryData::default();
    }
    let mut data = match fs::read_to_string(&path) {
        Ok(content) => serde_json::from_str::<LibraryData>(&content).unwrap_or_default(),
        Err(_) => LibraryData::default(),
    };

    // Repair cover paths transparently if the portable folder moved
    for g in data.games.iter_mut() {
        if let Some(cp) = g.cover_path.clone() {
            g.cover_path = resolve_cover_path(&cp);
            if g.cover_path.is_none() {
                g.cover_source = None;
            }
        }
    }
    data
}

pub fn save_library(data: &LibraryData) -> Result<(), String> {
    let path = library_file_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Error creando carpeta de datos: {}", e))?;
    }
    let tmp_path = path.with_extension("json.tmp");
    let serialized =
        serde_json::to_string_pretty(data).map_err(|e| format!("Error serializando datos: {}", e))?;
    fs::write(&tmp_path, serialized).map_err(|e| format!("Error escribiendo datos: {}", e))?;
    fs::rename(&tmp_path, &path).map_err(|e| format!("Error guardando biblioteca: {}", e))?;
    Ok(())
}

pub fn remove_existing_covers_for_id(id: &str) {
    let dir = covers_dir();
    if let Ok(entries) = fs::read_dir(dir) {
        let prefix = format!("{}.", id);
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with(&prefix) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

pub fn sanitize_extension(url_or_path: &str, content_type: Option<&str>) -> &'static str {
    if let Some(ct) = content_type {
        let lower = ct.to_lowercase();
        if lower.contains("png") {
            return "png";
        }
        if lower.contains("webp") {
            return "webp";
        }
        if lower.contains("gif") {
            return "gif";
        }
        if lower.contains("jpeg") || lower.contains("jpg") {
            return "jpg";
        }
    }
    let lower = url_or_path.split('?').next().unwrap_or(url_or_path).to_lowercase();
    if lower.ends_with(".png") {
        "png"
    } else if lower.ends_with(".webp") {
        "webp"
    } else if lower.ends_with(".gif") {
        "gif"
    } else {
        "jpg"
    }
}

pub fn copy_local_cover(id: &str, source_path: &Path) -> Result<String, String> {
    if !source_path.exists() {
        return Err("El archivo de imagen seleccionado no existe.".to_string());
    }
    let ext = source_path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .filter(|e| matches!(e.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp"))
        .unwrap_or_else(|| "png".to_string());
    let final_ext = if ext == "jpeg" { "jpg".to_string() } else { ext };

    remove_existing_covers_for_id(id);
    let stamp = chrono::Utc::now().timestamp_millis();
    let dest = covers_dir().join(format!("{}.{}.{}", id, stamp, final_ext));
    fs::copy(source_path, &dest).map_err(|e| format!("Error copiando carátula: {}", e))?;
    Ok(dest.to_string_lossy().to_string())
}

pub fn clear_all_covers() -> Result<usize, String> {
    let dir = covers_dir();
    let mut removed = 0usize;
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() && fs::remove_file(&p).is_ok() {
                removed += 1;
            }
        }
    }
    Ok(removed)
}
