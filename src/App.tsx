import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import { FolderPlus, FolderSearch, Gamepad2, Search, Sparkles, X } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { GameCard } from "./components/GameCard";
import { GameModal } from "./components/GameModal";
import { SettingsModal } from "./components/SettingsModal";
import { Sidebar } from "./components/Sidebar";
import type {
  AppConfig,
  CoverBatchProgress,
  GameEntry,
  LibraryData,
  NavSection,
  ScanSummary,
} from "./types";

interface ToastItem {
  id: number;
  message: string;
  type: "info" | "success" | "error";
}

const SECTION_TITLES: Record<NavSection, string> = {
  all: "Biblioteca",
  ready: "Listos para jugar",
  favorites: "Favoritos",
  recent: "Jugados recientemente",
  no_cover: "Sin carátula",
  incomplete: "Incompletos o setup",
  hidden: "Ocultos",
};

export default function App() {
  const [library, setLibrary] = useState<LibraryData | null>(null);
  const [section, setSection] = useState<NavSection>("ready");
  const [search, setSearch] = useState("");
  const [platformFilter, setPlatformFilter] = useState<string>("all");
  const [selectedGameId, setSelectedGameId] = useState<string | null>(null);
  const [showSettings, setShowSettings] = useState(false);
  const [isScanning, setIsScanning] = useState(false);
  const [isFetchingCovers, setIsFetchingCovers] = useState(false);
  const [coverProgress, setCoverProgress] = useState<CoverBatchProgress | null>(null);
  const [runningGameIds, setRunningGameIds] = useState<Set<string>>(() => new Set());
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const searchRef = useRef<HTMLInputElement>(null);
  const initializedRef = useRef(false);

  const notify = useCallback(
    (message: string, type: "info" | "success" | "error" = "info") => {
      const id = Date.now() + Math.floor(Math.random() * 1000);
      setToasts((prev) => [...prev.slice(-3), { id, message, type }]);
      setTimeout(() => {
        setToasts((prev) => prev.filter((t) => t.id !== id));
      }, 3600);
    },
    []
  );

  const handleFetchMissingSynopses = useCallback(async (onlyReady = true) => {
    try {
      await invoke<number>("fetch_missing_synopses", { onlyReady });
    } catch {
      // Silent background sync for synopses
    }
  }, []);

  const handleFetchMissingCovers = useCallback(
    async (onlyReady = true) => {
      if (isFetchingCovers) return;
      setIsFetchingCovers(true);
      setCoverProgress(null);
      try {
        // Also fill in any missing synopses in parallel (fast batched Wikipedia request!)
        void handleFetchMissingSynopses(onlyReady);
        const downloaded = await invoke<number>("fetch_missing_covers", { onlyReady });
        notify(
          downloaded > 0
            ? `Se descargaron ${downloaded} carátula(s) nuevas.`
            : "Carátulas y sinopsis al día.",
          downloaded > 0 ? "success" : "info"
        );
      } catch (err) {
        notify(`Error descargando carátulas: ${err}`, "error");
      } finally {
        setIsFetchingCovers(false);
        setCoverProgress(null);
      }
    },
    [handleFetchMissingSynopses, isFetchingCovers, notify]
  );

  const handleScan = useCallback(
    async (autoDownloadIfNew = false) => {
      setIsScanning(true);
      try {
        const [updatedLib, summary] = await invoke<[LibraryData, ScanSummary]>(
          "scan_library"
        );
        setLibrary(updatedLib);
        notify(
          `Escaneo listo en ${summary.elapsedMs} ms · ${summary.readyCount} listos, ${summary.incompleteCount} incompletos`,
          "success"
        );
        if (autoDownloadIfNew && summary.readyCount > 0) {
          void handleFetchMissingSynopses(true);
          if (updatedLib.config.autoFetchCovers) {
            void handleFetchMissingCovers(true);
          }
        }
      } catch (err) {
        notify(`Error escaneando carpetas: ${err}`, "error");
      } finally {
        setIsScanning(false);
      }
    },
    [handleFetchMissingCovers, handleFetchMissingSynopses, notify]
  );

  // Instant startup from local cache (data/library.json).
  // Only scans automatically on the very first run (empty library) or when the user
  // explicitly enables `autoScanOnStart` in Settings — and even then after covers paint.
  useEffect(() => {
    if (initializedRef.current) return;
    initializedRef.current = true;
    (async () => {
      try {
        const data = await invoke<LibraryData>("get_library");
        setLibrary(data);

        if (data.config.scanFolders.length === 0) return;

        if (data.games.length === 0) {
          await handleScan(true);
        } else if (data.config.autoScanOnStart) {
          setTimeout(() => {
            void handleScan(true);
          }, 900);
        }
      } catch (err) {
        notify(`No se pudo cargar la biblioteca: ${err}`, "error");
      }
    })();
  }, [handleScan, notify]);

  // Listen for live cover download, synopsis update, and running-game events
  useEffect(() => {
    let unlistenCover: (() => void) | undefined;
    let unlistenSynopsis: (() => void) | undefined;
    let unlistenRunning: (() => void) | undefined;
    listen<CoverBatchProgress>("cover-progress", (event) => {
      const p = event.payload;
      setCoverProgress(p);
      if (p.success && p.coverPath) {
        setLibrary((prev) => {
          if (!prev) return prev;
          return {
            ...prev,
            games: prev.games.map((g) =>
              g.id === p.gameId
                ? { ...g, coverPath: p.coverPath, coverSource: p.source }
                : g
            ),
          };
        });
      }
    }).then((fn) => {
      unlistenCover = fn;
    });
    listen<GameEntry[]>("synopses-updated", (event) => {
      const updated = event.payload;
      setLibrary((prev) => (prev ? { ...prev, games: updated } : prev));
    }).then((fn) => {
      unlistenSynopsis = fn;
    });
    invoke<string[]>("get_running_games")
      .then((ids) => setRunningGameIds(new Set(ids)))
      .catch(() => {});
    listen<string[]>("running-games-changed", (event) => {
      setRunningGameIds(new Set(event.payload));
    }).then((fn) => {
      unlistenRunning = fn;
    });
    return () => {
      if (unlistenCover) unlistenCover();
      if (unlistenSynopsis) unlistenSynopsis();
      if (unlistenRunning) unlistenRunning();
    };
  }, []);

  // Keyboard shortcuts: "/" focuses search
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const inInput =
        target?.tagName === "INPUT" ||
        target?.tagName === "TEXTAREA" ||
        target?.tagName === "SELECT";
      if (e.key === "/" && !inInput) {
        e.preventDefault();
        searchRef.current?.focus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const games = library?.games ?? [];
  const config = library?.config;

  const counts = useMemo<Record<NavSection, number>>(() => {
    const visible = games.filter((g) => !g.isHidden);
    return {
      all: visible.length,
      ready: visible.filter((g) => g.status === "ready").length,
      favorites: visible.filter((g) => g.isFavorite).length,
      recent: visible.filter((g) => !!g.lastPlayed).length,
      no_cover: visible.filter((g) => g.status === "ready" && !g.coverPath).length,
      incomplete: visible.filter((g) => g.status !== "ready").length,
      hidden: games.filter((g) => g.isHidden).length,
    };
  }, [games]);

  const platforms = useMemo(() => {
    const set = new Set<string>();
    for (const g of games) {
      if (!g.isHidden && g.platform) set.add(g.platform);
    }
    return Array.from(set).sort();
  }, [games]);

  const filteredGames = useMemo(() => {
    const q = search.trim().toLowerCase();
    const list = games.filter((g) => {
      if (section === "hidden") {
        if (!g.isHidden) return false;
      } else {
        if (g.isHidden) return false;
      }

      switch (section) {
        case "ready":
          if (g.status !== "ready") return false;
          break;
        case "favorites":
          if (!g.isFavorite) return false;
          break;
        case "recent":
          if (!g.lastPlayed) return false;
          break;
        case "no_cover":
          if (g.status !== "ready" || g.coverPath) return false;
          break;
        case "incomplete":
          if (g.status === "ready") return false;
          break;
        default:
          break;
      }

      if (platformFilter !== "all" && g.platform !== platformFilter) return false;

      if (q) {
        const hay = `${g.title} ${g.folderName} ${g.platform ?? ""} ${g.tags.join(" ")}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });

    const sortBy = section === "recent" ? "recent" : config?.sortBy ?? "title";
    return [...list].sort((a, b) => {
      if (sortBy === "recent") {
        const da = a.lastPlayed ?? "";
        const db = b.lastPlayed ?? "";
        return db.localeCompare(da) || a.title.localeCompare(b.title);
      }
      if (sortBy === "most_played") {
        return b.playCount - a.playCount || a.title.localeCompare(b.title);
      }
      if (sortBy === "status") {
        const rank = (s: GameEntry["status"]) =>
          s === "ready" ? 0 : s === "setup_only" ? 1 : 2;
        return rank(a.status) - rank(b.status) || a.title.localeCompare(b.title);
      }
      return a.title.localeCompare(b.title);
    });
  }, [games, section, search, platformFilter, config?.sortBy]);

  const selectedGame = useMemo(
    () => games.find((g) => g.id === selectedGameId) ?? null,
    [games, selectedGameId]
  );

  const handleOpenDetail = useCallback((g: GameEntry) => {
    setSelectedGameId(g.id);
  }, []);

  const handleGameUpdated = useCallback((updated: GameEntry) => {
    setLibrary((prev) =>
      prev
        ? {
            ...prev,
            games: prev.games.map((g) => (g.id === updated.id ? updated : g)),
          }
        : prev
    );
  }, []);

  const handlePlay = useCallback(
    async (game: GameEntry) => {
      try {
        const updated = await invoke<GameEntry>("launch_game", { id: game.id });
        handleGameUpdated(updated);
        notify(`Iniciando ${game.title}…`, "success");
      } catch (err) {
        notify(`No se pudo iniciar: ${err}`, "error");
      }
    },
    [handleGameUpdated, notify]
  );

  const handleStop = useCallback(
    async (game: GameEntry) => {
      try {
        await invoke("stop_game", { id: game.id });
        notify(`${game.title} detenido.`, "info");
      } catch (err) {
        notify(`No se pudo detener: ${err}`, "error");
      }
    },
    [notify]
  );

  const handleToggleFavorite = useCallback(
    async (game: GameEntry) => {
      try {
        const updated = await invoke<GameEntry>("update_game", {
          payload: { id: game.id, isFavorite: !game.isFavorite },
        });
        handleGameUpdated(updated);
      } catch (err) {
        notify(String(err), "error");
      }
    },
    [handleGameUpdated, notify]
  );

  const handleUpdateConfig = async (nextConfig: AppConfig) => {
    try {
      const saved = await invoke<AppConfig>("update_config", { config: nextConfig });
      setLibrary((prev) => (prev ? { ...prev, config: saved } : prev));
    } catch (err) {
      notify(String(err), "error");
    }
  };

  const handlePickFirstFolder = async () => {
    if (!config) return;
    const selected = await openFileDialog({
      directory: true,
      multiple: false,
      title: "Selecciona la carpeta donde guardas tus ports o accesos directos",
    });
    if (typeof selected === "string" && selected) {
      const nextFolders = config.scanFolders.some(
        (f) => f.toLowerCase() === selected.toLowerCase()
      )
        ? config.scanFolders
        : [...config.scanFolders, selected];
      const nextConfig: AppConfig = { ...config, scanFolders: nextFolders };
      await handleUpdateConfig(nextConfig);
      await handleScan(nextConfig.autoFetchCovers);
    }
  };

  const handleSaveSettings = async (nextConfig: AppConfig) => {
    const foldersChanged =
      JSON.stringify(nextConfig.scanFolders) !== JSON.stringify(config?.scanFolders);
    await handleUpdateConfig(nextConfig);
    notify("Ajustes guardados.", "success");
    if (foldersChanged) {
      await handleScan(nextConfig.autoFetchCovers);
    }
  };

  const handleClearCoverCache = async () => {
    try {
      const removed = await invoke<number>("clear_cover_cache");
      setLibrary((prev) =>
        prev
          ? {
              ...prev,
              games: prev.games.map((g) => ({
                ...g,
                coverPath: null,
                coverSource: null,
              })),
            }
          : prev
      );
      notify(`Se eliminaron ${removed} carátulas de la caché.`, "info");
    } catch (err) {
      notify(String(err), "error");
    }
  };

  const progressPct = coverProgress
    ? Math.round((coverProgress.current / Math.max(coverProgress.total, 1)) * 100)
    : 0;

  return (
    <>
      <div className="aurora-bg" aria-hidden="true" />

      <div className="app-shell">
        <Sidebar
          activeSection={section}
          onSelectSection={setSection}
          counts={counts}
          isScanning={isScanning}
          isFetchingCovers={isFetchingCovers}
          onScan={() => handleScan(true)}
          onFetchMissingCovers={() => handleFetchMissingCovers(true)}
          onOpenSettings={() => setShowSettings(true)}
        />

        <main className="main-pane">
          <header className="topbar">
            <div className="search-wrap">
              <Search size={16} className="search-icon" aria-hidden="true" />
              <input
                ref={searchRef}
                type="search"
                className="search-input"
                placeholder="Buscar port, saga o plataforma..."
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                aria-label="Buscar juegos"
              />
              {search ? (
                <button
                  type="button"
                  onClick={() => setSearch("")}
                  aria-label="Limpiar búsqueda"
                  style={{
                    position: "absolute",
                    right: 8,
                    top: "50%",
                    transform: "translateY(-50%)",
                    background: "none",
                    border: "none",
                    color: "var(--text-muted)",
                    cursor: "pointer",
                  }}
                >
                  <X size={15} />
                </button>
              ) : (
                <span className="search-kbd" aria-hidden="true">
                  /
                </span>
              )}
            </div>

            <div className="topbar-controls">
              <select
                className="select-pill"
                aria-label="Ordenar juegos"
                value={config?.sortBy ?? "title"}
                onChange={(e) =>
                  config && handleUpdateConfig({ ...config, sortBy: e.target.value })
                }
              >
                <option value="title">Orden: A – Z</option>
                <option value="recent">Orden: Recientes</option>
                <option value="most_played">Orden: Más jugados</option>
                <option value="status">Orden: Estado</option>
              </select>

              <select
                className="select-pill"
                aria-label="Tamaño de carátulas"
                value={config?.cardSize ?? "normal"}
                onChange={(e) =>
                  config && handleUpdateConfig({ ...config, cardSize: e.target.value })
                }
              >
                <option value="compact">Compacto</option>
                <option value="normal">Normal</option>
                <option value="large">Grande</option>
              </select>
            </div>
          </header>

          <div className="subbar">
            <div className="section-heading">
              <h1>{SECTION_TITLES[section]}</h1>
              <span className="section-count">
                {filteredGames.length} {filteredGames.length === 1 ? "juego" : "juegos"}
              </span>
            </div>

            {platforms.length > 0 && (
              <div className="chip-row" role="group" aria-label="Filtrar por plataforma">
                <button
                  type="button"
                  className={`chip ${platformFilter === "all" ? "active" : ""}`}
                  onClick={() => setPlatformFilter("all")}
                >
                  Todas
                </button>
                {platforms.map((p) => (
                  <button
                    key={p}
                    type="button"
                    className={`chip ${platformFilter === p ? "active" : ""}`}
                    onClick={() =>
                      setPlatformFilter(platformFilter === p ? "all" : p)
                    }
                  >
                    {p}
                  </button>
                ))}
              </div>
            )}
          </div>

          {coverProgress && (
            <div className="progress-banner" role="status" aria-live="polite">
              <div className="progress-meta">
                <span>
                  Descargando carátulas: <strong>{coverProgress.gameTitle}</strong>
                </span>
                <span>
                  {coverProgress.current} / {coverProgress.total} ({progressPct}%)
                </span>
              </div>
              <div className="progress-track">
                <div className="progress-fill" style={{ width: `${progressPct}%` }} />
              </div>
            </div>
          )}

          <div className="grid-scroll">
            {filteredGames.length > 0 ? (
              <div
                className={`games-grid size-${config?.cardSize ?? "normal"}`}
                aria-live="polite"
              >
                {filteredGames.map((game, index) => (
                  <GameCard
                    key={game.id}
                    game={game}
                    index={index}
                    isRunning={runningGameIds.has(game.id)}
                    onPlay={handlePlay}
                    onStop={handleStop}
                    onOpenDetail={handleOpenDetail}
                    onToggleFavorite={handleToggleFavorite}
                  />
                ))}
              </div>
            ) : (
              <div className="empty-state">
                <div className="empty-icon">
                  {config && config.scanFolders.length === 0 ? (
                    <Sparkles size={32} />
                  ) : (
                    <Gamepad2 size={32} />
                  )}
                </div>
                <h2>
                  {isScanning
                    ? "Analizando tus ports..."
                    : search
                    ? "Sin coincidencias"
                    : config && config.scanFolders.length === 0
                    ? "¡Bienvenido a RecompHub!"
                    : "Aquí no hay juegos todavía"}
                </h2>
                <p style={{ maxWidth: 460, margin: 0, fontSize: "0.92rem", lineHeight: 1.55 }}>
                  {isScanning
                    ? "Detectando ejecutables y accesos directos automáticamente."
                    : search
                    ? "Prueba con otro término o limpia el filtro de plataforma."
                    : config && config.scanFolders.length === 0
                    ? "Elige la carpeta donde tienes tus ports, recompilaciones o accesos directos. La app detectará cada ejecutable y descargará sus carátulas automáticamente."
                    : "Pulsa Reescanear o añade otra carpeta de ports desde Ajustes."}
                </p>
                {!isScanning && (
                  <div className="inline-row" style={{ marginTop: 6 }}>
                    {search ? (
                      <button
                        type="button"
                        className="btn btn-primary"
                        onClick={() => setSearch("")}
                      >
                        <X size={15} />
                        Limpiar búsqueda
                      </button>
                    ) : config && config.scanFolders.length === 0 ? (
                      <button
                        type="button"
                        className="btn btn-primary"
                        style={{ padding: "12px 22px", fontSize: "0.94rem" }}
                        onClick={handlePickFirstFolder}
                      >
                        <FolderPlus size={17} />
                        Seleccionar carpeta de ports…
                      </button>
                    ) : (
                      <>
                        <button
                          type="button"
                          className="btn btn-primary"
                          onClick={() => handleScan(true)}
                        >
                          <FolderSearch size={15} />
                          Escanear carpetas
                        </button>
                        <button
                          type="button"
                          className="btn"
                          onClick={handlePickFirstFolder}
                        >
                          <FolderPlus size={15} />
                          Añadir otra carpeta
                        </button>
                      </>
                    )}
                  </div>
                )}
              </div>
            )}
          </div>
        </main>
      </div>

      {selectedGame && (
        <GameModal
          game={selectedGame}
          isRunning={runningGameIds.has(selectedGame.id)}
          onClose={() => setSelectedGameId(null)}
          onPlay={handlePlay}
          onStop={handleStop}
          onGameUpdated={handleGameUpdated}
          onNotify={notify}
        />
      )}

      {showSettings && config && (
        <SettingsModal
          config={config}
          onClose={() => setShowSettings(false)}
          onSave={handleSaveSettings}
          onClearCoverCache={handleClearCoverCache}
        />
      )}

      <div className="toast-container" aria-live="polite">
        {toasts.map((t) => (
          <div key={t.id} className={`toast ${t.type}`}>
            {t.message}
          </div>
        ))}
      </div>
    </>
  );
}
