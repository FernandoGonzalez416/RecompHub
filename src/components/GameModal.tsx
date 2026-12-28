import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import {
  Check,
  Download,
  Eye,
  EyeOff,
  FolderOpen,
  HardDrive,
  Image as ImageIcon,
  Link2,
  Play,
  RefreshCw,
  Search,
  Square,
  Star,
  Trash2,
  Upload,
  X,
} from "lucide-react";
import { useEffect, useState } from "react";
import type { CoverCandidate, GameEntry, UpdateGamePayload } from "../types";

interface GameModalProps {
  game: GameEntry;
  isRunning: boolean;
  onClose: () => void;
  onPlay: (game: GameEntry) => void;
  onStop: (game: GameEntry) => void;
  onGameUpdated: (updated: GameEntry) => void;
  onNotify: (msg: string, type?: "info" | "success" | "error") => void;
}

type ModalTab = "launch" | "cover" | "info";

function formatBytes(bytes: number | null) {
  if (!bytes) return null;
  const gb = bytes / (1024 * 1024 * 1024);
  if (gb >= 1) return `${gb.toFixed(2)} GB`;
  const mb = bytes / (1024 * 1024);
  return `${mb.toFixed(0)} MB`;
}

function kindLabel(kind: string) {
  switch (kind) {
    case "shortcut":
      return "Acceso directo";
    case "launcher":
      return "Launcher";
    case "script":
      return "Script";
    case "setup":
      return "Setup";
    default:
      return "Ejecutable";
  }
}

