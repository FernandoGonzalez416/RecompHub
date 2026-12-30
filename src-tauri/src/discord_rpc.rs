use serde_json::{json, Value};
use std::sync::mpsc::{self, Sender};
use uuid::Uuid;

/// Default public Discord Application ID for RecompHub (name: "RecompHub", asset key: "recomphub").
pub const DEFAULT_DISCORD_CLIENT_ID: &str = "1587636236619882629";
const FALLBACK_ASSET_KEY: &str = "recomphub";
const REPO_URL: &str = "https://github.com/FernandoGonzalez416/RecompHub";

#[derive(Debug, Clone)]
pub struct PresenceActivity {
    pub game_id: String,
    pub title: String,
    pub platform: Option<String>,
    pub cover_url: Option<String>,
    pub start_timestamp: i64,
}

enum RpcCommand {
    Configure {
        enabled: bool,
        client_id: String,
    },
    SetActivity(PresenceActivity),
    UpdateCoverUrl {
        game_id: String,
        cover_url: String,
    },
    Clear,
    Shutdown,
}

#[derive(Clone)]
pub struct DiscordRpc {
    tx: Sender<RpcCommand>,
}

impl DiscordRpc {
    pub fn spawn(enabled: bool, client_id: String) -> Self {
        let (tx, rx) = mpsc::channel::<RpcCommand>();

        std::thread::spawn(move || {
            let mut is_enabled = enabled;
            let mut active_client_id = normalize_client_id(&client_id);
            let mut current_activity: Option<PresenceActivity> = None;
            let mut client = RpcPipe::default();

            while let Ok(cmd) = rx.recv() {
                match cmd {
                    RpcCommand::Configure { enabled, client_id } => {
                        let next_id = normalize_client_id(&client_id);
                        let id_changed = next_id != active_client_id;
                        let was_enabled = is_enabled;

                        is_enabled = enabled;
                        active_client_id = next_id;

                        if !is_enabled {
                            let _ = client.clear_activity();
                            client.close();
                        } else if id_changed {
                            let _ = client.clear_activity();
                            client.close();
                            if let Some(ref act) = current_activity {
                                let _ = client.set_activity(&active_client_id, act);
                            }
                        } else if !was_enabled {
                            if let Some(ref act) = current_activity {
                                let _ = client.set_activity(&active_client_id, act);
                            }
                        }
                    }
                    RpcCommand::SetActivity(act) => {
                        current_activity = Some(act.clone());
                        if is_enabled {
                            let _ = client.set_activity(&active_client_id, &act);
                        }
                    }
                    RpcCommand::UpdateCoverUrl { game_id, cover_url } => {
                        if let Some(ref mut act) = current_activity {
                            if act.game_id == game_id {
                                act.cover_url = Some(cover_url);
                                if is_enabled {
                                    let _ = client.set_activity(&active_client_id, act);
                                }
                            }
                        }
                    }
                    RpcCommand::Clear => {
                        current_activity = None;
                        if is_enabled {
                            let _ = client.clear_activity();
                        }
                    }
                    RpcCommand::Shutdown => {
                        let _ = client.clear_activity();
                        client.close();
                        break;
                    }
                }
            }
        });

        Self { tx }
    }

    pub fn configure(&self, enabled: bool, client_id: String) {
        let _ = self.tx.send(RpcCommand::Configure { enabled, client_id });
    }

    pub fn set_activity(&self, activity: PresenceActivity) {
        let _ = self.tx.send(RpcCommand::SetActivity(activity));
    }

    pub fn update_cover_url(&self, game_id: String, cover_url: String) {
        let _ = self
            .tx
            .send(RpcCommand::UpdateCoverUrl { game_id, cover_url });
    }

    pub fn clear(&self) {
        let _ = self.tx.send(RpcCommand::Clear);
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(RpcCommand::Shutdown);
    }
}

fn normalize_client_id(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 10 && trimmed.chars().all(|c| c.is_ascii_digit()) {
        trimmed.to_string()
    } else {
        DEFAULT_DISCORD_CLIENT_ID.to_string()
    }
}

