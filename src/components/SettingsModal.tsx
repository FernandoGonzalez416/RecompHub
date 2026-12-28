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
      aria-label="Ajustes de RecompHub"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="modal-panel narrow">
        <button
          type="button"
          className="modal-close"
          onClick={onClose}
          aria-label="Cerrar"
        >
          <X size={18} />
        </button>

        <div className="modal-body">
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12, paddingRight: 36 }}>
            <h2 style={{ margin: 0, fontFamily: "var(--font-display)", fontSize: "1.45rem" }}>
              Ajustes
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
                {storageInfo.isPortable ? "Modo portable" : "Modo instalado"}
                <FolderOpen size={11} />
              </button>
            )}
          </div>

          <div className="field">
            <label>Carpetas de ports o juegos sueltos (puedes añadir todas las que quieras)</label>
            <div style={{ fontSize: "0.74rem", color: "var(--text-muted)", marginBottom: 4 }}>
              Acepta tanto carpetas con muchos juegos como carpetas de un solo port.
            </div>
            <div className="folder-list">
              {folders.map((folder) => (
                <div key={folder} className="folder-item">
                  <span style={{ wordBreak: "break-all" }}>{folder}</span>
                  <button
                    type="button"
                    className="btn btn-danger btn-icon"
                    aria-label={`Quitar ${folder}`}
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
                placeholder="Ej. ruta de tus juegos y pulsa Enter"
              />
              <button type="button" className="btn" onClick={handleAddTypedFolder} disabled={!newFolder.trim()}>
                Añadir
              </button>
              <button type="button" className="btn" onClick={handleBrowseFolder}>
                <FolderPlus size={15} />
                Examinar
              </button>
            </div>
          </div>

          <div className="field">
            <label htmlFor="sgdb-key">
              <KeyRound size={12} style={{ verticalAlign: "-1px", marginRight: 5 }} />
              API Key de SteamGridDB (opcional — mejor calidad vertical 600×900)
            </label>
            <input
              id="sgdb-key"
              type="password"
              className="input"
              value={sgdbKey}
              onChange={(e) => setSgdbKey(e.target.value)}
              placeholder="Déjalo vacío para usar IMDb + Steam + Wikipedia automáticamente"
            />
          </div>

          <div className="toggle-row">
            <div>
              <div style={{ fontSize: "0.87rem", fontWeight: 500 }}>
                Escanear carpetas automáticamente al abrir
              </div>
              <div style={{ fontSize: "0.75rem", color: "var(--text-muted)" }}>
                Desactivado por defecto para abrir al instante desde caché. Usa «Reescanear» cuando agregues un port nuevo.
              </div>
            </div>
            <input
              type="checkbox"
              checked={autoScan}
              onChange={(e) => setAutoScan(e.target.checked)}
              aria-label="Escanear automáticamente al abrir"
            />
          </div>

          <div className="toggle-row">
            <div>
              <div style={{ fontSize: "0.87rem", fontWeight: 500 }}>
                Descargar carátulas automáticamente al escanear
              </div>
              <div style={{ fontSize: "0.75rem", color: "var(--text-muted)" }}>
                Se guardan en tu PC para cargar al instante y funcionar sin internet.
              </div>
            </div>
            <input
              type="checkbox"
              checked={autoFetch}
              onChange={(e) => setAutoFetch(e.target.checked)}
              aria-label="Descargar carátulas automáticamente"
            />
          </div>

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
              Limpiar caché de carátulas
            </button>

            <div className="inline-row">
              <button type="button" className="btn" onClick={onClose}>
                Cancelar
              </button>
              <button
                type="button"
                className="btn btn-primary"
                onClick={handleSave}
                disabled={isSaving}
              >
                Guardar ajustes
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
