import {
  Clock,
  EyeOff,
  FolderSearch,
  Gamepad2,
  ImageOff,
  LayoutGrid,
  RefreshCw,
  Settings,
  Sparkles,
  Star,
  AlertCircle,
} from "lucide-react";
import type { NavSection } from "../types";

interface SidebarProps {
  activeSection: NavSection;
  onSelectSection: (section: NavSection) => void;
  counts: Record<NavSection, number>;
  isScanning: boolean;
  isFetchingCovers: boolean;
  onScan: () => void;
  onFetchMissingCovers: () => void;
  onOpenSettings: () => void;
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
  isScanning,
  isFetchingCovers,
  onScan,
  onFetchMissingCovers,
  onOpenSettings,
}: SidebarProps) {
  return (
    <aside className="sidebar" aria-label="Main navigation">
      <div className="brand">
        <div className="brand-mark" aria-hidden="true">
          <Gamepad2 size={20} strokeWidth={2.2} />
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