fn clamp_discord_text(raw: &str, fallback: &str) -> String {
    let trimmed = raw.trim();
    let base = if trimmed.is_empty() { fallback } else { trimmed };
    let mut out = String::with_capacity(base.len().min(128));
    for ch in base.chars() {
        if out.len() + ch.len_utf8() > 125 {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    if out.chars().count() < 2 {
        format!("{} ", out)
    } else {
        out
    }
}

fn build_activity_payload(activity: &PresenceActivity) -> Value {
    let game_name = clamp_discord_text(&activity.title, "Playing a game");
    let details_raw = match activity.platform.as_deref() {
        Some(p) if !p.trim().is_empty() => p.trim(),
        _ => "PC Port",
    };
    let details = clamp_discord_text(details_raw, "PC Port");
    let state = "Playing via RecompHub";

    let remote_cover = activity
        .cover_url
        .as_deref()
        .map(str::trim)
        .filter(|u| u.starts_with("https://") || u.starts_with("http://"));

    let assets = if let Some(url) = remote_cover {
        json!({
            "large_image": url,
            "large_text": game_name,
            "small_image": FALLBACK_ASSET_KEY,
            "small_text": "RecompHub"
        })
    } else {
        json!({
            "large_image": FALLBACK_ASSET_KEY,
            "large_text": game_name
        })
    };

    json!({
        "type": 0,
        "name": game_name,
        "status_display_type": 0,
        "details": details,
        "state": state,
        "timestamps": {
            "start": activity.start_timestamp
        },
        "assets": assets,
        "buttons": [
            {
                "label": "Get RecompHub",
                "url": REPO_URL
            }
        ]
    })
}

#[cfg(target_os = "windows")]
mod pipe {
    use super::*;
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Write};

    #[derive(Default)]
    pub struct RpcPipe {
        file: Option<File>,
        connected_client_id: Option<String>,
    }

    impl RpcPipe {
        fn ensure_connected(&mut self, client_id: &str) -> Result<(), ()> {
            if self.file.is_some() && self.connected_client_id.as_deref() == Some(client_id) {
                return Ok(());
            }
            self.close();

            for i in 0..10 {
                let path = format!(r"\\.\pipe\discord-ipc-{}", i);
                let Ok(mut f) = OpenOptions::new().read(true).write(true).open(&path) else {
                    continue;
                };

                let handshake = json!({
                    "v": 1,
                    "client_id": client_id
                });
                if write_frame(&mut f, 0, &handshake).is_err() {
                    continue;
                }
                if read_frame(&mut f).is_err() {
                    continue;
                }

                self.file = Some(f);
                self.connected_client_id = Some(client_id.to_string());
                return Ok(());
            }

            Err(())
        }

        pub fn set_activity(&mut self, client_id: &str, activity: &PresenceActivity) -> Result<(), ()> {
            self.ensure_connected(client_id)?;
            let payload = json!({
                "cmd": "SET_ACTIVITY",
                "args": {
                    "pid": std::process::id(),
                    "activity": build_activity_payload(activity)
                },
                "nonce": Uuid::new_v4().to_string()
            });

            if self.send_and_drain(&payload).is_ok() {
                return Ok(());
            }

            // Pipe may have gone stale after Discord restarted; reconnect once.
            self.close();
            self.ensure_connected(client_id)?;
            self.send_and_drain(&payload)
        }

        pub fn clear_activity(&mut self) -> Result<(), ()> {
            if self.file.is_none() {
                return Ok(());
            }
            let payload = json!({
                "cmd": "SET_ACTIVITY",
                "args": {
                    "pid": std::process::id(),
                    "activity": Value::Null
                },
                "nonce": Uuid::new_v4().to_string()
            });
            if self.send_and_drain(&payload).is_err() {
                self.close();
            }
            Ok(())
        }

        fn send_and_drain(&mut self, payload: &Value) -> Result<(), ()> {
            let Some(ref mut f) = self.file else {
                return Err(());
            };
            write_frame(f, 1, payload)?;
            let _ = read_frame(f)?;
            Ok(())
        }

        pub fn close(&mut self) {
            self.file = None;
            self.connected_client_id = None;
        }
    }

    fn write_frame(file: &mut File, opcode: u32, payload: &Value) -> Result<(), ()> {
        let data = serde_json::to_vec(payload).map_err(|_| ())?;
        let mut header = [0u8; 8];
        header[0..4].copy_from_slice(&opcode.to_le_bytes());
        header[4..8].copy_from_slice(&(data.len() as u32).to_le_bytes());
        file.write_all(&header).map_err(|_| ())?;
        file.write_all(&data).map_err(|_| ())?;
        file.flush().map_err(|_| ())
    }

    fn read_frame(file: &mut File) -> Result<(u32, Vec<u8>), ()> {
        let mut header = [0u8; 8];
        file.read_exact(&mut header).map_err(|_| ())?;
        let opcode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        if len > 1024 * 1024 {
            return Err(());
        }
        let mut buf = vec![0u8; len];
        if len > 0 {
            file.read_exact(&mut buf).map_err(|_| ())?;
        }
        Ok((opcode, buf))
    }
}

#[cfg(not(target_os = "windows"))]
mod pipe {
    use super::*;

    #[derive(Default)]
    pub struct RpcPipe;

    impl RpcPipe {
        pub fn set_activity(&mut self, _client_id: &str, _activity: &PresenceActivity) -> Result<(), ()> {
            Ok(())
        }
        pub fn clear_activity(&mut self) -> Result<(), ()> {
            Ok(())
        }
        pub fn close(&mut self) {}
    }
}

use pipe::RpcPipe;
