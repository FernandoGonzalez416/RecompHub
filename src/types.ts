export type GameStatus = "ready" | "setup_only" | "incomplete";

export interface ExecutableCandidate {
  path: string;
  label: string;
  kind: "shortcut" | "launcher" | "game" | "script" | "setup" | string;
  score: number;
  args: string | null;
  workingDir: string | null;
}

export interface GameEntry {
  id: string;
  folderName: string;
  folderPath: string;
  rootFolder: string;
  title: string;
  searchQuery: string;
  platform: string | null;
  status: GameStatus;
  executablePath: string | null;
  workingDir: string | null;
  launchArgs: string;
  isCustomExecutable: boolean;
  candidates: ExecutableCandidate[];
  coverPath: string | null;
  coverSource: string | null;
  coverUrl?: string | null;
  discordCoverUrl?: string | null;
  isFavorite: boolean;
  isHidden: boolean;
  playCount: number;
  lastPlayed: string | null;
  tags: string[];
  notes: string;
  synopsis: string | null;
  synopsisLang: string | null;
  detectedVersion: string | null;
  folderSizeBytes: number | null;
}

export interface AppConfig {
  scanFolders: string[];
  steamgriddbApiKey: string;
  showIncomplete: boolean;
  showHidden: boolean;
  autoFetchCovers: boolean;
  autoScanOnStart: boolean;
  gamepadEnabled: boolean;
  gamepadCombo: "back_rb" | "guide_rb" | "back_start" | "lb_rb_back" | "guide_start" | string;
  discordRpcEnabled?: boolean;
  discordClientId?: string;
  sortBy: "title" | "recent" | "most_played" | "status" | string;
  cardSize: "compact" | "normal" | "large" | string;
}

export interface LibraryData {
  config: AppConfig;
  games: GameEntry[];
  lastScan: string | null;
}

export interface StorageInfo {
  isPortable: boolean;
  dataDir: string;
  coversDir: string;
}

export interface ScanSummary {
  totalFound: number;
  readyCount: number;
  setupCount: number;
  incompleteCount: number;
  newGames: number;
  elapsedMs: number;
}

export interface CoverCandidate {
  url: string;
  thumbUrl: string;
  source: string;
  title: string;
  isVertical: boolean;
}

export interface CoverBatchProgress {
  current: number;
  total: number;
  gameId: string;
  gameTitle: string;
  success: boolean;
  coverPath: string | null;
  source: string | null;
}

export interface UpdateGamePayload {
  id: string;
  title?: string;
  searchQuery?: string;
  platform?: string;
  executablePath?: string;
  workingDir?: string;
  launchArgs?: string;
  isCustomExecutable?: boolean;
  isFavorite?: boolean;
  isHidden?: boolean;
  tags?: string[];
  notes?: string;
  synopsis?: string;
  synopsisLang?: string;
}

export type NavSection =
  | "all"
  | "ready"
  | "favorites"
  | "recent"
  | "no_cover"
  | "incomplete"
  | "hidden";
