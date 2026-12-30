use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GameStatus {
    Ready,
    SetupOnly,
    Incomplete,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutableCandidate {
    pub path: String,
    pub label: String,
    pub kind: String, // "shortcut" | "launcher" | "game" | "script" | "setup"
    pub score: i32,
    pub args: Option<String>,
    pub working_dir: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameEntry {
    pub id: String,
    pub folder_name: String,
    pub folder_path: String,
    pub root_folder: String,
    pub title: String,
    #[serde(default)]
    pub is_custom_title: bool,
    pub search_query: String,
    pub platform: Option<String>,
    pub status: GameStatus,
    pub executable_path: Option<String>,
    pub working_dir: Option<String>,
    pub launch_args: String,
    pub is_custom_executable: bool,
    pub candidates: Vec<ExecutableCandidate>,
    pub cover_path: Option<String>,
    pub cover_source: Option<String>,
    #[serde(default)]
    pub cover_url: Option<String>,
    #[serde(default)]
    pub discord_cover_url: Option<String>,
    pub is_favorite: bool,
    pub is_hidden: bool,
    pub play_count: u32,
    pub last_played: Option<String>,
    pub tags: Vec<String>,
    pub notes: String,
    #[serde(default)]
    pub synopsis: Option<String>,
    #[serde(default)]
    pub synopsis_lang: Option<String>,
    pub detected_version: Option<String>,
    pub folder_size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    pub scan_folders: Vec<String>,
    pub steamgriddb_api_key: String,
    pub show_incomplete: bool,
    pub show_hidden: bool,
    pub auto_fetch_covers: bool,
    #[serde(default)]
    pub auto_scan_on_start: bool,
    #[serde(default = "default_true")]
    pub gamepad_enabled: bool,
    #[serde(default = "default_gamepad_combo")]
    pub gamepad_combo: String, // "back_rb" | "guide_rb" | "back_start" | "lb_rb_back" | "guide_start"
    #[serde(default = "default_true")]
    pub discord_rpc_enabled: bool,
    #[serde(default)]
    pub discord_client_id: String,
    pub sort_by: String, // "title" | "recent" | "most_played" | "status"
    pub card_size: String, // "compact" | "normal" | "large"
}

fn default_true() -> bool {
    true
}

fn default_gamepad_combo() -> String {
    "back_rb".to_string()
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            scan_folders: Vec::new(),
            steamgriddb_api_key: String::new(),
            show_incomplete: false,
            show_hidden: false,
            auto_fetch_covers: true,
            auto_scan_on_start: false,
            gamepad_enabled: true,
            gamepad_combo: default_gamepad_combo(),
            discord_rpc_enabled: true,
            discord_client_id: String::new(),
            sort_by: "title".to_string(),
            card_size: "normal".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageInfo {
    pub is_portable: bool,
    pub data_dir: String,
    pub covers_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LibraryData {
    pub config: AppConfig,
    pub games: Vec<GameEntry>,
    pub last_scan: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary {
    pub total_found: usize,
    pub ready_count: usize,
    pub setup_count: usize,
    pub incomplete_count: usize,
    pub new_games: usize,
    pub elapsed_ms: u128,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverCandidate {
    pub url: String,
    pub thumb_url: String,
    pub source: String, // "SteamGridDB" | "Steam" | "Wikipedia" | "Wikimedia"
    pub title: String,
    pub is_vertical: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverBatchProgress {
    pub current: usize,
    pub total: usize,
    pub game_id: String,
    pub game_title: String,
    pub success: bool,
    pub cover_path: Option<String>,
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateGamePayload {
    pub id: String,
    pub title: Option<String>,
    pub search_query: Option<String>,
    pub platform: Option<String>,
    pub executable_path: Option<String>,
    pub working_dir: Option<String>,
    pub launch_args: Option<String>,
    pub is_custom_executable: Option<bool>,
    pub is_favorite: Option<bool>,
    pub is_hidden: Option<bool>,
    pub tags: Option<Vec<String>>,
    pub notes: Option<String>,
    pub synopsis: Option<String>,
    pub synopsis_lang: Option<String>,
}
