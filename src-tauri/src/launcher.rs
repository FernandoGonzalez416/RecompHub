use std::path::Path;
use std::process::{Child, Command};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Launches an executable, shortcut (.lnk/.url), or script detached from RecompHub,
/// returning the spawned `Child` so we can track its PID and exit.
pub fn launch_game_process(
    executable_path: &str,
    working_dir: Option<&str>,
    launch_args: &str,
) -> Result<Child, String> {
    let path = Path::new(executable_path);
    let lower = executable_path.to_lowercase();

    // Handle URLs or .lnk/.url shortcuts via Windows shell start
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("steam://")
        || lower.ends_with(".lnk")
        || lower.ends_with(".url")
    {
        #[cfg(target_os = "windows")]
        {
            let mut cmd = Command::new("cmd");
            cmd.args(["/C", "start", "", executable_path]);
            if let Some(wd) = working_dir {
                if Path::new(wd).exists() {
                    cmd.current_dir(wd);
                }
            }
            cmd.creation_flags(CREATE_NO_WINDOW);
            return cmd
                .spawn()
                .map_err(|e| format!("No se pudo abrir el acceso directo: {}", e));
        }
    }

    if !path.exists() {
        return Err(format!("El ejecutable no existe: {}", executable_path));
    }

    let resolved_workdir = working_dir
        .filter(|w| !w.trim().is_empty() && Path::new(w).exists())
        .map(Path::new)
        .or_else(|| path.parent());

    if lower.ends_with(".bat") || lower.ends_with(".cmd") {
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", executable_path]);
        if !launch_args.trim().is_empty() {
            for arg in split_args(launch_args) {
                cmd.arg(arg);
            }
        }
        if let Some(wd) = resolved_workdir {
            cmd.current_dir(wd);
        }
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);
        return cmd
            .spawn()
            .map_err(|e| format!("Error ejecutando script: {}", e));
    }

    let mut cmd = Command::new(executable_path);
    if !launch_args.trim().is_empty() {
        for arg in split_args(launch_args) {
            cmd.arg(arg);
        }
    }
    if let Some(wd) = resolved_workdir {
        cmd.current_dir(wd);
    }

    cmd.spawn()
        .map_err(|e| format!("No se pudo iniciar el juego: {}", e))
}

/// Kills a process tree by PID (`taskkill /PID <pid> /T /F`) and also terminates
/// any remaining detached processes whose executable lives inside `folder_path`
/// (handles launchers that spawn a separate game binary outside their process tree).
pub fn stop_game_processes(pid: Option<u32>, folder_path: &str) -> Result<usize, String> {
    let mut killed = 0usize;
    let self_pid = std::process::id();

    if let Some(p) = pid {
        if p != self_pid && kill_pid_tree(p) {
            killed += 1;
        }
    }

    // Catch any detached child processes still running from the same port folder
    let extra_pids = find_pids_in_folder(folder_path);
    for p in extra_pids {
        if p != self_pid && Some(p) != pid && kill_pid_tree(p) {
            killed += 1;
        }
    }

    Ok(killed)
}

#[cfg(target_os = "windows")]
fn kill_pid_tree(pid: u32) -> bool {
    Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(not(target_os = "windows"))]
fn kill_pid_tree(_pid: u32) -> bool {
    false
}

/// Returns PIDs of running Windows processes whose executable path resides inside `folder_path`.
#[cfg(target_os = "windows")]
pub fn find_pids_in_folder(folder_path: &str) -> Vec<u32> {
    let trimmed = folder_path.trim().trim_end_matches(['\\', '/']);
    if trimmed.is_empty() {
        return Vec::new();
    }
    let prefix = format!("{}\\", trimmed).replace('\'', "''");
    let script = format!(
        "Get-CimInstance Win32_Process | Where-Object {{ $_.ExecutablePath -and $_.ExecutablePath.StartsWith('{}', [StringComparison]::OrdinalIgnoreCase) }} | ForEach-Object {{ $_.ProcessId }}",
        prefix
    );

    let output = match Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        Ok(o) => o,
        Err(_) => return Vec::new(),
    };

    let self_pid = std::process::id();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.trim().parse::<u32>().ok())
        .filter(|&p| p != self_pid)
        .collect()
}

#[cfg(not(target_os = "windows"))]
pub fn find_pids_in_folder(_folder_path: &str) -> Vec<u32> {
    Vec::new()
}

pub fn open_folder_in_explorer(path: &str) -> Result<(), String> {
    let p = Path::new(path);
    let target = if p.is_file() {
        p.parent().unwrap_or(p)
    } else {
        p
    };
    if !target.exists() {
        return Err(format!("La carpeta no existe: {}", target.display()));
    }

    #[cfg(target_os = "windows")]
    {
        Command::new("explorer")
            .arg(target)
            .spawn()
            .map_err(|e| format!("No se pudo abrir el Explorador: {}", e))?;
    }

    Ok(())
}

/// Simple quote-aware argument splitter.
fn split_args(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;

    for ch in input.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ' ' | '\t' if !in_quotes => {
                if !cur.is_empty() {
                    args.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        args.push(cur);
    }
    args
}
