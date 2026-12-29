import { convertFileSrc } from "@tauri-apps/api/core";
import {
  AlertCircle,
  Clock,
  EyeOff,
  FolderSearch,
  Gamepad2,
  ImageOff,
  LayoutGrid,
  RefreshCw,
  Settings,
  Sparkles,
  Square,
  Star,
} from "lucide-react";
import launcherIcon from "../assets/launcher-icon.png";
import type { GameEntry, NavSection } from "../types";

interface SidebarProps {
  activeSection: NavSection;
  onSelectSection: (section: NavSection) => void;
  counts: Record<NavSection, number>;
  runningGames: GameEntry[];
  isScanning: boolean;
  isFetchingCovers: boolean;
  onScan: () => void;
  onFetchMissingCovers: () => void;
  onOpenSettings: () => void;
  onOpenGame: (game: GameEntry) => void;
  onStopGame: (game: GameEntry) => void;
}

const ITEMS: { id: NavSection; label: string; icon: typeof LayoutGrid }[] = [
  { id: "all", label: "Library", icon: LayoutGrid },
  { id: "ready", label: "Ready", icon: Gamepad2 },
  { id: "favorites", label: "Favorites", icon: Star },
  { id: "recent", label: "Recent", icon: Clock },
  { id: "no_cover", label: "No cover", icon: ImageOff },
  { id: "incomplete", label: "Incomplete", icon: AlertCircle },
  { id: "hidden", label: "Hidden", icon: EyeOff },
];

export function Sidebar({
  activeSection,
  onSelectSection,
  counts,
  runningGames,
  isScanning,
  isFetchingCovers,
  onScan,
  onFetchMissingCovers,
  onOpenSettings,
  onOpenGame,
  onStopGame,
}: SidebarProps) {
  return (
    <aside className="sidebar" aria-label="Main navigation">
      <div className="brand">
        <div className="brand-mark" aria-hidden="true">
          <img src={launcherIcon} alt="" className="brand-icon-img" draggable={false} />
        </div>
        <div className="brand-text">
          <div className="brand-title">RecompHub</div>
          <div className="brand-sub">Your ports in one place</div>
        </div>
      </div>

      <nav className="nav-group" aria-label="Library filters">
        <div className="nav-label">Collections</div>
        {ITEMS.map((item) => {
          const Icon = item.icon;
          const active = activeSection === item.id;
          return (
            <button
              key={item.id}
              type="button"
              className={`nav-item ${active ? "active" : ""}`}
              onClick={() => onSelectSection(item.id)}
              aria-current={active ? "page" : undefined}
            >
              <span className="nav-item-left">
                <Icon size={17} strokeWidth={active ? 2.2 : 1.9} />
                <span className="nav-text">{item.label}</span>
              </span>
              <span className="nav-badge">{counts[item.id]}</span>
            </button>
          );
        })}
      </nav>

      {runningGames.length > 0 && (
        <section className="now-playing-group" aria-label="Currently running games">
          <div className="nav-label now-playing-label">
            <span className="dot dot-running" aria-hidden="true" />
            <span>Now playing</span>
          </div>
          <div className="now-playing-list">
            {runningGames.map((game) => {
              const coverUrl = game.coverPath ? convertFileSrc(game.coverPath) : null;
              return (
                <div key={game.id} className="now-playing-card">
                  <button
                    type="button"
                    className="now-playing-main"
                    onClick={() => onOpenGame(game)}
                    title={`Open ${game.title}`}
                  >
                    <div className="now-playing-thumb">
                      {coverUrl ? (
                        <img src={coverUrl} alt="" aria-hidden="true" />
                      ) : (
                        <Gamepad2 size={16} aria-hidden="true" />
                      )}
                    </div>
                    <div className="now-playing-info">
                      <div className="now-playing-title">{game.title}</div>
                      <div className="now-playing-sub">
                        {game.platform ?? "Running"}
                      </div>
                    </div>
                  </button>
                  <button
                    type="button"
                    className="now-playing-stop"
                    onClick={() => onStopGame(game)}
                    title={`Stop ${game.title}`}
                    aria-label={`Stop ${game.title}`}
                  >
                    <Square size={12} fill="currentColor" />
                    <span className="nav-text">Stop</span>
                  </button>
                </div>
              );
            })}
          </div>
        </section>
      )}

      <div className="sidebar-footer">
        <button
          type="button"
          className="btn btn-primary"
          onClick={onFetchMissingCovers}
          disabled={isFetchingCovers || counts.no_cover === 0}
          title="Automatically download missing cover art"
        >
          <Sparkles size={15} className={isFetchingCovers ? "spin" : ""} />
          <span className="nav-text">
            {isFetchingCovers ? "Fetching..." : "Fetch covers"}
          </span>
        </button>

        <button
          type="button"
          className="btn"
          onClick={onScan}
          disabled={isScanning}
          title="Rescan configured folders"
        >
          {isScanning ? (
            <RefreshCw size={15} className="spin" />
          ) : (
            <FolderSearch size={15} />
          )}
          <span className="nav-text">{isScanning ? "Scanning..." : "Rescan"}</span>
        </button>

        <button
          type="button"
          className="btn"
          onClick={onOpenSettings}
          title="Settings and folders"
        >
          <Settings size={15} />
          <span className="nav-text">Settings</span>
        </button>
      </div>
    </aside>
  );
}
