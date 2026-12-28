import { convertFileSrc } from "@tauri-apps/api/core";
import { Play, Square, Star, SlidersHorizontal } from "lucide-react";
import { memo, useEffect, useState } from "react";
import type { GameEntry } from "../types";

interface GameCardProps {
  game: GameEntry;
  index: number;
  isRunning: boolean;
  onPlay: (game: GameEntry) => void;
  onStop: (game: GameEntry) => void;
  onOpenDetail: (game: GameEntry) => void;
  onToggleFavorite: (game: GameEntry) => void;
}

const FALLBACK_PALETTES = [
  ["#4c1d95", "#0f172a", "#38bdf8"],
  ["#831843", "#1e1b4b", "#fb7185"],
  ["#065f46", "#0f172a", "#34d399"],
  ["#1e3a8a", "#090d1a", "#818cf8"],
  ["#7c2d12", "#18181b", "#fbbf24"],
  ["#312e81", "#0f172a", "#c084fc"],
  ["#155e75", "#0c0f1d", "#22d3ee"],
];

function getPalette(seed: string) {
  let hash = 0;
  for (let i = 0; i < seed.length; i++) {
    hash = (hash * 31 + seed.charCodeAt(i)) >>> 0;
  }
  return FALLBACK_PALETTES[hash % FALLBACK_PALETTES.length];
}

function getStatusLabel(status: GameEntry["status"]) {
  if (status === "ready") return "Ready";
  if (status === "setup_only") return "Setup";
  return "Incomplete";
}

export const GameCard = memo(function GameCard({
  game,
  index,
  isRunning,
  onPlay,
  onStop,
  onOpenDetail,
  onToggleFavorite,
}: GameCardProps) {
  const [imgError, setImgError] = useState(false);
  const [isSquareOrWide, setIsSquareOrWide] = useState(false);

  const coverUrl =
    game.coverPath && !imgError ? convertFileSrc(game.coverPath) : null;

  useEffect(() => {
    setImgError(false);
    setIsSquareOrWide(false);
  }, [game.coverPath]);

  const [c1, c2, c3] = getPalette(game.title);
  const monogram = game.title
    .split(/\s+/)
    .slice(0, 2)
    .map((w) => w[0]?.toUpperCase() ?? "")
    .join("");

  const staggerDelay = `${Math.min(index, 14) * 20}ms`;

  return (
    <article
      className="game-card"
      style={{ animationDelay: staggerDelay }}
      onClick={() => onOpenDetail(game)}
      onKeyDown={(e) => {
        if (e.key === "Enter") onOpenDetail(game);
      }}
      tabIndex={0}
      role="button"
      aria-label={`${game.title} (${getStatusLabel(game.status)})`}
    >
      <div className="card-poster">
        {coverUrl ? (
          isSquareOrWide ? (
            <>
              <img
                src={coverUrl}
                alt=""
                aria-hidden="true"
                className="card-cover-backdrop"
              />
              <img
                src={coverUrl}
                alt={`Cover art for ${game.title}`}
                className="card-cover-img contain"
                onError={() => setImgError(true)}
              />
            </>
          ) : (
            <img
              src={coverUrl}
              alt={`Cover art for ${game.title}`}
              className="card-cover-img"
              onLoad={(e) => {
                const img = e.currentTarget;
                if (img.naturalWidth > 0 && img.naturalHeight > 0) {
                  const ratio = img.naturalWidth / img.naturalHeight;
                  // Only truly horizontal banners (>1.25) use framed mode; vertical & square posters fill 2:3 edge-to-edge like IMDb
                  if (ratio > 1.25) setIsSquareOrWide(true);
                }
              }}
              onError={() => setImgError(true)}
            />
          )
        ) : (
          <div
            className="card-fallback"
            style={{
              background: `radial-gradient(circle at 80% 18%, ${c3}44, transparent 52%), linear-gradient(155deg, ${c1} 0%, ${c2} 100%)`,
            }}
          >
            <div className="card-fallback-glyph" style={{ color: c3 }}>
              {monogram}
            </div>
            <div className="card-fallback-title">{game.title}</div>
          </div>
        )}

        <div className="card-sheen" aria-hidden="true" />

        <div className="card-top-badges">
          <span className={`status-dot-pill ${isRunning ? "running" : ""}`}>
            <span className={`dot dot-${isRunning ? "running" : game.status}`} />
            {isRunning ? "Playing" : getStatusLabel(game.status)}
          </span>
          <button
            type="button"
            className={`fav-btn ${game.isFavorite ? "is-fav" : ""}`}
            aria-label={game.isFavorite ? "Remove from favorites" : "Add to favorites"}
            onClick={(e) => {
              e.stopPropagation();
              onToggleFavorite(game);
            }}
          >
            <Star size={14} fill={game.isFavorite ? "currentColor" : "none"} />
          </button>
        </div>

        <div className={`card-overlay ${isRunning ? "is-running" : ""}`}>
          {isRunning ? (
            <button
              type="button"
              className="card-play-pill stop"
              onClick={(e) => {
                e.stopPropagation();
                onStop(game);
              }}
            >
              <Square size={14} fill="currentColor" />
              Stop
            </button>
          ) : game.status === "ready" && game.executablePath ? (
            <button
              type="button"
              className="card-play-pill"
              onClick={(e) => {
                e.stopPropagation();
                onPlay(game);
              }}
            >
              <Play size={15} fill="currentColor" />
              Play
            </button>
          ) : (
            <button
              type="button"
              className="card-play-pill secondary"
              onClick={(e) => {
                e.stopPropagation();
                onOpenDetail(game);
              }}
            >
              <SlidersHorizontal size={15} />
              Configure
            </button>
          )}
        </div>
      </div>

      <div className="card-meta">
        <div className="card-title" title={game.title}>
          {game.title}
        </div>
        <div className="card-sub">
          <span className="card-platform">{game.platform ?? "PC Port"}</span>
          {game.playCount > 0 ? (
            <span>{game.playCount}×</span>
          ) : game.detectedVersion ? (
            <span>v{game.detectedVersion}</span>
          ) : null}
        </div>
      </div>
    </article>
  );
});