export function GameModal({
  game,
  isRunning,
  onClose,
  onPlay,
  onStop,
  onGameUpdated,
  onNotify,
}: GameModalProps) {
  const [tab, setTab] = useState<ModalTab>("launch");
  const [title, setTitle] = useState(game.title);
  const [searchQuery, setSearchQuery] = useState(game.searchQuery || game.title);
  const [platform, setPlatform] = useState(game.platform ?? "");
  const [launchArgs, setLaunchArgs] = useState(game.launchArgs);
  const [notes, setNotes] = useState(game.notes);
  const [synopsis, setSynopsis] = useState(game.synopsis ?? "");
  const [tagsText, setTagsText] = useState(game.tags.join(", "));
  const [customUrl, setCustomUrl] = useState("");
  const [coverResults, setCoverResults] = useState<CoverCandidate[]>([]);
  const [isSearchingCovers, setIsSearchingCovers] = useState(false);
  const [isDownloadingCover, setIsDownloadingCover] = useState(false);
  const [isFetchingSynopsis, setIsFetchingSynopsis] = useState(false);
  const [synopsisExpanded, setSynopsisExpanded] = useState(false);
  const [isCalcSize, setIsCalcSize] = useState(false);
  const [isSaving, setIsSaving] = useState(false);

  useEffect(() => {
    setTitle(game.title);
    setSearchQuery(game.searchQuery || game.title);
    setPlatform(game.platform ?? "");
    setLaunchArgs(game.launchArgs);
    setNotes(game.notes);
    setSynopsis(game.synopsis ?? "");
    setTagsText(game.tags.join(", "));
    setSynopsisExpanded(false);
  }, [game]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const coverUrl = game.coverPath ? convertFileSrc(game.coverPath) : null;

  const saveFields = async (extra: Partial<UpdateGamePayload> = {}) => {
    setIsSaving(true);
    try {
      const tags = tagsText
        .split(",")
        .map((t) => t.trim())
        .filter(Boolean);
      const updated = await invoke<GameEntry>("update_game", {
        payload: {
          id: game.id,
          title,
          searchQuery,
          platform,
          launchArgs,
          notes,
          synopsis,
          tags,
          ...extra,
        },
      });
      onGameUpdated(updated);
      onNotify("Cambios guardados.", "success");
    } catch (err) {
      onNotify(String(err), "error");
    } finally {
      setIsSaving(false);
    }
  };

  const handleSelectCandidate = async (path: string, args: string | null, workingDir: string | null) => {
    try {
      const updated = await invoke<GameEntry>("update_game", {
        payload: {
          id: game.id,
          executablePath: path,
          workingDir: workingDir ?? undefined,
          launchArgs: args ?? launchArgs,
          isCustomExecutable: true,
        },
      });
      onGameUpdated(updated);
      onNotify("Ejecutable actualizado.", "success");
    } catch (err) {
      onNotify(String(err), "error");
    }
  };

  const handleBrowseExe = async () => {
    const selected = await openFileDialog({
      multiple: false,
      defaultPath: game.folderPath,
      filters: [
        { name: "Ejecutables y accesos", extensions: ["exe", "lnk", "bat", "cmd", "url"] },
      ],
    });
    if (typeof selected === "string" && selected) {
      await handleSelectCandidate(selected, null, null);
    }
  };

  const handleOpenFolder = async () => {
    try {
      await invoke("open_game_folder", { id: game.id });
    } catch (err) {
      onNotify(String(err), "error");
    }
  };

  const handleCalcSize = async () => {
    setIsCalcSize(true);
    try {
      const size = await invoke<number>("get_folder_size", { id: game.id });
      onGameUpdated({ ...game, folderSizeBytes: size });
    } catch (err) {
      onNotify(String(err), "error");
    } finally {
      setIsCalcSize(false);
    }
  };

  const handleAutoFetchCover = async () => {
    setIsDownloadingCover(true);
    try {
      // Save updated searchQuery / platform first if user edited them
      const queryChanged = searchQuery.trim() && searchQuery.trim() !== game.searchQuery;
      const platformChanged = platform.trim() !== (game.platform ?? "");
      if (queryChanged || platformChanged) {
        await invoke<GameEntry>("update_game", {
          payload: {
            id: game.id,
            searchQuery: queryChanged ? searchQuery : undefined,
            platform: platformChanged ? platform : undefined,
          },
        });
      }
      const updated = await invoke<GameEntry>("fetch_single_cover", { id: game.id });
      onGameUpdated(updated);
      onNotify("Carátula descargada.", "success");
    } catch (err) {
      onNotify(String(err), "error");
    } finally {
      setIsDownloadingCover(false);
    }
  };

  const handleSearchCovers = async () => {
    setIsSearchingCovers(true);
    try {
      const res = await invoke<CoverCandidate[]>("search_game_covers", {
        query: searchQuery || title,
        platform: platform.trim() || game.platform,
        folderName: game.folderName,
      });
      setCoverResults(res);
      if (res.length === 0) {
        onNotify("Sin resultados. Prueba con otro nombre de búsqueda.", "info");
      }
    } catch (err) {
      onNotify(String(err), "error");
    } finally {
      setIsSearchingCovers(false);
    }
  };

  const handlePickCoverUrl = async (url: string, source: string) => {
    setIsDownloadingCover(true);
    try {
      const updated = await invoke<GameEntry>("set_cover_from_url", {
        id: game.id,
        url,
        source,
      });
      onGameUpdated(updated);
      onNotify("Carátula aplicada.", "success");
    } catch (err) {
      onNotify(String(err), "error");
    } finally {
      setIsDownloadingCover(false);
    }
  };

  const handlePickLocalCover = async () => {
    const selected = await openFileDialog({
      multiple: false,
      filters: [{ name: "Imágenes", extensions: ["png", "jpg", "jpeg", "webp", "gif"] }],
    });
    if (typeof selected === "string" && selected) {
      try {
        const updated = await invoke<GameEntry>("set_cover_from_local_file", {
          id: game.id,
          filePath: selected,
        });
        onGameUpdated(updated);
        onNotify("Carátula local guardada.", "success");
      } catch (err) {
        onNotify(String(err), "error");
      }
    }
  };

  const handleFetchSynopsis = async () => {
    setIsFetchingSynopsis(true);
    try {
      if (searchQuery.trim() && searchQuery.trim() !== game.searchQuery) {
        await invoke<GameEntry>("update_game", {
          payload: { id: game.id, searchQuery },
        });
      }
      const updated = await invoke<GameEntry>("fetch_single_synopsis", { id: game.id });
      onGameUpdated(updated);
      onNotify(`Sinopsis actualizada (${updated.synopsisLang ?? "ES"}).`, "success");
    } catch (err) {
      onNotify(String(err), "error");
    } finally {
      setIsFetchingSynopsis(false);
    }
  };

  const handleRemoveCover = async () => {
    try {
      const updated = await invoke<GameEntry>("remove_cover", { id: game.id });
      onGameUpdated(updated);
      onNotify("Carátula eliminada.", "info");
    } catch (err) {
      onNotify(String(err), "error");
    }
  };

  return (
    <div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label={`Detalles de ${game.title}`}
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="modal-panel">
        {coverUrl && (
          <div
            className="modal-ambient"
            style={{ backgroundImage: `url("${coverUrl}")` }}
            aria-hidden="true"
          />
        )}
        <button
          type="button"
          className="modal-close"
          onClick={onClose}
          aria-label="Cerrar"
        >
          <X size={18} />
        </button>

        <div className="modal-body">
          <div className="detail-hero">
            <div className="detail-poster">
              {coverUrl ? (
                <img
                  src={coverUrl}
                  alt={game.title}
                  style={{ width: "100%", height: "100%", objectFit: "cover" }}
                />
              ) : (
                <div
                  className="card-fallback"
                  style={{
                    background: "linear-gradient(155deg, #312e81 0%, #090d1a 100%)",
                  }}
                >
                  <div className="card-fallback-title">{game.title}</div>
                </div>
              )}
            </div>

            <div className="detail-info">
              <h2 className="detail-title">{game.title}</h2>
              <div className="detail-badges">
                <span
                  className={`badge-pill ${
                    isRunning ? "running" : game.status === "ready" ? "ready" : ""
                  }`}
                >
                  {isRunning
                    ? "En ejecución"
                    : game.status === "ready"
                    ? "Listo para jugar"
                    : game.status === "setup_only"
                    ? "Solo instalador/setup"
                    : "Incompleto / sin .exe"}
                </span>
                {game.platform && <span className="badge-pill">{game.platform}</span>}
                {game.detectedVersion && (
                  <span className="badge-pill">v{game.detectedVersion}</span>
                )}
                {game.playCount > 0 && (
                  <span className="badge-pill">Jugado {game.playCount}×</span>
                )}
              </div>

              <div className="detail-actions">
                {isRunning ? (
                  <button
                    type="button"
                    className="btn btn-danger"
                    onClick={() => onStop(game)}
                  >
                    <Square size={14} fill="currentColor" />
                    Detener juego
                  </button>
                ) : (
                  <button
                    type="button"
                    className="btn btn-primary"
                    disabled={!game.executablePath}
                    onClick={() => onPlay(game)}
                  >
                    <Play size={16} fill="currentColor" />
                    Jugar ahora
                  </button>
                )}
                <button type="button" className="btn" onClick={handleOpenFolder}>
                  <FolderOpen size={15} />
                  Abrir carpeta
                </button>
                <button
                  type="button"
                  className="btn"
                  onClick={() => saveFields({ isFavorite: !game.isFavorite })}
                >
                  <Star
                    size={15}
                    fill={game.isFavorite ? "#fbbf24" : "none"}
                    color={game.isFavorite ? "#fbbf24" : "currentColor"}
                  />
                  {game.isFavorite ? "Favorito" : "Marcar"}
                </button>
                <button
                  type="button"
                  className="btn"
                  onClick={() => saveFields({ isHidden: !game.isHidden })}
                >
                  {game.isHidden ? <Eye size={15} /> : <EyeOff size={15} />}
                  {game.isHidden ? "Mostrar" : "Ocultar"}
                </button>
              </div>

              <div
                style={{
                  fontSize: "0.76rem",
                  color: "var(--text-muted)",
                  wordBreak: "break-all",
                  marginTop: 4,
                }}
              >
                {game.folderPath}
              </div>
              <div className="inline-row" style={{ marginTop: 2 }}>
                {game.folderSizeBytes ? (
                  <span className="badge-pill">
                    <HardDrive size={12} />
                    {formatBytes(game.folderSizeBytes)}
                  </span>
                ) : (
                  <button
                    type="button"
                    className="btn"
                    style={{ padding: "5px 10px", fontSize: "0.75rem" }}
                    onClick={handleCalcSize}
                    disabled={isCalcSize}
                  >
                    <HardDrive size={13} className={isCalcSize ? "spin" : ""} />
                    {isCalcSize ? "Calculando..." : "Calcular tamaño"}
                  </button>
                )}
              </div>

              <div className="synopsis-box">
                <div className="synopsis-header">
                  <span>
                    Sinopsis {game.synopsisLang ? `· ${game.synopsisLang}` : ""}
                  </span>
                  <button
                    type="button"
                    className="synopsis-refresh-btn"
                    onClick={handleFetchSynopsis}
                    disabled={isFetchingSynopsis}
                    title="Obtener sinopsis automática desde Wikipedia"
                  >
                    <RefreshCw size={11} className={isFetchingSynopsis ? "spin" : ""} />
                    {game.synopsis ? "Actualizar" : "Buscar"}
                  </button>
                </div>
                {game.synopsis ? (
                  <>
                    <p
                      className={`synopsis-text ${synopsisExpanded ? "expanded" : ""}`}
                    >
                      {game.synopsis}
                    </p>
                    {game.synopsis.length > 260 && (
                      <button
                        type="button"
                        className="synopsis-toggle"
                        onClick={() => setSynopsisExpanded((v) => !v)}
                      >
                        {synopsisExpanded ? "Ver menos" : "Leer más"}
                      </button>
                    )}
                  </>
                ) : (
                  <p className="synopsis-text" style={{ color: "var(--text-muted)" }}>
                    {isFetchingSynopsis
                      ? "Buscando sinopsis..."
                      : "Sin sinopsis aún. Pulsa «Buscar» para descargarla automáticamente."}
                  </p>
                )}
              </div>
            </div>
          </div>

          <div className="tabs" role="tablist">
            <button
              type="button"
              role="tab"
              aria-selected={tab === "launch"}
              className={`tab-btn ${tab === "launch" ? "active" : ""}`}
              onClick={() => setTab("launch")}
            >
              Ejecutable ({game.candidates.length})
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={tab === "cover"}
              className={`tab-btn ${tab === "cover" ? "active" : ""}`}
              onClick={() => setTab("cover")}
            >
              Carátula
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={tab === "info"}
              className={`tab-btn ${tab === "info" ? "active" : ""}`}
              onClick={() => setTab("info")}
            >
              Detalles
            </button>
          </div>

          {tab === "launch" && (
            <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
              <div className="inline-row" style={{ justifyContent: "space-between" }}>
                <span style={{ fontSize: "0.84rem", color: "var(--text-secondary)" }}>
                  Selecciona el ejecutable o launcher que prefieras usar:
                </span>
                <button type="button" className="btn" onClick={handleBrowseExe}>
                  <FolderOpen size={14} />
                  Elegir otro .exe…
                </button>
              </div>

              {game.candidates.length > 0 ? (
                <div className="candidate-list">
                  {game.candidates.map((c) => {
                    const selected =
                      game.executablePath?.toLowerCase() === c.path.toLowerCase();
                    return (
                      <button
                        key={c.path}
                        type="button"
                        className={`candidate-row ${selected ? "selected" : ""}`}
                        onClick={() =>
                          handleSelectCandidate(c.path, c.args, c.workingDir)
                        }
                      >
                        <div style={{ display: "flex", alignItems: "center", gap: 10, minWidth: 0 }}>
                          {selected && <Check size={16} color="#6ee7b7" />}
                          <span className="candidate-label">{c.label}</span>
                        </div>
                        <span className="candidate-kind">{kindLabel(c.kind)}</span>
                      </button>
                    );
                  })}
                </div>
              ) : (
                <div style={{ fontSize: "0.85rem", color: "var(--text-muted)" }}>
                  No se detectó ningún ejecutable en esta carpeta. Puedes elegir uno
                  manualmente arriba.
                </div>
              )}

              <div className="field">
                <label htmlFor="launch-args">Argumentos de lanzamiento (opcional)</label>
                <div className="inline-row">
                  <input
                    id="launch-args"
                    className="input"
                    value={launchArgs}
                    onChange={(e) => setLaunchArgs(e.target.value)}
                    placeholder="ej. --fullscreen"
                  />
                  <button
                    type="button"
                    className="btn"
                    onClick={() => saveFields()}
                    disabled={isSaving}
                  >
                    Guardar
                  </button>
                </div>
              </div>
            </div>
          )}

          {tab === "cover" && (
            <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
              <div className="field">
                <label htmlFor="cover-query">Nombre para buscar carátula</label>
                <div className="inline-row">
                  <input
                    id="cover-query"
                    className="input"
                    value={searchQuery}
                    onChange={(e) => setSearchQuery(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") handleSearchCovers();
                    }}
                    placeholder="Nombre original del juego"
                  />
                  <button
                    type="button"
                    className="btn btn-primary"
                    onClick={handleAutoFetchCover}
                    disabled={isDownloadingCover}
                  >
                    {isDownloadingCover ? (
                      <RefreshCw size={15} className="spin" />
                    ) : (
                      <Download size={15} />
                    )}
                    Auto
                  </button>
                  <button
                    type="button"
                    className="btn"
                    onClick={handleSearchCovers}
                    disabled={isSearchingCovers}
                  >
                    <Search size={15} className={isSearchingCovers ? "spin" : ""} />
                    Buscar opciones
                  </button>
                </div>
              </div>

              <div className="inline-row" style={{ flexWrap: "wrap" }}>
                <button type="button" className="btn" onClick={handlePickLocalCover}>
                  <Upload size={14} />
                  Subir imagen local
                </button>
                {game.coverPath && (
                  <button type="button" className="btn btn-danger" onClick={handleRemoveCover}>
                    <Trash2 size={14} />
                    Quitar carátula
                  </button>
                )}
              </div>

              <div className="field">
                <label htmlFor="cover-url">O descargar desde una URL directa</label>
                <div className="inline-row">
                  <input
                    id="cover-url"
                    className="input"
                    value={customUrl}
                    onChange={(e) => setCustomUrl(e.target.value)}
                    placeholder="https://..."
                  />
                  <button
                    type="button"
                    className="btn"
                    disabled={!customUrl.trim() || isDownloadingCover}
                    onClick={() => handlePickCoverUrl(customUrl.trim(), "URL")}
                  >
                    <Link2 size={14} />
                    Aplicar URL
                  </button>
                </div>
              </div>

              {coverResults.length > 0 && (
                <div>
                  <div
                    style={{
                      fontSize: "0.78rem",
                      color: "var(--text-secondary)",
                      marginBottom: 8,
                    }}
                  >
                    Haz clic en una carátula para guardarla localmente:
                  </div>
                  <div className="cover-results-grid">
                    {coverResults.map((c) => (
                      <button
                        key={c.url}
                        type="button"
                        className="cover-option"
                        onClick={() => handlePickCoverUrl(c.url, c.source)}
                        title={c.title}
                        disabled={isDownloadingCover}
                      >
                        <img src={c.thumbUrl} alt={c.title} loading="lazy" />
                        {(() => {
                          const m = c.title.match(/\((\d{4})\)/);
                          return m ? (
                            <span className="cover-option-source" title={c.title}>
                              {m[1]}
                            </span>
                          ) : null;
                        })()}
                      </button>
                    ))}
                  </div>
                </div>
              )}

              {coverResults.length === 0 && !isSearchingCovers && (
                <div
                  style={{
                    fontSize: "0.82rem",
                    color: "var(--text-muted)",
                    display: "flex",
                    alignItems: "center",
                    gap: 8,
                  }}
                >
                  <ImageIcon size={15} />
                  Busca opciones en IMDb, Steam, Wikipedia y SteamGridDB (si añades tu API key en
                  Ajustes).
                </div>
              )}
            </div>
          )}

          {tab === "info" && (
            <div className="field-grid">
              <div className="field">
                <label htmlFor="edit-title">Título visible</label>
                <input
                  id="edit-title"
                  className="input"
                  value={title}
                  onChange={(e) => setTitle(e.target.value)}
                />
              </div>
              <div className="field">
                <label htmlFor="edit-platform">Plataforma original</label>
                <input
                  id="edit-platform"
                  className="input"
                  value={platform}
                  onChange={(e) => setPlatform(e.target.value)}
                  placeholder="Switch, PS4, Wii U, GC..."
                />
              </div>
              <div className="field full">
                <label htmlFor="edit-tags">Etiquetas (separadas por coma)</label>
                <input
                  id="edit-tags"
                  className="input"
                  value={tagsText}
                  onChange={(e) => setTagsText(e.target.value)}
                  placeholder="acción, multijugador, 60fps"
                />
              </div>
              <div className="field full">
                <label htmlFor="edit-synopsis">Sinopsis</label>
                <textarea
                  id="edit-synopsis"
                  className="textarea"
                  value={synopsis}
                  onChange={(e) => setSynopsis(e.target.value)}
                  placeholder="Descripción breve del juego (se descarga automáticamente)..."
                  style={{ minHeight: 92 }}
                />
              </div>
              <div className="field full">
                <label htmlFor="edit-notes">Notas</label>
                <textarea
                  id="edit-notes"
                  className="textarea"
                  value={notes}
                  onChange={(e) => setNotes(e.target.value)}
                  placeholder="Configuración recomendada, mods, controles..."
                />
              </div>
              <div className="field full" style={{ flexDirection: "row", justifyContent: "flex-end" }}>
                <button
                  type="button"
                  className="btn btn-primary"
                  onClick={() => saveFields()}
                  disabled={isSaving}
                >
                  Guardar cambios
                </button>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
