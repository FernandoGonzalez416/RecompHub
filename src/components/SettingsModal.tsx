import { invoke } from "@tauri-apps/api/core";
import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import { FolderOpen, FolderPlus, KeyRound, Package, Trash2, X } from "lucide-react";
import { useEffect, useState } from "react";
import type { AppConfig, StorageInfo } from "../types";

interface SettingsModalProps {
  config: AppConfig;
  onClose: () => void;
  onSave: (config: AppConfig) => Promise<void>;
  onClearCoverCache: () => Promise<void>;
}

export function SettingsModal({
  config,
  onClose,
  onSave,
  onClearCoverCache,
}: SettingsModalProps) {
  const [folders, setFolders] = useState<string[]>(config.scanFolders);
  const [sgdbKey, setSgdbKey] = useState(config.steamgriddbApiKey);
  const [autoFetch, setAutoFetch] = useState(config.autoFetchCovers);
  const [autoScan, setAutoScan] = useState(config.autoScanOnStart ?? false);
  const [gamepadEnabled, setGamepadEnabled] = useState(config.gamepadEnabled ?? true);
  const [gamepadCombo, setGamepadCombo] = useState(config.gamepadCombo || "back_rb");
  const [discordRpcEnabled, setDiscordRpcEnabled] = useState(config.discordRpcEnabled ?? true);
  const [discordClientId, setDiscordClientId] = useState(config.discordClientId ?? "");
  const [newFolder, setNewFolder] = useState("");
  const [storageInfo, setStorageInfo] = useState<StorageInfo | null>(null);
  const [isSaving, setIsSaving] = useState(false);

  useEffect(() => {
    invoke<StorageInfo>("get_storage_info")
      .then(setStorageInfo)
      .catch(() => {});
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const handleBrowseFolder = async () => {
    const selected = await openFileDialog({ directory: true, multiple: false });
    if (typeof selected === "string" && selected) {
      if (!folders.some((f) => f.toLowerCase() === selected.toLowerCase())) {
        setFolders([...folders, selected]);
      }
    }
  };

  const handleAddTypedFolder = () => {
    const trimmed = newFolder.trim();
    if (!trimmed) return;
    if (!folders.some((f) => f.toLowerCase() === trimmed.toLowerCase())) {
      setFolders([...folders, trimmed]);
    }
    setNewFolder("");
  };

  const handleSave = async () => {
    setIsSaving(true);
    try {
      await onSave({
        ...config,
        scanFolders: folders,
        steamgriddbApiKey: sgdbKey.trim(),
        autoFetchCovers: autoFetch,
        autoScanOnStart: autoScan,
        gamepadEnabled,
        gamepadCombo,
        discordRpcEnabled,
        discordClientId: discordClientId.trim(),
      });
      onClose();
    } finally {
      setIsSaving(false);
    }
  };

  return (
    <div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label="RecompHub Settings"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="modal-panel narrow">
        <button
          type="button"
          className="modal-close"
          onClick={onClose}
          aria-label="Close"
        >
          <X size={18} />
        </button>

        <div className="modal-body">
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12, paddingRight: 36 }}>
            <h2 style={{ margin: 0, fontFamily: "var(--font-display)", fontSize: "1.45rem" }}>
              Settings
            </h2>
            {storageInfo && (
              <button
                type="button"
                className="badge-pill ready"
                style={{ cursor: "pointer" }}
                onClick={() => invoke("open_path", { path: storageInfo.dataDir })}
                title={storageInfo.dataDir}
              >
                <Package size={12} />
                {storageInfo.isPortable ? "Portable mode" : "Installed mode"}
                <FolderOpen size={11} />
              </button>
            )}
          </div>

          <div className="field">
            <label>Ports or standalone game folders (add as many as you like)</label>
            <div style={{ fontSize: "0.74rem", color: "var(--text-muted)", marginBottom: 4 }}>
              Supports both multi-game collection folders and single-port folders.
            </div>
            <div className="folder-list">
              {folders.map((folder) => (
                <div key={folder} className="folder-item">
                  <span style={{ wordBreak: "break-all" }}>{folder}</span>
                  <button
                    type="button"
                    className="btn btn-danger btn-icon"
                    aria-label={`Remove ${folder}`}
                    onClick={() => setFolders(folders.filter((f) => f !== folder))}
                  >
                    <Trash2 size={14} />
                  </button>
                </div>
              ))}
            </div>
            <div className="inline-row" style={{ marginTop: 6 }}>
              <input
                className="input"
                value={newFolder}
                onChange={(e) => setNewFolder(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") handleAddTypedFolder();
                }}
                placeholder="e.g. path to your games and press Enter"
              />
              <button type="button" className="btn" onClick={handleAddTypedFolder} disabled={!newFolder.trim()}>
                Add
              </button>
              <button type="button" className="btn" onClick={handleBrowseFolder}>
                <FolderPlus size={15} />
                Browse
              </button>
            </div>
          </div>

          <div className="field">
            <label htmlFor="sgdb-key">
              <KeyRound size={12} style={{ verticalAlign: "-1px", marginRight: 5 }} />
              SteamGridDB API Key (optional — higher quality 600×900 vertical grids)
            </label>
            <input
              id="sgdb-key"
              type="password"
              className="input"
              value={sgdbKey}
              onChange={(e) => setSgdbKey(e.target.value)}
              placeholder="Leave blank to use IMDb + Steam + Wikipedia automatically"
            />
          </div>

          <div className="toggle-row">
            <div>
              <div style={{ fontSize: "0.87rem", fontWeight: 500 }}>
                Scan folders automatically on startup
              </div>
              <div style={{ fontSize: "0.75rem", color: "var(--text-muted)" }}>
                Off by default for instant startup from cache. Click "Rescan" after adding a new port.
              </div>
            </div>
            <input
              type="checkbox"
              checked={autoScan}
              onChange={(e) => setAutoScan(e.target.checked)}
              aria-label="Scan folders automatically on startup"
            />
          </div>

          <div className="toggle-row">
            <div>
              <div style={{ fontSize: "0.87rem", fontWeight: 500 }}>
                Automatically fetch cover art when scanning
              </div>
              <div style={{ fontSize: "0.75rem", color: "var(--text-muted)" }}>
                Saved locally on your PC for instant loading and offline use.
              </div>
            </div>
            <input
              type="checkbox"
              checked={autoFetch}
              onChange={(e) => setAutoFetch(e.target.checked)}
              aria-label="Automatically fetch cover art when scanning"
            />
          </div>

          <div className="toggle-row">
            <div>
              <div style={{ fontSize: "0.87rem", fontWeight: 500 }}>
                Controller navigation &amp; global return shortcut
              </div>
              <div style={{ fontSize: "0.75rem", color: "var(--text-muted)" }}>
                Navigate with D-Pad/Left Stick and bring RecompHub to the front from inside a game.
              </div>
            </div>
            <input
              type="checkbox"
              checked={gamepadEnabled}
              onChange={(e) => setGamepadEnabled(e.target.checked)}
              aria-label="Enable controller navigation and shortcut"
            />
          </div>

          {gamepadEnabled && (
            <div className="field">
              <label htmlFor="gamepad-combo">Shortcut to return to RecompHub (XInput)</label>
              <select
                id="gamepad-combo"
                className="select"
                value={gamepadCombo}
                onChange={(e) => setGamepadCombo(e.target.value)}
              >
                <option value="back_rb">Select / Back / Minus + RB (R1)</option>
                <option value="guide_rb">Home / Guide + RB (R1)</option>
                <option value="back_start">Back / View + Start / Menu</option>
                <option value="lb_rb_back">LB + RB + Back / View</option>
                <option value="guide_start">Home / Guide + Start / Menu</option>
              </select>
              <div style={{ fontSize: "0.73rem", color: "var(--text-muted)", lineHeight: 1.45 }}>
                Select / Back / Minus + RB (R1) works reliably without conflicting with Xbox Game Bar or Steam.
              </div>
            </div>
          )}

          <div className="toggle-row">
            <div>
              <div style={{ fontSize: "0.87rem", fontWeight: 500 }}>
                Discord Rich Presence
              </div>
              <div style={{ fontSize: "0.75rem", color: "var(--text-muted)" }}>
                Show the active game, platform, elapsed time, and game cover art on your Discord profile.
              </div>
            </div>
            <input
              type="checkbox"
              checked={discordRpcEnabled}
              onChange={(e) => setDiscordRpcEnabled(e.target.checked)}
              aria-label="Enable Discord Rich Presence"
            />
          </div>

          {discordRpcEnabled && (
            <div className="field">
              <label htmlFor="discord-client-id">Discord Application ID (optional)</label>
              <input
                id="discord-client-id"
                className="input"
                value={discordClientId}
                onChange={(e) => setDiscordClientId(e.target.value)}
                placeholder="Leave blank to use the built-in RecompHub app"
              />
            </div>
          )}

          <div
            className="inline-row"
            style={{ justifyContent: "space-between", paddingTop: 6 }}
          >
            <button
              type="button"
              className="btn btn-danger"
              onClick={onClearCoverCache}
            >
              <Trash2 size={14} />
              Clear cover cache
            </button>

            <div className="inline-row">
              <button type="button" className="btn" onClick={onClose}>
                Cancel
              </button>
              <button
                type="button"
                className="btn btn-primary"
                onClick={handleSave}
                disabled={isSaving}
              >
                Save settings
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
